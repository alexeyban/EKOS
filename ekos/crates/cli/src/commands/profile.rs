//! RFC 0252 Phase 1: `ekos profile run|show` — the analyst's signals, measured on the live
//! databases after a commit.
//!
//! `run` reads what the commit knows — the values code names per column (current `EnumMeaning`s
//! and unexplained-value gaps) and the live tables — and, per `[[databases]]` entry whose
//! `profile` is p1 or p2:
//!
//! - literal coverage and first/last month per code value (`ekos_observation_sdk::signals`), and
//!   rows per month per code value (counted by the database, months under `[questions] min-cell`
//!   rows kept without their count);
//! - each table's grain: its declared primary key, or a levelwise key search;
//! - usage evidence — which statements touch which tables, from the database's own workload
//!   statistics (`ekos_observation_sdk::usage`; counts only, read before anything else so the
//!   run's own queries are not in the counters).
//!
//! It writes `<state>/profile/current.json` (counts only; the only values in it are literals from
//! code) and one keyed `GrainCandidate` per table, then re-runs the semantics step so every
//! `EnumMeaning` carries `data_usage` and every column with values no code names gets a
//! `data_only_values` gap. Every query goes through the same read-only probe session as
//! `ekos sql check --database` ([`super::sql_check::ProbeWorker`]).

use super::sql_check::{ProbeWorker, Target};
use anyhow::{Context, Result, bail};
use ekos_common::redaction::{RedactionConfig, redact};
use ekos_compiler_core::{DatabaseConfig, DatabaseKind, DatabaseProfile, EkosConfig};
use ekos_kir::{
    KirEvidence, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind, SourceLocation,
};
use ekos_ledger::KnowledgeStore;
use ekos_observation_sdk::conventions as conv_sql;
use ekos_observation_sdk::overlap;
use ekos_observation_sdk::profile::Flavor;
use ekos_observation_sdk::signals::{self, Coverage};
use ekos_observation_sdk::usage::{self, TableName};
use ekos_semantic::business_semantics::{self, ENUM_MEANING, GAP};
use ekos_semantic::code_vs_data::CastTarget;
use ekos_semantic::data_usage::{
    ColumnSignal, ConformanceSignal, DataSignals, GrainSignal, HistorySignal, ImplicationSignal,
    UsageSignal,
};
use ekos_sqlgen::conventions::{self as conv, Conventions};
use ekos_sqlgen::probe::Probe;
use ekos_sqlgen::{ColumnStats, MeasuredTable};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The keyed kind a table's grain is written as.
pub const GRAIN: &str = "GrainCandidate";

/// Columns tried as key parts, per table.
const KEY_CANDIDATES: usize = 8;
/// Widest composite key searched (RFC 0252 `key_max_width`).
const KEY_MAX_WIDTH: usize = 3;
/// Key queries per table.
const KEY_MAX_QUERIES: usize = 24;

pub struct RunOpts<'a> {
    pub database: Option<&'a str>,
    /// Which signals: `literal`, `temporal`, `monthly`, `conditional`, `keys`, `history`, `usage`,
    /// `cast`, `conventions` (empty: all; `conventions` only at `p2`).
    pub signals: Vec<String>,
    /// Skip tables whose estimated rows exceed this (0: no limit).
    pub max_rows: i64,
    pub dead_after_months: i64,
    /// A month with fewer rows of a value is kept without its count.
    pub min_cell: i64,
    pub allow_writable_role: bool,
    pub json: bool,
}

pub fn current_path(config: &EkosConfig, cwd: &Path) -> PathBuf {
    config.ekos_dir(cwd).join("profile").join("current.json")
}

/// The latest run's signals, if any.
pub fn load(config: &EkosConfig, cwd: &Path) -> Option<DataSignals> {
    let bytes = std::fs::read(current_path(config, cwd)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The profile dialect of a database kind.
pub(crate) fn flavor_of(kind: DatabaseKind) -> Flavor {
    flavor(kind)
}

/// The `GrainCandidate` ids the latest run wrote; `None` before the first run.
pub fn grain_ids(config: &EkosConfig, cwd: &Path) -> Option<BTreeSet<String>> {
    let v: Value = serde_json::from_slice(&std::fs::read(current_path(config, cwd)).ok()?).ok()?;
    Some(
        v["grain_ids"]
            .as_array()?
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
    )
}

/// The values code names for one column (case-insensitive table and column).
pub(crate) fn code_literals_for(items: &[KirObject], table: &str, column: &str) -> Vec<String> {
    code_literals(items)
        .remove(&(tail(table), column.to_lowercase()))
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

fn flavor(kind: DatabaseKind) -> Flavor {
    match kind {
        DatabaseKind::Oracle => Flavor::Oracle,
        DatabaseKind::Postgres => Flavor::Postgres,
        DatabaseKind::Clickhouse => Flavor::ClickHouse,
        DatabaseKind::Sqlserver => Flavor::SqlServer,
        DatabaseKind::Informix => Flavor::Informix,
        DatabaseKind::Duckdb => Flavor::DuckDb,
        DatabaseKind::Mysql => Flavor::MySql,
    }
}

fn s<'a>(o: &'a KirObject, k: &str) -> &'a str {
    o.properties.get(k).and_then(Value::as_str).unwrap_or("")
}

fn tail(n: &str) -> String {
    n.rsplit('.').next().unwrap_or(n).to_lowercase()
}

/// Values code names, per (table, column), both lowercase: current `EnumMeaning`s and
/// unexplained-value gaps.
fn code_literals(items: &[KirObject]) -> BTreeMap<(String, String), BTreeSet<String>> {
    let mut out: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for o in items {
        let k = business_semantics::kind_name(o);
        let wanted =
            k == Some(ENUM_MEANING) || (k == Some(GAP) && s(o, "gap_type") == "unexplained_value");
        if !wanted || s(o, "value").is_empty() {
            continue;
        }
        out.entry((tail(s(o, "table")), s(o, "column").to_lowercase()))
            .or_default()
            .insert(s(o, "value").to_string());
    }
    out
}

/// The live tables of `database`, sorted by (owner, name).
fn live_tables<'a>(objects: &'a [KirObject], database: &str) -> Vec<&'a KirObject> {
    let mut v: Vec<&KirObject> = objects
        .iter()
        .filter(|o| o.kind == ObjectKind::Table)
        .filter(|o| s(o, "origin") == "live" && s(o, "database") == database)
        .collect();
    v.sort_by(|a, b| (s(a, "owner"), &a.name).cmp(&(s(b, "owner"), &b.name)));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

fn columns(t: &KirObject) -> &[Value] {
    t.properties
        .get("columns")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Rows the catalog or a profile reported, if any.
fn known_rows(t: &KirObject) -> Option<i64> {
    t.properties
        .get("profile")
        .and_then(|p| p["row_count"].as_i64())
        .or_else(|| t.properties.get("num_rows").and_then(Value::as_i64))
}

fn number(p: &dyn Probe, sql: &str) -> Result<i64, String> {
    let r = p.preview(sql, 1)?;
    r.single_number()
        .and_then(|v| v.first().copied())
        .ok_or_else(|| "an aggregate query returned no number".to_string())
}

/// Measures one database. Errors per table are kept (redacted) and the run goes on.
struct Measure<'a> {
    db: &'a DatabaseConfig,
    flavor: Flavor,
    probe: &'a dyn Probe,
    redaction: &'a RedactionConfig,
    tier: &'static str,
    min_cell: i64,
    /// The project's salt, for twin signatures (RFC 0277); `None`: twins are not read.
    salt: Option<&'a str>,
    /// Text columns that may hold another table's values, gathered while measuring.
    twin_candidates: Vec<TwinCandidate>,
    errors: Vec<Value>,
}

/// A text column worth comparing with other tables' columns (RFC 0277).
#[derive(Debug, Clone)]
struct TwinCandidate {
    owner: String,
    table: String,
    column: String,
    distinct: u64,
}

/// Most distinct values a twin candidate may have (as at bench prepare).
const TWIN_MAX_VALUES: u64 = 2000;
/// Estimated containment from the signatures at which a pair is checked exactly.
const TWIN_PROPOSE: f64 = 0.5;
/// Exact checks per database.
const TWIN_MAX_CHECKS: usize = 40;

impl Measure<'_> {
    fn fail(&mut self, owner: &str, table: &str, what: &str, e: &str) {
        self.errors.push(json!({
            "database": self.db.name, "owner": owner, "table": table, "signal": what,
            "error": redact(e, self.redaction),
        }));
    }

    fn coverage(
        &mut self,
        t: &KirObject,
        column: &str,
        literals: &[String],
        (temporal, monthly): (bool, bool),
    ) -> Option<ColumnSignal> {
        let (owner, table) = (s(t, "owner"), t.name.as_str());
        let time = temporal
            .then(|| signals::time_column(self.flavor, columns(t)))
            .flatten();
        let sql = signals::literal_coverage_sql(
            self.flavor,
            owner,
            table,
            column,
            literals,
            time.as_deref(),
        );
        let rows = sql.and_then(|q| self.probe.preview(&q, 10_000).map(|p| p.rows));
        let rows = match rows {
            Ok(r) => r,
            Err(e) => {
                self.fail(owner, table, "literal", &e);
                return None;
            }
        };
        let mut cov: Coverage = signals::parse_coverage(literals, &rows);
        if cov.unexplained.rows > 0 {
            match signals::unexplained_distinct_sql(self.flavor, owner, table, column, literals)
                .and_then(|q| number(self.probe, &q))
            {
                Ok(n) => cov.unexplained_distinct = Some(n),
                Err(e) => self.fail(owner, table, "literal", &e),
            }
        }
        if let (true, Some(t)) = (monthly, time.as_deref()) {
            cov.monthly = self.monthly(owner, table, column, literals, t);
        }
        Some(ColumnSignal {
            database: self.db.name.clone(),
            owner: owner.to_string(),
            table: table.to_string(),
            column: column.to_string(),
            tier: self.tier.into(),
            time_column: time,
            coverage: cov,
            references: None,
        })
    }

    /// Rows per month per code value, counted by the database; small months kept without a count.
    fn monthly(
        &mut self,
        owner: &str,
        table: &str,
        column: &str,
        literals: &[String],
        time: &str,
    ) -> Option<signals::Monthly> {
        let r = signals::literal_monthly_sql(self.flavor, owner, table, column, literals, time)
            .and_then(|q| self.probe.preview(&q, MONTHLY_MAX_GROUPS));
        match r {
            Ok(p) => Some(signals::parse_monthly(
                literals,
                &p.rows,
                self.min_cell,
                p.truncated,
            )),
            Err(e) => {
                self.fail(owner, table, "monthly", &e);
                None
            }
        }
    }

    /// Usage evidence for `tables` from every source the engine has (§3.5): one aggregate query
    /// per source. A source that is off or not readable is reported, not an error.
    fn usage(&mut self, tables: &[&KirObject], report: &mut Vec<Value>) -> Vec<UsageSignal> {
        let names: Vec<TableName> = tables
            .iter()
            .map(|t| TableName {
                owner: s(t, "owner").to_string(),
                table: t.name.clone(),
            })
            .collect();
        let mut out = Vec::new();
        for src in usage::sources(self.flavor) {
            let available = match usage::available_sql(*src) {
                None => Ok(true),
                Some(q) => number(self.probe, q).map(|n| n > 0),
            };
            let state = match available {
                Ok(false) => json!({"source": src.name(), "state": "off"}),
                Err(e) => {
                    json!({"source": src.name(), "state": "unavailable", "reason": redact(&e, self.redaction)})
                }
                Ok(true) => {
                    let r = usage::usage_sql(*src, &names)
                        .and_then(|q| self.probe.preview(&q, USAGE_MAX_ROWS));
                    match r {
                        Ok(p) => {
                            let found = usage::parse_usage(*src, &names, &p.rows);
                            let n = found.len();
                            out.extend(found.into_iter().map(|u| UsageSignal {
                                database: self.db.name.clone(),
                                scope: src.scope().into(),
                                includes_own_reads: src.includes_own_reads(),
                                table: u,
                            }));
                            json!({"source": src.name(), "state": "read", "tables": n, "truncated": p.truncated})
                        }
                        Err(e) => {
                            json!({"source": src.name(), "state": "unavailable", "reason": redact(&e, self.redaction)})
                        }
                    }
                }
            };
            report.push(state);
        }
        out
    }

    fn grain(&mut self, t: &KirObject) -> Option<GrainSignal> {
        let (owner, table) = (s(t, "owner"), t.name.as_str());
        let declared: Option<Vec<String>> = t
            .properties
            .get("primary_key")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty());
        let rows = match known_rows(t).filter(|_| declared.is_some()) {
            Some(n) => n,
            None => {
                match rows_sql(self.flavor, owner, table).and_then(|q| number(self.probe, &q)) {
                    Ok(n) => n,
                    Err(e) => {
                        self.fail(owner, table, "keys", &e);
                        return None;
                    }
                }
            }
        };
        let search = declared.is_none().then(|| {
            let cands = signals::key_candidates(self.flavor, columns(t), KEY_CANDIDATES);
            let (flavor, probe) = (self.flavor, self.probe);
            let mut ask = |set: &[String]| {
                signals::distinct_tuples_sql(flavor, owner, table, set)
                    .and_then(|q| number(probe, &q))
            };
            let mut r =
                signals::search_keys(&cands, rows, KEY_MAX_WIDTH, KEY_MAX_QUERIES, &mut ask);
            r.errors = r.errors.iter().map(|e| redact(e, self.redaction)).collect();
            r
        });
        Some(GrainSignal {
            database: self.db.name.clone(),
            owner: owner.to_string(),
            table: table.to_string(),
            rows,
            declared,
            search,
        })
    }
}

fn rows_sql(flavor: Flavor, owner: &str, table: &str) -> Result<String, String> {
    let count = match flavor {
        Flavor::ClickHouse => "count()",
        _ => "COUNT(*)",
    };
    Ok(format!(
        "SELECT {count} FROM {}",
        ekos_observation_sdk::profile::table_ref(flavor, owner, table)?
    ))
}

fn tier_name(p: DatabaseProfile) -> Option<&'static str> {
    match p {
        DatabaseProfile::P0 => None,
        DatabaseProfile::P1 => Some("p1"),
        DatabaseProfile::P2 => Some("p2"),
    }
}

fn wants(opts: &RunOpts<'_>, signal: &str) -> bool {
    opts.signals.is_empty() || opts.signals.iter().any(|s| s == signal)
}

/// What one database run measured.
#[derive(Default)]
struct Measured {
    columns: Vec<ColumnSignal>,
    grain: Vec<GrainSignal>,
    implications: Vec<ImplicationSignal>,
    history: Vec<HistorySignal>,
    usage: Vec<UsageSignal>,
    conformance: Vec<ConformanceSignal>,
    /// RFC 0277: per table, the counts and conventions of its text columns.
    conventions: Vec<MeasuredTable>,
    errors: Vec<Value>,
}

/// (value, month) groups read per coded column.
const MONTHLY_MAX_GROUPS: usize = 50_000;
/// Rows read from a usage query (tables × statement kinds).
const USAGE_MAX_ROWS: usize = 100_000;

/// Coded columns with at most this many values are conditioned on (RFC `conditional_max_distinct`).
const CONDITIONAL_MAX_VALUES: usize = 32;
/// Columns tested for nulls per conditioned column (RFC `conditional_max_pairs`, per X).
const CONDITIONAL_MAX_TARGETS: usize = 40;

impl Measure<'_> {
    fn conditional(
        &mut self,
        t: &KirObject,
        column: &str,
        literals: &[String],
    ) -> Vec<ImplicationSignal> {
        let (owner, table) = (s(t, "owner"), t.name.as_str());
        if literals.len() > CONDITIONAL_MAX_VALUES
            || ekos_common::pii::classify_name(column).is_some()
        {
            return Vec::new();
        }
        let ys = signals::conditional_targets(columns(t), column, CONDITIONAL_MAX_TARGETS);
        if ys.is_empty() {
            return Vec::new();
        }
        let rows = signals::conditional_sql(self.flavor, owner, table, column, literals, &ys)
            .and_then(|q| self.probe.preview(&q, 10_000).map(|p| p.rows));
        match rows {
            Ok(rows) => signals::parse_implications(literals, &ys, &rows)
                .into_iter()
                .map(|i| ImplicationSignal {
                    database: self.db.name.clone(),
                    owner: owner.into(),
                    table: table.into(),
                    column: column.into(),
                    value: i.value,
                    then_column: i.then_column,
                    then: i.then,
                    support: i.support,
                })
                .collect(),
            Err(e) => {
                self.fail(owner, table, "conditional", &e);
                Vec::new()
            }
        }
    }

    /// RFC 0254 §3.4: per text column code converts, the values that would not convert. Counts.
    fn conformance(&mut self, target: &CastTarget) -> Option<ConformanceSignal> {
        let sql = signals::conformance_sql(
            self.flavor,
            &target.owner,
            &target.table,
            &target.column,
            &target.class,
            target.format.as_deref(),
        );
        let r = sql
            .and_then(|q| self.probe.preview(&q, 1))
            .and_then(|r| r.single_number().ok_or_else(|| "no counts".to_string()));
        match r {
            Ok(n) if n.len() == 2 => Some(ConformanceSignal {
                database: target.database.clone(),
                owner: target.owner.clone(),
                table: target.table.clone(),
                column: target.column.clone(),
                class: target.class.clone(),
                format: target.format.clone(),
                non_null: n[0],
                failing: n[1],
            }),
            Ok(_) => None,
            Err(e) => {
                self.fail(&target.owner, &target.table, "cast", &e);
                None
            }
        }
    }

    fn history(&mut self, t: &KirObject) -> Vec<HistorySignal> {
        let (owner, table) = (s(t, "owner"), t.name.as_str());
        let mut out = Vec::new();
        for p in signals::history_patterns(self.flavor, columns(t)) {
            let r = signals::history_sql(self.flavor, owner, table, &p)
                .and_then(|q| self.probe.preview(&q, 1))
                .and_then(|r| r.single_number().ok_or_else(|| "no counts".to_string()));
            match r {
                Ok(n) if n.len() == 2 => out.push(HistorySignal {
                    database: self.db.name.clone(),
                    owner: owner.into(),
                    table: table.into(),
                    kind: p.kind,
                    columns: p.columns,
                    rows: n[0],
                    measured: n[1],
                }),
                Ok(_) => {}
                Err(e) => self.fail(owner, table, "history", &e),
            }
        }
        out
    }
}

impl Measure<'_> {
    /// RFC 0277: one table's conventions — counts per text column, then formats, placeholders and
    /// kinds of rows where the counts call for them. Counts and short code literals only.
    fn conventions(&mut self, t: &KirObject) -> Option<MeasuredTable> {
        let (owner, table) = (s(t, "owner"), t.name.as_str());
        let text = conv_sql::text_columns(self.flavor, columns(t));
        if text.is_empty() {
            return None;
        }
        let first = conv_sql::counts_sql(self.flavor, owner, table, &text)
            .and_then(|q| self.probe.preview(&q, 1))
            .and_then(|p| {
                p.rows
                    .first()
                    .and_then(|r| conv_sql::parse_counts(text.len(), r))
                    .ok_or_else(|| "the counts query returned no row".to_string())
            });
        let (rows, counts) = match first {
            Ok(x) => x,
            Err(e) => {
                self.fail(owner, table, "conventions", &e);
                return None;
            }
        };
        let others: Vec<(String, String)> = columns(t)
            .iter()
            .filter_map(|c| {
                Some((
                    c["name"].as_str()?.to_string(),
                    c["data_type"].as_str().unwrap_or_default().to_string(),
                ))
            })
            .collect();
        let mut out = MeasuredTable {
            database: self.db.name.clone(),
            owner: owner.to_string(),
            table: table.to_string(),
            rows,
            columns: Vec::new(),
        };
        for ((name, quoted), c) in text.iter().zip(&counts) {
            let stats = self.column_conventions(owner, table, (name, quoted), rows, c, &others);
            out.columns.push((name.clone(), stats));
        }
        Some(out)
    }

    /// One text column's stats from its counts, reading formats, placeholders and kinds of rows
    /// when they may apply.
    fn column_conventions(
        &mut self,
        owner: &str,
        table: &str,
        (name, col): (&str, &str),
        rows: u64,
        c: &conv_sql::ColumnCounts,
        others: &[(String, String)],
    ) -> ColumnStats {
        let nulls = rows.saturating_sub(c.non_null);
        let unique = c.distinct > 0 && c.distinct == c.non_null && nulls == 0;
        let mut k = Conventions {
            blank_spaces: c.blank_spaces,
            ..Default::default()
        };
        if c.distinct >= conv::TWIN_MIN_VALUES as u64
            && let Some(q) = conv_sql::formats_sql(self.flavor, owner, table, col)
        {
            match self
                .probe
                .preview(&q, 1)
                .map(|p| p.rows.first().and_then(|r| conv_sql::parse_formats(r)))
            {
                Ok(Some(
                    [
                        values,
                        integer,
                        decimal,
                        year,
                        year_month,
                        time,
                        leading_zero,
                        date_like,
                    ],
                )) => {
                    // A twin is a set of codes or labels: not an identifier, not mostly dates.
                    if !unique
                        && c.distinct <= TWIN_MAX_VALUES
                        && !conv::is_key_name(name)
                        && date_like * 2 <= values
                    {
                        self.twin_candidates.push(TwinCandidate {
                            owner: owner.to_string(),
                            table: table.to_string(),
                            column: name.to_string(),
                            distinct: c.distinct,
                        });
                    }
                    let f = conv::FormatCounts {
                        values,
                        integer,
                        decimal,
                        year,
                        year_month,
                        time,
                        leading_zero,
                    };
                    k.format = conv::classify_format_counts(name, &f, unique);
                }
                Ok(None) => {}
                Err(e) => self.fail(owner, table, "conventions", &e),
            }
        }
        // In a column of numbers, a sign or a dash is a result, not a gap (as at bench prepare).
        if k.format.is_none()
            && c.distinct >= conv::PLACEHOLDER_MIN_DISTINCT
            && let Some(q) = conv_sql::placeholders_sql(self.flavor, owner, table, col)
        {
            match self.probe.preview(&q, 100) {
                Ok(p) => {
                    let found: Vec<(String, u64)> = conv_sql::parse_value_counts(&p.rows)
                        .into_iter()
                        .filter(|(v, _)| conv::is_placeholder(v))
                        .collect();
                    k.placeholders = conv::placeholders(&found, rows, c.distinct);
                }
                Err(e) => self.fail(owner, table, "conventions", &e),
            }
        }
        if !unique {
            k.rows_per_value_tenths = conv::rows_per_value(rows, nulls, c.distinct);
        }
        if conv_sql::may_be_grain(name, c) {
            let rest: Vec<(String, String)> =
                others.iter().filter(|(o, _)| o != name).cloned().collect();
            match conv_sql::grain_sql(self.flavor, owner, table, col, &rest)
                .and_then(|q| self.probe.preview(&q, 8))
            {
                Ok(p) => k.grain = conv::grain(&conv_sql::parse_grain(&rest, &p.rows)),
                Err(e) => self.fail(owner, table, "conventions", &e),
            }
        }
        ColumnStats {
            nulls,
            empty: c.empty,
            distinct: c.distinct,
            unique,
            conventions: k,
            ..Default::default()
        }
    }
}

impl Measure<'_> {
    /// RFC 0277: columns of different tables holding the same values. Each candidate's salted
    /// MinHash signature is computed by the database; a pair whose signatures suggest it is checked
    /// exactly on distinct values. Only digests and counts leave the database.
    fn twins(&mut self, measured: &mut [MeasuredTable]) {
        let (Some(salt), true) = (self.salt, self.twin_candidates.len() >= 2) else {
            return;
        };
        let candidates = std::mem::take(&mut self.twin_candidates);
        let mut signed = Vec::new();
        for c in candidates {
            let sig =
                overlap::signature_sql(self.flavor, &c.owner, &c.table, &c.column, salt, false)
                    .and_then(|q| self.probe.preview(&q, 1))
                    .and_then(|p| {
                        p.rows
                            .first()
                            .and_then(|r| overlap::parse_signature(r))
                            .ok_or_else(|| "the signature query returned no row".to_string())
                    });
            match sig {
                Ok(sig) => signed.push((c, sig)),
                Err(e) => self.fail(&c.owner, &c.table, "conventions", &e),
            }
        }
        let mut proposals: Vec<(f64, usize, usize)> = Vec::new();
        for i in 0..signed.len() {
            for j in i + 1..signed.len() {
                let ((a, sa), (b, sb)) = (&signed[i], &signed[j]);
                // Same schema, different tables: a note names the other table without its
                // schema, and two schemas of small codes match by chance.
                if a.owner != b.owner
                    || a.table == b.table
                    || !conv::twin_names(&a.column, &b.column)
                {
                    continue;
                }
                let (small, large) = if a.distinct <= b.distinct {
                    (sa, sb)
                } else {
                    (sb, sa)
                };
                let est = overlap::containment(small, large);
                if est >= TWIN_PROPOSE {
                    proposals.push((est, i, j));
                }
            }
        }
        proposals.sort_by(|x, y| y.0.total_cmp(&x.0));
        for (_, i, j) in proposals.into_iter().take(TWIN_MAX_CHECKS) {
            let (a, b) = (signed[i].0.clone(), signed[j].0.clone());
            let (small, large) = if a.distinct <= b.distinct {
                (&a, &b)
            } else {
                (&b, &a)
            };
            if self.shared_share(small, large) >= conv::TWIN_SHARE {
                mark_twin(measured, &a, &b);
                mark_twin(measured, &b, &a);
            }
        }
    }

    /// The share of `small`'s distinct non-blank values found in `large` (0 when it has fewer
    /// than the minimum, or the check failed).
    fn shared_share(&mut self, small: &TwinCandidate, large: &TwinCandidate) -> f64 {
        let flavor = self.flavor;
        let quoted = |c: &TwinCandidate| ekos_observation_sdk::profile::ident(flavor, &c.column);
        let r = quoted(small)
            .and_then(|sc| quoted(large).map(|lc| (sc, lc)))
            .and_then(|(sc, lc)| {
                conv_sql::shared_values_sql(
                    flavor,
                    (&small.owner, &small.table, &sc),
                    (&large.owner, &large.table, &lc),
                )
            })
            .and_then(|q| self.probe.preview(&q, 1))
            .map(|p| p.single_number().unwrap_or_default());
        match r {
            Ok(n) if n.len() == 2 && n[0] >= conv::TWIN_MIN_VALUES as i64 => {
                n[1] as f64 / n[0] as f64
            }
            Ok(_) => 0.0,
            Err(e) => {
                self.fail(&small.owner, &small.table, "conventions", &e);
                0.0
            }
        }
    }
}

/// Notes on `of`'s column that `other` holds the same values (at most three per column).
fn mark_twin(measured: &mut [MeasuredTable], of: &TwinCandidate, other: &TwinCandidate) {
    let Some(stats) = measured
        .iter_mut()
        .find(|t| t.owner == of.owner && t.table == of.table)
        .and_then(|t| t.columns.iter_mut().find(|(c, _)| *c == of.column))
        .map(|(_, s)| s)
    else {
        return;
    };
    let twins = &mut stats.conventions.twins;
    let entry = (other.table.clone(), other.column.clone());
    if twins.len() < 3 && !twins.contains(&entry) {
        twins.push(entry);
    }
}

/// `<state>/profile/conventions.json`: what the latest run measured per live table (RFC 0277).
pub fn conventions_path(config: &EkosConfig, cwd: &Path) -> PathBuf {
    config
        .ekos_dir(cwd)
        .join("profile")
        .join("conventions.json")
}

/// The tables the latest run measured conventions for; empty before the first run.
pub fn load_conventions(config: &EkosConfig, cwd: &Path) -> Vec<MeasuredTable> {
    std::fs::read(conventions_path(config, cwd))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| serde_json::from_value(v["tables"].clone()).ok())
        .unwrap_or_default()
}

/// Whether this run reads conventions from `db`: asked for by name, or every signal at `p2`
/// (they scan each text column, more than a `p1` profile promises).
fn wants_conventions(opts: &RunOpts<'_>, db: &DatabaseConfig) -> bool {
    if opts.signals.is_empty() {
        db.profile == DatabaseProfile::P2
    } else {
        wants(opts, "conventions")
    }
}

/// RFC 0254 §3.4: the conversions code applies to `database`'s text columns, measured into
/// `out`. Returns how many could not be measured.
fn measure_conversions(
    m: &mut Measure<'_>,
    objects: &[KirObject],
    database: &str,
    max_rows: i64,
    out: &mut Vec<ConformanceSignal>,
) -> usize {
    let mut not_measurable = 0usize;
    for target in ekos_semantic::code_vs_data::cast_targets(objects)
        .iter()
        .filter(|c| c.database == database)
    {
        // A conversion whose rules EKOS cannot state as a pattern (a number format: engines
        // read `to_number(x, '999.99')` each their own way; Informix) is left unmeasured.
        let measurable = match m.flavor {
            Flavor::SqlServer => target.format.is_none(),
            Flavor::Informix => false,
            _ => signals::conformance_pattern(&target.class, target.format.as_deref()).is_some(),
        };
        if !measurable {
            not_measurable += 1;
            continue;
        }
        let rows = live_tables(objects, database)
            .into_iter()
            .find(|t| t.name == target.table && s(t, "owner") == target.owner)
            .and_then(known_rows);
        if max_rows > 0 && rows.is_some_and(|n| n > max_rows) {
            continue;
        }
        out.extend(m.conformance(target));
    }
    not_measurable
}

/// One database: coverage and implications per coded column, grain and history per table.
fn measure_database(
    db: &DatabaseConfig,
    objects: &[KirObject],
    literals: &BTreeMap<(String, String), BTreeSet<String>>,
    opts: &RunOpts<'_>,
    redaction: &RedactionConfig,
    salt: Option<&str>,
    report: &mut Vec<Value>,
) -> Measured {
    let Some(tier) = tier_name(db.profile) else {
        report.push(json!({"database": db.name, "skipped": "profile = p0 measures no signal; set p1 or p2"}));
        return Measured::default();
    };
    let target = Target::Database(db.clone());
    let (worker, status) = ProbeWorker::start(&target, opts.allow_writable_role);
    let Some(worker) = worker else {
        let why = match status {
            Some(Err(e)) => redact(&e, redaction),
            _ => "not connected".into(),
        };
        report.push(json!({"database": db.name, "skipped": why}));
        return Measured::default();
    };
    let mut m = Measure {
        db,
        flavor: flavor(db.kind),
        probe: &worker,
        redaction,
        tier,
        min_cell: opts.min_cell,
        salt,
        twin_candidates: Vec::new(),
        errors: Vec::new(),
    };
    let mut out = Measured::default();
    let mut skipped = 0usize;
    let tables = live_tables(objects, &db.name);
    // First, before this run's own reads reach the database's counters.
    let mut usage_report = Vec::new();
    if wants(opts, "usage") && !tables.is_empty() {
        out.usage = m.usage(&tables, &mut usage_report);
    }
    for t in tables {
        if opts.max_rows > 0 && known_rows(t).is_some_and(|n| n > opts.max_rows) {
            skipped += 1;
            continue;
        }
        for c in columns(t) {
            let Some(name) = c["name"].as_str() else {
                continue;
            };
            let Some(lits) = literals.get(&(tail(&t.name), name.to_lowercase())) else {
                continue;
            };
            let lits: Vec<String> = lits.iter().cloned().collect();
            if wants(opts, "literal") {
                out.columns.extend(m.coverage(
                    t,
                    name,
                    &lits,
                    (wants(opts, "temporal"), wants(opts, "monthly")),
                ));
            }
            if wants(opts, "conditional") {
                out.implications.extend(m.conditional(t, name, &lits));
            }
        }
        if wants(opts, "keys") {
            out.grain.extend(m.grain(t));
        }
        if wants(opts, "history") {
            out.history.extend(m.history(t));
        }
        if wants_conventions(opts, db) {
            out.conventions.extend(m.conventions(t));
        }
    }
    m.twins(&mut out.conventions);
    let not_measurable = if wants(opts, "cast") {
        measure_conversions(
            &mut m,
            objects,
            &db.name,
            opts.max_rows,
            &mut out.conformance,
        )
    } else {
        0
    };
    report.push(json!({
        "database": db.name, "tier": tier, "columns": out.columns.len(), "tables": out.grain.len(),
        "implications": out.implications.len(), "history_patterns": out.history.len(),
        "usage_tables": out.usage.len(), "usage_sources": usage_report,
        "conversions": out.conformance.len(), "conversions_not_measurable": not_measurable,
        "conventions_read": wants_conventions(opts, db), "conventions_tables": out.conventions.len(),
        "skipped_large": skipped, "errors": m.errors.len(),
    }));
    out.errors = m.errors;
    out
}

fn kid(key: &str) -> KirId {
    KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, key.as_bytes()))
}

/// The `GrainCandidate` of one table, with its evidence (no counts in the evidence text).
fn grain_object(g: &GrainSignal, table_id: KirId, measured_at: &str) -> (KirObject, KirEvidence) {
    let key = format!("grain-candidate:{table_id}");
    let (source, keys): (&str, Vec<Vec<String>>) = match (&g.declared, &g.search) {
        (Some(pk), _) => ("declared", vec![pk.clone()]),
        (None, Some(r)) if !r.keys.is_empty() => ("measured", r.keys.clone()),
        _ => ("none", Vec::new()),
    };
    let mut o = KirObject::new(
        format!("grain of {}.{}", g.owner, g.table),
        ObjectKind::Custom(GRAIN.into()),
    );
    o.id = kid(&key);
    for (k, v) in [
        (
            "status",
            json!(if source == "declared" {
                "declared"
            } else {
                "hypothesis"
            }),
        ),
        ("database", json!(g.database)),
        ("owner", json!(g.owner)),
        ("table", json!(g.table)),
        ("source", json!(source)),
        ("key", json!(keys.first())),
        ("keys", json!(keys)),
        ("rows", json!(g.rows)),
        ("tested", json!(g.search.as_ref().map(|r| r.tested))),
        (
            "exhausted",
            json!(g.search.as_ref().is_some_and(|r| r.exhausted)),
        ),
        ("exact", json!(true)),
        ("measured_at", json!(measured_at)),
    ] {
        o.properties.insert(k.into(), v);
    }
    let mut ev = KirEvidence::new(
        SourceLocation {
            path: format!("profile://{}/{}.{}", g.database, g.owner, g.table),
            line: None,
            column: None,
        },
        match source {
            "declared" => format!(
                "{}.{}: primary key declared in the catalog",
                g.owner, g.table
            ),
            _ => format!(
                "{}.{}: distinct non-null tuples counted per column set (RFC 0252 key search)",
                g.owner, g.table
            ),
        },
    );
    ev.id = kid(&format!("{key}:evidence"));
    o.evidence = vec![ev.id];
    (o, ev)
}

/// `ekos profile run`.
pub async fn run(config: &EkosConfig, cwd: &Path, opts: RunOpts<'_>) -> Result<()> {
    let dbs: Vec<&DatabaseConfig> = config
        .databases
        .iter()
        .filter(|d| opts.database.is_none_or(|n| n == d.name))
        .collect();
    if dbs.is_empty() {
        bail!(match opts.database {
            Some(n) => format!("no database {n:?} in this project (ekos database list)"),
            None => "this project has no [[databases]] to profile (ekos database add)".into(),
        });
    }
    let ledger = super::store::open_store(config, cwd)?;
    let objects = ledger.all_objects()?;
    let items = super::semantics::items_in(config, cwd, &*ledger)?;
    let literals = code_literals(&items);
    let redaction = config.redaction_config();
    let measured_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    // RFC 0277: twin signatures use the project's salt, as `ekos relationships discover` does.
    let salt = if dbs.iter().any(|d| wants_conventions(&opts, d)) {
        Some(super::relationships::salt(config, cwd)?)
    } else {
        None
    };
    // Probes are synchronous and may block: one database at a time, off the async runtime.
    let mut all = Measured::default();
    let mut report: Vec<Value> = Vec::new();
    for db in dbs {
        let m = tokio::task::block_in_place(|| {
            measure_database(
                db,
                &objects,
                &literals,
                &opts,
                &redaction,
                salt.as_deref(),
                &mut report,
            )
        });
        all.columns.extend(m.columns);
        all.grain.extend(m.grain);
        all.implications.extend(m.implications);
        all.history.extend(m.history);
        all.usage.extend(m.usage);
        all.conformance.extend(m.conformance);
        all.conventions.extend(m.conventions);
        all.errors.extend(m.errors);
    }
    // M5 (QA): a column following a declared foreign key (in any database: a copy keeps the
    // source's columns) takes its values from the parent table — not "values no code names".
    let fks = super::relationships::declared(&objects, &ledger.all_relationships()?);
    for c in &mut all.columns {
        let (t, col) = (tail(&c.table), c.column.to_lowercase());
        c.references = fks
            .iter()
            .find(|(ct, cc, _, _)| *ct == t && *cc == col)
            .map(|(_, _, pt, pc)| format!("{pt}.{pc}"));
    }
    let errors = all.errors;
    // A database that could not be read keeps its last good measurement: a connection failure must
    // not make its questions obsolete or its counts vanish.
    let skipped: Vec<String> = report
        .iter()
        .filter(|r| {
            r.get("skipped").is_some()
                && r["skipped"]
                    .as_str()
                    .is_some_and(|w| !w.starts_with("profile = p0"))
        })
        .filter_map(|r| r["database"].as_str().map(str::to_string))
        .collect();
    let previous = load(config, cwd);
    let mut kept_ids = Vec::new();
    if let Some(prev) = previous.as_ref().filter(|_| !skipped.is_empty()) {
        let keep = |db: &String| skipped.contains(db);
        all.columns
            .extend(prev.columns.iter().filter(|c| keep(&c.database)).cloned());
        all.grain
            .extend(prev.grain.iter().filter(|g| keep(&g.database)).cloned());
        all.implications.extend(
            prev.implications
                .iter()
                .filter(|i| keep(&i.database))
                .cloned(),
        );
        all.history
            .extend(prev.history.iter().filter(|h| keep(&h.database)).cloned());
        all.usage
            .extend(prev.usage.iter().filter(|u| keep(&u.database)).cloned());
        all.conformance.extend(
            prev.conformance
                .iter()
                .filter(|c| keep(&c.database))
                .cloned(),
        );
        let prev_ids = grain_ids(config, cwd).unwrap_or_default();
        kept_ids = objects
            .iter()
            .filter(|o| prev_ids.contains(&o.id.to_string()) && keep(&s(o, "database").to_string()))
            .map(|o| o.id.to_string())
            .collect();
    }
    let signals = DataSignals {
        rfc: "0252".into(),
        measured_at: measured_at.clone(),
        dead_after_months: opts.dead_after_months,
        columns: all.columns,
        grain: all.grain,
        implications: all.implications,
        history: all.history,
        usage: all.usage,
        conformance: all.conformance,
    };
    let mut grain_ids = write_grain(&*ledger, &objects, &signals)?;
    for id in kept_ids {
        if !grain_ids.contains(&id) {
            grain_ids.push(id);
        }
    }
    // §3.2(e): history evidence on the current write behaviour, now rather than at the next commit.
    let mut behaviour: Vec<KirObject> = objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == ekos_semantic::write_behaviour::KIND))
        .cloned()
        .collect();
    if ekos_semantic::data_usage::attach_history(&mut behaviour, &signals) > 0 {
        for o in behaviour
            .iter()
            .filter(|o| o.properties.contains_key("data_history"))
        {
            ledger.append_object(o)?;
        }
    }
    let path = current_path(config, cwd);
    tokio::fs::create_dir_all(path.parent().expect("a state directory")).await?;
    let mut doc = serde_json::to_value(&signals)?;
    doc["grain_ids"] = json!(grain_ids);
    doc["errors"] = json!(errors);
    doc["report"] = json!(report);
    tokio::fs::write(&path, serde_json::to_vec_pretty(&doc)?)
        .await
        .with_context(|| format!("writing {}", path.display()))?;
    write_conventions(config, cwd, &measured_at, all.conventions, &report).await?;
    // Fold into the meanings now, not at the next commit.
    let folded = super::semantics::commit_step(config, cwd, &*ledger, true).await?;
    // RFC 0254: the questions and code-vs-data findings the new measurements raise.
    let questions = super::questions::commit_step(config, cwd, &*ledger)?;
    ekos_common::run_log::emit(
        "profile",
        "profile run finished",
        &json!({
            "columns": signals.columns.len(), "tables": signals.grain.len(), "errors": errors.len(),
        }),
    );
    if opts.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&summary(&signals, &doc, folded.as_ref().map(|f| &f.0)))?
        );
    } else {
        print_summary(&signals, &doc, folded.as_ref().map(|f| &f.0), &path);
        if let Some(q) = &questions {
            println!("{}", super::questions::summary_line(q));
        }
    }
    if !skipped.is_empty() {
        bail!(
            "not measured: {} — their last measurement was kept",
            skipped.join(", ")
        );
    }
    Ok(())
}

/// RFC 0277: writes `conventions.json`. A database this run did not read conventions from keeps
/// its previous tables, so a connection failure or a run of other signals loses nothing.
async fn write_conventions(
    config: &EkosConfig,
    cwd: &Path,
    measured_at: &str,
    mut tables: Vec<MeasuredTable>,
    report: &[Value],
) -> Result<()> {
    let read: BTreeSet<&str> = report
        .iter()
        .filter(|r| r["conventions_read"].as_bool() == Some(true))
        .filter_map(|r| r["database"].as_str())
        .collect();
    let previous = load_conventions(config, cwd);
    if tables.is_empty() && previous.is_empty() {
        return Ok(());
    }
    tables.extend(
        previous
            .into_iter()
            .filter(|t| !read.contains(t.database.as_str())),
    );
    tables
        .sort_by(|a, b| (&a.database, &a.owner, &a.table).cmp(&(&b.database, &b.owner, &b.table)));
    let path = conventions_path(config, cwd);
    let doc = json!({"rfc": "0277", "measured_at": measured_at, "tables": tables});
    tokio::fs::write(&path, serde_json::to_vec_pretty(&doc)?)
        .await
        .with_context(|| format!("writing {}", path.display()))
}

/// Appends one `GrainCandidate` per measured table; returns their ids.
fn write_grain(
    ledger: &dyn KnowledgeStore,
    objects: &[KirObject],
    signals: &DataSignals,
) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for g in &signals.grain {
        let Some(t) = objects.iter().find(|o| {
            o.kind == ObjectKind::Table
                && s(o, "origin") == "live"
                && s(o, "database") == g.database
                && s(o, "owner") == g.owner
                && o.name == g.table
        }) else {
            continue;
        };
        let (o, ev) = grain_object(g, t.id, &signals.measured_at);
        ledger.append_evidence(&ev)?;
        ledger.append_object(&o)?;
        ledger.append_relationship(&KirRelationship::deterministic(
            RelationshipKind::Custom(business_semantics::DESCRIBES.into()),
            o.id,
            t.id,
            "",
        ))?;
        ids.push(o.id.to_string());
    }
    Ok(ids)
}

fn summary(
    signals: &DataSignals,
    doc: &Value,
    folded: Option<&ekos_semantic::business_semantics::SemanticsStats>,
) -> Value {
    let (dead, never, data_only): (usize, usize, usize) = folded
        .map(|s| (s.dead_codes, s.never_seen_codes, s.data_only_gaps))
        .unwrap_or_default();
    let (before, new_cols) = folded
        .map(|s| (s.data_before_code, s.new_value_columns))
        .unwrap_or_default();
    let used: BTreeSet<(&str, &str, &str)> = signals
        .usage
        .iter()
        .map(|u| {
            (
                u.database.as_str(),
                u.table.owner.as_str(),
                u.table.table.as_str(),
            )
        })
        .collect();
    let written: BTreeSet<(&str, &str, &str)> = signals
        .usage
        .iter()
        .filter(|u| u.table.counts.iter().any(|c| c.is_write() && c.count > 0))
        .map(|u| {
            (
                u.database.as_str(),
                u.table.owner.as_str(),
                u.table.table.as_str(),
            )
        })
        .collect();
    json!({
        "measured_at": signals.measured_at,
        "columns": signals.columns.len(),
        "tables": signals.grain.len(),
        "grain": {
            "declared": signals.grain.iter().filter(|g| g.declared.is_some()).count(),
            "measured": signals.grain.iter().filter(|g| g.search.as_ref().is_some_and(|r| !r.keys.is_empty())).count(),
            "none": signals.grain.iter().filter(|g| g.declared.is_none() && g.search.as_ref().is_none_or(|r| r.keys.is_empty())).count(),
        },
        "code_values_measured": folded.map(|s| s.data_values_measured),
        "implications": signals.implications.len(),
        "history_patterns": signals.history.len(),
        "dead_codes": dead,
        "never_seen_codes": never,
        "data_only_gaps": data_only,
        "data_before_code": before,
        "new_value_columns": new_cols,
        "monthly_columns": signals.columns.iter().filter(|c| c.coverage.monthly.is_some()).count(),
        "usage": {"tables": used.len(), "written": written.len()},
        "semantics": folded.is_some(),
        "databases": doc["report"],
        "errors": doc["errors"],
    })
}

fn print_summary(
    signals: &DataSignals,
    doc: &Value,
    folded: Option<&ekos_semantic::business_semantics::SemanticsStats>,
    path: &Path,
) {
    let v = summary(signals, doc, folded);
    for d in v["databases"].as_array().into_iter().flatten() {
        match d.get("skipped") {
            Some(why) => println!(
                "{}: skipped — {}",
                d["database"].as_str().unwrap_or(""),
                why.as_str().unwrap_or("")
            ),
            None => println!(
                "{} ({}): {} coded column(s), {} table(s), {} skipped as too large, {} error(s)",
                d["database"].as_str().unwrap_or(""),
                d["tier"].as_str().unwrap_or(""),
                d["columns"],
                d["tables"],
                d["skipped_large"],
                d["errors"]
            ),
        }
    }
    println!(
        "Grain: {} declared, {} found by key search, {} without a key.",
        v["grain"]["declared"], v["grain"]["measured"], v["grain"]["none"]
    );
    for d in doc["report"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["conventions_read"] == true)
    {
        println!(
            "Conventions: {} table(s) of {} (blanks, placeholders, text formats, kinds of rows; read by `ekos sql generate`).",
            d["conventions_tables"],
            d["database"].as_str().unwrap_or("")
        );
    }
    println!(
        "Implications: {} (a code value that always or never comes with another column set); history patterns: {}.",
        v["implications"], v["history_patterns"]
    );
    if v["semantics"] == true {
        println!(
            "Code values: {} measured, {} dead, {} never seen in data; {} column(s) hold values no code names.",
            v["code_values_measured"], v["dead_codes"], v["never_seen_codes"], v["data_only_gaps"]
        );
        println!(
            "Against the code's history: {} code value(s) the data held before the code named them; {} column(s) whose unnamed values all appeared after the code last changed.",
            v["data_before_code"], v["new_value_columns"]
        );
    } else {
        println!(
            "[semantics] is off: the signals are in {} but no meaning carries them.",
            path.display()
        );
    }
    println!(
        "Per-month usage: {} coded column(s). Usage evidence: {} table(s), {} of them written by someone.",
        v["monthly_columns"], v["usage"]["tables"], v["usage"]["written"]
    );
    for d in v["databases"].as_array().into_iter().flatten() {
        for u in d["usage_sources"].as_array().into_iter().flatten() {
            println!(
                "  {} usage from {}: {}{}",
                d["database"].as_str().unwrap_or(""),
                u["source"].as_str().unwrap_or(""),
                u["state"].as_str().unwrap_or(""),
                u["reason"]
                    .as_str()
                    .map(|r| format!(" — {r}"))
                    .unwrap_or_default()
            );
        }
    }
    for e in v["errors"].as_array().into_iter().flatten().take(10) {
        println!(
            "  error {}.{} ({}): {}",
            e["owner"].as_str().unwrap_or(""),
            e["table"].as_str().unwrap_or(""),
            e["signal"].as_str().unwrap_or(""),
            e["error"].as_str().unwrap_or("")
        );
    }
}

/// What the code's history says about a column's values (RFC 0252 §3.2(b)), from the current
/// semantics items: `code_history` per code value, and `new` / `code_last_changed` of the column's
/// data-only gap per database.
#[derive(Default)]
struct CodeDates {
    /// (table, column, value) → `code_history`.
    values: BTreeMap<(String, String, String), Value>,
    /// (table, column, database) → `{new, code_last_changed}`.
    columns: BTreeMap<(String, String, String), Value>,
}

impl CodeDates {
    fn from_items(items: &[KirObject]) -> Self {
        let mut d = CodeDates::default();
        for o in items {
            let key = |third: &str| {
                (
                    tail(s(o, "table")),
                    s(o, "column").to_lowercase(),
                    third.to_string(),
                )
            };
            if let Some(h) = o.properties.get("code_history") {
                d.values.insert(key(s(o, "value")), h.clone());
            }
            if let Some(n) = o.properties.get("new") {
                d.columns.insert(
                    key(s(o, "database")),
                    json!({"new": n, "code_last_changed": o.properties.get("code_last_changed")}),
                );
            }
        }
        d
    }

    fn load(config: &EkosConfig, cwd: &Path, ledger: &dyn ekos_ledger::KnowledgeReader) -> Self {
        super::semantics::items_in(config, cwd, ledger)
            .map(|items| Self::from_items(&items))
            .unwrap_or_default()
    }

    /// A column's signal as JSON with the code's dates beside the data's.
    fn column_json(&self, c: &ColumnSignal) -> Value {
        let mut v = serde_json::to_value(c).unwrap_or_default();
        let (t, col) = (tail(&c.table), c.column.to_lowercase());
        let hist: serde_json::Map<String, Value> = c
            .coverage
            .literals
            .keys()
            .filter_map(|l| {
                self.values
                    .get(&(t.clone(), col.clone(), l.clone()))
                    .map(|h| (l.clone(), h.clone()))
            })
            .collect();
        if !hist.is_empty() {
            v["code_history"] = Value::Object(hist);
        }
        if let Some(n) = self.columns.get(&(t, col, c.database.clone())) {
            v["values_no_code_names"] = n.clone();
        }
        v
    }
}

/// The last `n` months of a series as a bar of block characters: `·` for a month whose count is
/// withheld (fewer than `min_cell` rows), a space for a month without rows.
pub fn sparkline(series: &[signals::MonthCount], n: usize) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let Some(last) = series.last() else {
        return String::new();
    };
    let months: Vec<String> = (0..n as i64)
        .rev()
        .filter_map(|back| shift_month(&last.month, -back))
        .collect();
    let by: BTreeMap<&str, Option<i64>> =
        series.iter().map(|m| (m.month.as_str(), m.rows)).collect();
    let max = series
        .iter()
        .filter_map(|m| m.rows)
        .max()
        .unwrap_or(1)
        .max(1);
    months
        .iter()
        .map(|m| match by.get(m.as_str()) {
            None => ' ',
            Some(None) => '·',
            Some(Some(r)) => BARS[((*r as f64 / max as f64) * 7.0).round() as usize],
        })
        .collect()
}

/// `YYYY-MM` moved by `by` months.
fn shift_month(month: &str, by: i64) -> Option<String> {
    let (y, m) = month.get(..7)?.split_once('-')?;
    let total = y.parse::<i64>().ok()? * 12 + m.parse::<i64>().ok()? - 1 + by;
    Some(format!(
        "{:04}-{:02}",
        total.div_euclid(12),
        total.rem_euclid(12) + 1
    ))
}

/// One line per source of a table's usage evidence.
fn usage_lines(u: &UsageSignal) -> String {
    let counts: Vec<String> = u
        .table
        .counts
        .iter()
        .map(|c| match c.statements {
            Some(st) => format!("{} {st} statement(s) / {} {}", c.kind, c.count, c.unit),
            None => format!("{} {} {}", c.kind, c.count, c.unit),
        })
        .collect();
    format!(
        "    usage ({}): {}{}{}{}",
        u.table.source,
        counts.join(", "),
        u.table
            .last_used
            .as_ref()
            .map(|m| format!("; last {m}"))
            .unwrap_or_default(),
        if u.includes_own_reads {
            "; reads include EKOS's own"
        } else {
            ""
        },
        if u.table.ambiguous {
            "; another owner has a table of this name"
        } else {
            ""
        }
    )
}

/// `ekos profile show [TABLE]`: what the latest run measured, as text or JSON.
pub fn show(config: &EkosConfig, cwd: &Path, table: Option<&str>, json_out: bool) -> Result<()> {
    let Some(sig) = load(config, cwd) else {
        bail!("no profile run yet (ekos profile run)");
    };
    let want =
        |t: &str| table.is_none_or(|w| t.eq_ignore_ascii_case(w) || tail(w) == t.to_lowercase());
    let cols: Vec<&ColumnSignal> = sig.columns.iter().filter(|c| want(&c.table)).collect();
    let grain: Vec<&GrainSignal> = sig.grain.iter().filter(|g| want(&g.table)).collect();
    let used: Vec<&UsageSignal> = sig.usage.iter().filter(|u| want(&u.table.table)).collect();
    if let (Some(t), true, true, true) = (table, cols.is_empty(), grain.is_empty(), used.is_empty())
    {
        bail!("nothing measured for {t} (ekos profile show lists every table)");
    }
    let dates = super::store::open_store_read_only(config, cwd)
        .map(|l| CodeDates::load(config, cwd, &*l))
        .unwrap_or_default();
    if json_out {
        let columns: Vec<Value> = cols.iter().map(|c| dates.column_json(c)).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "measured_at": sig.measured_at, "dead_after_months": sig.dead_after_months,
                "columns": columns, "grain": grain, "usage": used,
            }))?
        );
        return Ok(());
    }
    println!(
        "Measured {} (dead after {} months).",
        sig.measured_at, sig.dead_after_months
    );
    for g in grain {
        let key = match (&g.declared, &g.search) {
            (Some(k), _) => format!("declared key ({})", k.join(", ")),
            (None, Some(r)) if !r.keys.is_empty() => format!(
                "key found: ({}) after {} test(s)",
                r.keys[0].join(", "),
                r.tested
            ),
            (None, Some(r)) => format!("no key among {} tested column set(s)", r.tested),
            _ => "not searched".into(),
        };
        println!(
            "{}.{}.{} — {} rows, {key}",
            g.database, g.owner, g.table, g.rows
        );
        for u in used.iter().filter(|u| {
            u.database == g.database && u.table.owner == g.owner && u.table.table == g.table
        }) {
            println!("{}", usage_lines(u));
        }
    }
    for c in cols {
        println!(
            "{}.{}.{}.{} — {} non-null row(s){}",
            c.database,
            c.owner,
            c.table,
            c.column,
            c.coverage.non_null,
            c.time_column
                .as_ref()
                .map(|t| format!(", dated by {t}"))
                .unwrap_or_default()
        );
        let (t, col) = (tail(&c.table), c.column.to_lowercase());
        let monthly = c.coverage.monthly.as_ref();
        let spark = |series: Option<&Vec<signals::MonthCount>>| {
            series
                .filter(|v| !v.is_empty())
                .map(|v| format!("  {}", sparkline(v, 24)))
                .unwrap_or_default()
        };
        for (lit, u) in &c.coverage.literals {
            let code = dates
                .values
                .get(&(t.clone(), col.clone(), lit.clone()))
                .map(|h| {
                    let since = h["introduced"]
                        .as_str()
                        .unwrap_or("")
                        .get(..7)
                        .unwrap_or("");
                    match h["order"].as_str() {
                        Some("data_before_code") => {
                            format!("  code since {since} — the data held it first")
                        }
                        _ => format!("  code since {since}"),
                    }
                })
                .unwrap_or_default();
            println!(
                "    {lit:>12}  {:>10} row(s)  {} → {}{code}{}",
                u.rows,
                u.first_seen.as_deref().unwrap_or("-"),
                u.last_seen.as_deref().unwrap_or("-"),
                spark(monthly.and_then(|m| m.literals.get(lit)))
            );
        }
        if c.coverage.unexplained.rows > 0 {
            let new = dates
                .columns
                .get(&(t.clone(), col.clone(), c.database.clone()))
                .filter(|n| n["new"] == true)
                .map(|n| {
                    format!(
                        " — all first seen after the code last changed ({})",
                        n["code_last_changed"]["date"]
                            .as_str()
                            .unwrap_or("")
                            .get(..7)
                            .unwrap_or("")
                    )
                })
                .unwrap_or_default();
            println!(
                "    {:>12}  {:>10} row(s) in {} value(s) no code names{new}{}",
                "(other)",
                c.coverage.unexplained.rows,
                c.coverage
                    .unexplained_distinct
                    .as_ref()
                    .map_or("?".into(), ToString::to_string),
                spark(monthly.map(|m| &m.other))
            );
        }
        if let Some(m) = monthly {
            println!(
                "    {:>12}  last 24 months per value; · = fewer than {} rows that month",
                "", m.min_cell
            );
        }
    }
    Ok(())
}

/// MCP `ekos_profile` (read-only): one table's measured profile — what the catalog and the build
/// measured (counts and non-personal bounds), its grain, how often each value code names occurs
/// and what else the column holds (counts), and the inferred references touching it.
///
/// Scope: the table is looked up through `ledger`, which is the caller's scoped store; the
/// latest run's file entries are returned only for tables that store returned.
pub fn agent_profile(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn ekos_ledger::KnowledgeReader,
    args: &Value,
) -> Result<Value> {
    let table = args
        .get("table")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("`table` is required"))?;
    let column = args
        .get("column")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    let database = args.get("database").and_then(Value::as_str);
    let want = tail(table);
    let objects = ledger.all_objects()?;
    let tables: Vec<&KirObject> = objects
        .iter()
        .filter(|o| o.kind == ObjectKind::Table && s(o, "origin") == "live")
        .filter(|o| o.name.to_lowercase() == want)
        .filter(|o| database.is_none_or(|d| s(o, "database") == d))
        .collect();
    let signals = load(config, cwd);
    let dates = CodeDates::load(config, cwd, ledger);
    let rel_current = super::relationships::current_ids(config, cwd);
    let mut out = Vec::new();
    for t in tables {
        let (db, owner) = (s(t, "database"), s(t, "owner"));
        let cols: Vec<Value> = columns(t)
            .iter()
            .filter(|c| {
                column
                    .as_deref()
                    .is_none_or(|w| c["name"].as_str().is_some_and(|n| n.to_lowercase() == w))
            })
            .map(|c| json!({"name": c["name"], "data_type": c["data_type"], "profile": c["profile"]}))
            .collect();
        let on_table = |d: &str, o: &str, n: &str| d == db && o == owner && n == t.name;
        let coverage: Vec<Value> = signals
            .iter()
            .flat_map(|sg| sg.columns.iter())
            .filter(|c| on_table(&c.database, &c.owner, &c.table))
            .filter(|c| {
                column
                    .as_deref()
                    .is_none_or(|w| c.column.to_lowercase() == w)
            })
            .map(|c| dates.column_json(c))
            .collect();
        let usage: Vec<&UsageSignal> = signals
            .iter()
            .flat_map(|sg| sg.usage.iter())
            .filter(|u| on_table(&u.database, &u.table.owner, &u.table.table))
            .collect();
        let grain: Option<&GrainSignal> = signals
            .iter()
            .flat_map(|sg| sg.grain.iter())
            .find(|g| on_table(&g.database, &g.owner, &g.table));
        let references: Vec<Value> = objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == super::relationships::KIND))
            .filter(|o| rel_current.as_ref().is_none_or(|c| c.contains(&o.id.to_string())))
            .filter(|o| s(o, "database") == db)
            .filter(|o| {
                (s(o, "child_owner") == owner && s(o, "child_table") == t.name)
                    || (s(o, "parent_owner") == owner && s(o, "parent_table") == t.name)
            })
            .map(|o| json!({
                "reference": o.name, "seed": o.properties.get("seed"), "verdict": o.properties.get("verdict"),
                "orphans": o.properties.get("orphans"), "population": o.properties.get("population"),
                "status": "hypothesis — a person decides it with `ekos review relationships`",
            }))
            .collect();
        out.push(json!({
            "database": db, "owner": owner, "table": t.name,
            "rows": known_rows(t),
            "table_profile": t.properties.get("profile"),
            "columns": cols,
            "grain": grain,
            "code_values": coverage,
            "usage": usage,
            "references": references,
        }));
    }
    Ok(json!({
        "measured_at": signals.as_ref().map(|s| s.measured_at.clone()),
        "dead_after_months": signals.as_ref().map(|s| s.dead_after_months),
        "tables": out,
        "note": if out.is_empty() { "no live table by that name (only tables read from [[databases]] have profiles)" } else { "counts only: no data value is ever stored; the only values shown are ones code names" },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_come_from_enum_meanings_and_value_gaps_only() {
        let mut items = Vec::new();
        for (kind, gap, value) in [
            (ENUM_MEANING, "", "1"),
            (ENUM_MEANING, "", "'A'"),
            (GAP, "unexplained_value", "9"),
            (GAP, "undocumented_concept", ""),
        ] {
            let mut o = KirObject::new("x", business_semantics::object_kind(kind));
            o.properties.insert("table".into(), json!("public.Orders"));
            o.properties.insert("column".into(), json!("Status"));
            o.properties.insert("value".into(), json!(value));
            o.properties.insert("gap_type".into(), json!(gap));
            items.push(o);
        }
        let l = code_literals(&items);
        assert_eq!(
            l[&("orders".to_string(), "status".to_string())],
            ["'A'", "1", "9"].iter().map(|s| s.to_string()).collect()
        );
    }

    #[test]
    fn a_sparkline_shows_counted_withheld_and_empty_months() {
        let m = |month: &str, rows: Option<i64>| signals::MonthCount {
            month: month.into(),
            rows,
        };
        // Dec 2025 counted (the peak), Jan 2026 empty, Feb withheld, Mar a small count.
        let s = sparkline(
            &[
                m("2025-12", Some(70)),
                m("2026-02", None),
                m("2026-03", Some(10)),
            ],
            5,
        );
        assert_eq!(s, " █ ·▂");
        assert_eq!(shift_month("2026-01", -1).as_deref(), Some("2025-12"));
        assert_eq!(sparkline(&[], 3), "");
    }

    #[test]
    fn the_grain_evidence_carries_no_count() {
        let g = GrainSignal {
            database: "erp".into(),
            owner: "public".into(),
            table: "orderline".into(),
            rows: 1234,
            declared: None,
            search: Some(signals::KeySearch {
                keys: vec![vec!["order_id".into(), "line_no".into()]],
                tested: 5,
                ..Default::default()
            }),
        };
        let (o, ev) = grain_object(&g, kid("t"), "2026-11-10T00:00:00Z");
        assert_eq!(o.properties["source"], "measured");
        assert_eq!(o.properties["key"], json!(["order_id", "line_no"]));
        assert!(!ev.fragment.contains("1234"));
        assert_eq!(
            o.id,
            grain_object(&g, kid("t"), "later").0.id,
            "keyed by table"
        );
    }

    /// Answers each conventions query by its shape, as a PostgreSQL table `satscores` would:
    /// `rtype` 'D' / 'S' (district rows never fill `sname`), `q1` lap times as text, `note` with
    /// many values and a frequent '-'.
    struct Canned;

    impl Probe for Canned {
        fn preview(&self, sql: &str, _: usize) -> Result<ekos_sqlgen::probe::Preview, String> {
            let row = |cells: &[&str]| -> Vec<Option<String>> {
                cells.iter().map(|c| Some(c.to_string())).collect()
            };
            let rows = if sql.contains("GROUP BY \"rtype\"::text") {
                vec![
                    // value, rows, then sname, q1, note, enroll filled.
                    row(&["D", "520", "0", "500", "520", "520"]),
                    row(&["S", "1700", "1690", "1700", "1650", "1700"]),
                ]
            } else if sql.contains("SELECT v, COUNT(*)") {
                assert!(
                    !sql.contains("\"q1\"") && !sql.contains("\"rtype\""),
                    "no placeholders in a formatted or a code column: {sql}"
                );
                if sql.contains("\"note\"") {
                    vec![row(&["-", "125"]), row(&["?", "1"])]
                } else {
                    Vec::new()
                }
            } else if sql.contains("SELECT DISTINCT TRIM(\"q1\"::text)") {
                vec![row(&["40", "0", "0", "0", "0", "38", "0", "0"])]
            } else if sql.contains("SELECT DISTINCT") {
                vec![row(&["300", "2", "3", "0", "0", "0", "0", "0"])]
            } else if sql.starts_with("SELECT COUNT(*), COUNT(\"rtype\")") {
                // rows; per column: non-null, distinct, empty, spaces, longest.
                vec![row(&[
                    "2220", "2220", "2", "0", "0", "1", "2190", "1500", "0", "0", "40", "2220",
                    "40", "0", "0", "8", "2220", "300", "0", "3", "20",
                ])]
            } else {
                return Err(format!("unexpected query: {sql}"));
            };
            Ok(ekos_sqlgen::probe::Preview {
                columns: Vec::new(),
                rows,
                truncated: false,
            })
        }
    }

    #[test]
    fn conventions_are_read_from_counts_and_short_codes() {
        let db = DatabaseConfig {
            name: "bird".into(),
            kind: DatabaseKind::Postgres,
            connect: String::new(),
            user: String::new(),
            password_env: String::new(),
            path: None,
            owners: vec!["public".into()],
            profile: DatabaseProfile::P2,
            dictionary: None,
        };
        let mut t = KirObject::new("satscores", ObjectKind::Table);
        t.properties.insert("owner".into(), json!("public"));
        t.properties.insert(
            "columns".into(),
            json!([
                {"name": "rtype", "data_type": "text"},
                {"name": "sname", "data_type": "text"},
                {"name": "q1", "data_type": "text"},
                {"name": "note", "data_type": "character varying"},
                {"name": "enroll", "data_type": "integer"},
            ]),
        );
        let redaction = RedactionConfig::default();
        let mut m = Measure {
            db: &db,
            flavor: Flavor::Postgres,
            probe: &Canned,
            redaction: &redaction,
            tier: "p2",
            min_cell: 5,
            salt: None,
            twin_candidates: Vec::new(),
            errors: Vec::new(),
        };
        let measured = m.conventions(&t).expect("a measured table");
        assert!(m.errors.is_empty(), "{:?}", m.errors);
        assert_eq!(measured.rows, 2220);
        let col = |n: &str| &measured.columns.iter().find(|(c, _)| c == n).unwrap().1;
        let rtype = &col("rtype").conventions;
        assert_eq!(rtype.grain.len(), 2);
        assert_eq!(rtype.grain[0].never_filled, vec!["sname".to_string()]);
        assert_eq!(
            col("q1").conventions.format.as_ref().map(|f| f.kind),
            Some(conv::FormatKind::Time)
        );
        let note = col("note");
        assert_eq!(note.conventions.placeholders, vec![("-".to_string(), 125)]);
        assert_eq!(note.conventions.blank_spaces, 3);
        assert_eq!(note.conventions.rows_per_value_tenths, Some(74));
        assert_eq!(col("sname").nulls, 30);
        assert!(
            measured.columns.iter().all(|(c, _)| c != "enroll"),
            "text columns only"
        );
        // What `ekos sql generate` then shows.
        let mut schema = ekos_sqlgen::Schema::from_ledger(&[t.clone()], &[]);
        schema.tables[0].database = Some("bird".into());
        schema.add_measured(&[measured]);
        let text = schema.describe("satscores").unwrap();
        assert!(text.contains("'D' (520 rows) never fill sname"), "{text}");
        assert!(text.contains("'-' on 125 rows mean missing"), "{text}");
    }

    /// Two tables whose label columns hold the same values: equal signatures, then an exact check
    /// finding 9 of 10 values shared.
    struct Twins;

    impl Probe for Twins {
        fn preview(&self, sql: &str, _: usize) -> Result<ekos_sqlgen::probe::Preview, String> {
            let row = |cells: &[&str]| -> Vec<Option<String>> {
                cells.iter().map(|c| Some(c.to_string())).collect()
            };
            let rows = if sql.contains("md5(") {
                let mut r = vec![Some("10".to_string()), None];
                r.extend((0..overlap::K).map(|i| Some(format!("{i:08x}"))));
                vec![r]
            } else if sql.contains("LEFT JOIN") {
                vec![row(&["10", "9"])]
            } else if sql.contains("SELECT DISTINCT") {
                // Formats: ten labels, none a number or a date.
                vec![row(&["10", "0", "0", "0", "0", "0", "0", "0"])]
            } else if sql.starts_with("SELECT COUNT(*), COUNT(") {
                vec![row(&["100", "100", "10", "0", "0", "12"])]
            } else {
                Vec::new()
            };
            Ok(ekos_sqlgen::probe::Preview {
                columns: Vec::new(),
                rows,
                truncated: false,
            })
        }
    }

    #[test]
    fn twins_are_proposed_by_signature_and_checked_exactly() {
        let db = DatabaseConfig {
            name: "bird".into(),
            kind: DatabaseKind::Postgres,
            connect: String::new(),
            user: String::new(),
            password_env: String::new(),
            path: None,
            owners: vec!["public".into()],
            profile: DatabaseProfile::P2,
            dictionary: None,
        };
        let table = |name: &str, column: &str| {
            let mut t = KirObject::new(name, ObjectKind::Table);
            t.properties.insert("owner".into(), json!("public"));
            t.properties.insert(
                "columns".into(),
                json!([{"name": column, "data_type": "text"}]),
            );
            t
        };
        let redaction = RedactionConfig::default();
        let mut m = Measure {
            db: &db,
            flavor: Flavor::Postgres,
            probe: &Twins,
            redaction: &redaction,
            tier: "p2",
            min_cell: 5,
            salt: Some("abc123"),
            twin_candidates: Vec::new(),
            errors: Vec::new(),
        };
        let mut measured: Vec<MeasuredTable> = [
            table("frpm", "School Type"),
            table("schools", "SOCType"),
            table("other", "sname_code"),
        ]
        .iter()
        .filter_map(|t| m.conventions(t))
        .collect();
        assert_eq!(m.twin_candidates.len(), 2, "a code column is no candidate");
        m.twins(&mut measured);
        assert!(m.errors.is_empty(), "{:?}", m.errors);
        assert_eq!(
            measured[0].columns[0].1.conventions.twins,
            vec![("schools".to_string(), "SOCType".to_string())]
        );
        assert_eq!(
            measured[1].columns[0].1.conventions.twins,
            vec![("frpm".to_string(), "School Type".to_string())]
        );
        assert!(measured[2].columns[0].1.conventions.twins.is_empty());
    }
}
