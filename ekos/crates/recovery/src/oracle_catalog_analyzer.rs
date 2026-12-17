//! RFC 0211 §3.5 — `OracleCatalogPass`: the live Oracle catalog (`ekos-plugin-oracle`'s
//! artifacts) into KIR. RFC 0235: the same pass, parameterised by [`CatalogDialect`], reads the
//! PostgreSQL (`ekos-plugin-postgres`) and ClickHouse (`ekos-plugin-clickhouse::catalog`) catalogs,
//! which emit the same artifact shape; Oracle's output, ids and pass name are unchanged.
//!
//! - `Table` per table, in `SqlAnalyzerPass`'s property shape (`columns` with `not_null` /
//!   `primary_key` / `unique`, `check_constraints` with predicates), plus `dialect: oracle`,
//!   `origin: live`, `database`, `owner`, `status`, statistics and the dictionary comment;
//! - `ForeignKey` relationships between them;
//! - `View` per view, read by RFC 0169's view reader from the dictionary text;
//! - `Procedure` / `ProcedureStatement` / `Trigger` per routine, read by RFC 0210's PL/SQL reader
//!   — the same objects a `db/oracle/*.sql` file yields, keyed by the catalog location instead;
//! - one `OracleCatalog` per (database, owner): census, view family, write probe, privileges.
//!
//! Every object carries `origin: live`. Identity never merges such an object, and name linking
//! uses it only for names no file-derived object has (`semantic::procedure_lineage::NameIndex`).
//! Pure structural mapping; no LLM, no connection (the observer already read everything).

use crate::plsql_analyzer::{PlSqlStats, recover_plsql};
use crate::view_analyzer::recover_views;
use async_trait::async_trait;
use ekos_artifact::ArtifactId;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{
    KirEvidence, KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind,
    SourceLocation,
};
use ekos_sql_dialect_sdk::SqlDialectParser;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Bump when the mapping's output changes.
/// `/6`: RFC 0256 — the dictionary's processes become `AppProcess` objects.
pub const LOGIC_VERSION: &str = "oracle-catalog/7";

/// The custom kind of the per-owner summary object.
pub const CATALOG_KIND: &str = "OracleCatalog";

/// RFC 0235: which engine's catalog the artifacts describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogDialect {
    Oracle,
    Postgres,
    ClickHouse,
    /// RFC 0252 §3.5.
    SqlServer,
    /// RFC 0252 §3.5.
    Informix,
    /// RFC 0259 D5: a DuckDB file.
    DuckDb,
    /// RFC 0323: MySQL and MariaDB.
    MySql,
}

impl CatalogDialect {
    /// The `dialect` stamped on every object, and the pass's name prefix.
    pub fn name(self) -> &'static str {
        match self {
            Self::Oracle => "oracle",
            Self::Postgres => "postgres",
            Self::ClickHouse => "clickhouse",
            Self::SqlServer => "sqlserver",
            Self::Informix => "informix",
            Self::DuckDb => "duckdb",
            Self::MySql => "mysql",
        }
    }

    /// The `source_kind` of the observer's artifacts.
    pub fn observer(self) -> &'static str {
        match self {
            Self::Oracle => "oracle",
            Self::Postgres => "postgres",
            Self::ClickHouse => "clickhouse-live",
            Self::SqlServer => "sqlserver",
            Self::Informix => "informix",
            Self::DuckDb => "duckdb",
            Self::MySql => "mysql",
        }
    }

    /// The scheme of the artifacts' targets.
    fn scheme(self) -> &'static str {
        match self {
            Self::Oracle => "oracle",
            Self::Postgres => "postgres",
            Self::ClickHouse => "clickhouse",
            Self::SqlServer => "sqlserver",
            Self::Informix => "informix",
            Self::DuckDb => "duckdb",
            Self::MySql => "mysql",
        }
    }

    /// The custom kind of the per-owner summary object.
    pub fn catalog_kind(self) -> &'static str {
        match self {
            Self::Oracle => CATALOG_KIND,
            Self::Postgres => "PostgresCatalog",
            Self::ClickHouse => "ClickHouseCatalog",
            Self::SqlServer => "SqlServerCatalog",
            Self::Informix => "InformixCatalog",
            Self::DuckDb => "DuckDbCatalog",
            Self::MySql => "MySqlCatalog",
        }
    }

    fn diagnostic(self, n: u8) -> String {
        let prefix = match self {
            Self::Oracle => "ORACLE",
            Self::Postgres => "PGLIVE",
            Self::ClickHouse => "CHLIVE",
            Self::SqlServer => "MSLIVE",
            Self::Informix => "IFXLIVE",
            Self::DuckDb => "DUCKLIVE",
            Self::MySql => "MYLIVE",
        };
        format!("{prefix}{n:03}")
    }

    /// What a person calls the engine, in messages.
    fn display(self) -> &'static str {
        match self {
            Self::Oracle => "Oracle",
            Self::Postgres => "PostgreSQL",
            Self::ClickHouse => "ClickHouse",
            Self::SqlServer => "SQL Server",
            Self::Informix => "Informix",
            Self::DuckDb => "DuckDB",
            Self::MySql => "MySQL",
        }
    }
}

/// What one run recovered, for `ekos recover`'s summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OracleCatalogStats {
    pub catalogs: usize,
    pub tables: usize,
    pub foreign_keys: usize,
    pub foreign_keys_unresolved: usize,
    pub views: usize,
    pub views_unparsed: usize,
    pub routines: PlSqlStats,
    pub invalid_objects: usize,
    /// RFC 0211 §3.4: the profile tier each catalog was read at, tables a scan profiled or
    /// failed on, and the archive-log mode (`NOARCHIVELOG`, …, or `unknown`).
    pub profile_tiers: Vec<String>,
    pub tables_profiled: usize,
    pub tables_profile_failed: usize,
    pub log_modes: Vec<String>,
    /// Object artifacts left from an earlier read that the newest catalog no longer lists: an
    /// object dropped from the database. Not recovered.
    pub stale_objects: usize,
    /// RFC 0212: tables the application dictionary listed (0 when it was not read).
    pub dictionary_tables: usize,
    /// RFC 0256: processes the application dictionary listed (a procedure or a class each).
    pub dictionary_processes: usize,
}

fn live_id(d: CatalogDialect, prefix: &str, key: &str) -> KirId {
    KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("{}-live-{prefix}:{key}", d.name()).as_bytes(),
    ))
}

/// One catalog object artifact, as the observer wrote it.
struct Item {
    target: String,
    database: String,
    kind: String,
    owner: String,
    name: String,
    status: Option<String>,
    detail: Value,
}

fn item(target: &str, data: &Value) -> Option<Item> {
    let o = data.get("object")?;
    Some(Item {
        target: target.to_string(),
        database: data.get("database")?.as_str()?.to_string(),
        kind: o.get("kind")?.as_str()?.to_string(),
        owner: o.get("owner")?.as_str()?.to_string(),
        name: o.get("name")?.as_str()?.to_string(),
        status: o.get("status").and_then(Value::as_str).map(str::to_string),
        detail: o.get("detail").cloned().unwrap_or(Value::Null),
    })
}

/// Stamp the properties every live object carries.
fn stamp(o: &mut KirObject, d: CatalogDialect, database: &str, owner: &str) {
    for (k, v) in [
        ("origin", json!("live")),
        ("dialect", json!(d.name())),
        ("database", json!(database)),
        ("owner", json!(owner)),
    ] {
        o.properties.insert(k.into(), v);
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Constraints of one table, collected before the table object is built.
#[derive(Default)]
struct TableConstraints {
    primary_key: Vec<String>,
    unique: Vec<Vec<String>>,
    checks: Vec<Value>,
}

/// The pure mapping: every Oracle artifact `(target, data)` of one recover run → KIR.
pub fn recover_catalog(artifacts: &[(String, Value)]) -> (KirGraph, OracleCatalogStats) {
    recover_catalog_as(CatalogDialect::Oracle, artifacts)
}

/// [`recover_catalog`] for any dialect's artifacts.
pub fn recover_catalog_as(
    d: CatalogDialect,
    artifacts: &[(String, Value)],
) -> (KirGraph, OracleCatalogStats) {
    let mut graph = KirGraph::new();
    let mut stats = OracleCatalogStats::default();
    let mut items: Vec<Item> = Vec::new();
    // The objects each newest catalog read lists, by its target. The artifact store keeps every
    // version of every object, so an object dropped from the database would otherwise live on.
    let mut listed: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    // RFC 0212: (database, owner, TABLE) → the application dictionary's flags.
    let mut dictionary: Dictionary = BTreeMap::new();
    // RFC 0256: (database, owner, VALUE) → (the dictionary artifact, the process).
    let mut processes: BTreeMap<(String, String, String), (String, Value)> = BTreeMap::new();
    for (target, data) in artifacts {
        match data.get("kind").and_then(Value::as_str) {
            Some("catalog") => {
                add_catalog(&mut graph, d, target, data);
                if let Some(objects) = data.get("objects").and_then(Value::as_array) {
                    listed.insert(
                        target.as_str(),
                        objects.iter().filter_map(Value::as_str).collect(),
                    );
                }
                count_catalog(&mut stats, data);
            }
            Some("object") => items.extend(item(target, data)),
            Some("dictionary") => {
                read_dictionary(&mut dictionary, &mut stats, data);
                read_processes(&mut processes, target, data);
            }
            _ => {}
        }
    }
    stats.stale_objects = drop_stale(d, &mut items, &listed);
    items.sort_by(|a, b| a.target.cmp(&b.target));
    stats.invalid_objects = items
        .iter()
        .filter(|i| {
            i.status
                .as_deref()
                .is_some_and(|s| s != "VALID" && s != "ENABLED")
        })
        .count();

    let mut constraints: BTreeMap<(String, String, String), TableConstraints> = BTreeMap::new();
    for i in &items {
        let table = i.detail["table"].as_str().unwrap_or_default().to_string();
        let key = (i.database.clone(), i.owner.clone(), table.clone());
        let columns = strings(&i.detail["columns"]);
        match i.kind.as_str() {
            "primary_key" => constraints.entry(key).or_default().primary_key = columns,
            "unique_constraint" => constraints.entry(key).or_default().unique.push(columns),
            "check_constraint" => {
                let expression = i.detail["condition"].as_str().unwrap_or_default();
                let mut c = json!({ "name": i.name, "path": i.target, "expression": expression });
                if let Some(sites) = check_sites(&table, expression) {
                    c["predicates"] = crate::sql_predicates::predicates_json(&sites, 1);
                }
                constraints.entry(key).or_default().checks.push(c);
            }
            _ => {}
        }
    }

    let mut tables: BTreeMap<(String, String, String), KirId> = BTreeMap::new();
    for i in items.iter().filter(|i| i.kind == "table") {
        let key = (i.database.clone(), i.owner.clone(), i.name.clone());
        let id = add_table(&mut graph, d, i, constraints.get(&key));
        tables.insert(key, id);
        stats.tables += 1;
    }
    for i in items.iter().filter(|i| i.kind == "foreign_key") {
        if add_foreign_key(&mut graph, d, i, &tables) {
            stats.foreign_keys += 1;
        } else {
            stats.foreign_keys_unresolved += 1;
        }
    }
    for i in items.iter().filter(|i| i.kind == "view") {
        if add_view(&mut graph, d, i) {
            stats.views += 1;
        } else {
            stats.views_unparsed += 1;
        }
    }
    for i in &items {
        if let Some(s) = add_routine(&mut graph, d, i) {
            let (t, r) = (&mut stats.routines, &s.routines);
            t.routines.routines += r.routines;
            t.routines.complete += r.complete;
            t.routines.partial += r.partial;
            t.routines.statements += r.statements;
            t.routines.unrecovered += r.unrecovered;
            t.triggers += s.triggers;
            t.skipped += s.skipped;
            t.unterminated += s.unterminated;
        }
    }
    apply_dictionary(&mut graph, &dictionary);
    stats.dictionary_processes = processes.len();
    add_processes(&mut graph, d, &processes);
    (graph, stats)
}

/// RFC 0256 open question 4: one dictionary artifact's processes, the newest read of each winning.
fn read_processes(
    out: &mut BTreeMap<(String, String, String), (String, Value)>,
    target: &str,
    data: &Value,
) {
    let database = data["database"].as_str().unwrap_or_default();
    let owner = data["owner"].as_str().unwrap_or_default();
    for p in data["processes"].as_array().into_iter().flatten() {
        if let Some(value) = p["value"].as_str() {
            out.insert(
                (database.to_string(), owner.to_string(), value.to_string()),
                (target.to_string(), p.clone()),
            );
        }
    }
}

/// One `AppProcess` per dictionary process, keyed by (database, owner, value): what it runs (a
/// procedure or a Java class) and how many active schedules run it. The interaction map makes
/// each an actor whose access is that of what it runs.
fn add_processes(
    graph: &mut KirGraph,
    d: CatalogDialect,
    processes: &BTreeMap<(String, String, String), (String, Value)>,
) {
    for ((database, owner, value), (target, p)) in processes {
        let ev = graph.add_evidence(KirEvidence::new(
            SourceLocation::file(target),
            format!("AD_Process {value} in the application dictionary of {owner} in {database}"),
        ));
        let mut o =
            KirObject::new(value, ObjectKind::Custom("AppProcess".into())).with_evidence(ev);
        o.id = live_id(d, "process", &format!("{database}:{owner}:{value}"));
        for (k, v) in [
            ("database", json!(database)),
            ("owner", json!(owner)),
            ("origin", json!("live")),
            ("title", p["name"].clone()),
            ("procedure_name", p["procedure_name"].clone()),
            ("classname", p["classname"].clone()),
            ("active", p["active"].clone()),
            ("schedules", p["schedules"].clone()),
        ] {
            if !v.is_null() {
                o.properties.insert(k.into(), v);
            }
        }
        graph.objects.push(o);
    }
}

/// (database, owner, TABLE) → the application dictionary's flags (RFC 0212).
type Dictionary = BTreeMap<(String, String, String), Value>;

/// One catalog artifact's counts: the profile tier and scans, and the log mode.
fn count_catalog(stats: &mut OracleCatalogStats, data: &Value) {
    stats.catalogs += 1;
    let p = &data["profile"];
    let n = |k: &str| p[k].as_u64().unwrap_or(0) as usize;
    stats
        .profile_tiers
        .push(p["tier"].as_str().unwrap_or("p0").to_string());
    stats.tables_profiled += n("tables_profiled");
    stats.tables_profile_failed += n("tables_failed") + n("tables_skipped");
    stats.log_modes.push(
        data["log_state"]["log_mode"]
            .as_str()
            .unwrap_or("unknown")
            .to_string(),
    );
}

/// RFC 0212: one dictionary artifact's table flags.
fn read_dictionary(dictionary: &mut Dictionary, stats: &mut OracleCatalogStats, data: &Value) {
    let database = data["database"].as_str().unwrap_or_default();
    let owner = data["owner"].as_str().unwrap_or_default();
    let tables = data["tables"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    stats.dictionary_tables += tables.len();
    for f in tables {
        if let Some(name) = f["table_name"].as_str() {
            dictionary.insert(
                (database.to_string(), owner.to_string(), name.to_uppercase()),
                json!({ "deleteable": f["deleteable"], "change_log": f["change_log"],
                        "table_name": name }),
            );
        }
    }
}

/// Drop objects an earlier read left behind that the newest catalog no longer lists; how many.
fn drop_stale(
    d: CatalogDialect,
    items: &mut Vec<Item>,
    listed: &BTreeMap<&str, BTreeSet<&str>>,
) -> usize {
    let before = items.len();
    items.retain(|i| {
        let catalog = format!("{}://{}/{}", d.scheme(), i.database, i.owner);
        match listed.get(catalog.as_str()) {
            Some(objects) => i
                .target
                .strip_prefix(&format!("{catalog}/"))
                .is_some_and(|entry| objects.contains(entry)),
            // A catalog written before the list existed: keep everything, as before.
            None => true,
        }
    });
    before - items.len()
}

/// RFC 0212: put each live table's dictionary flags on it, by name.
fn apply_dictionary(graph: &mut KirGraph, dictionary: &Dictionary) {
    if dictionary.is_empty() {
        return;
    }
    for o in graph
        .objects
        .iter_mut()
        .filter(|o| o.kind == ObjectKind::Table)
    {
        let key = |k: &str| {
            o.properties
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let k = (key("database"), key("owner"), o.name.to_uppercase());
        if let Some(flags) = dictionary.get(&k) {
            o.properties.insert("dictionary".into(), flags.clone());
        }
    }
}

fn check_sites(table: &str, expression: &str) -> Option<Vec<ekos_kir::predicates::PredicateSite>> {
    let dialect = sqlparser::dialect::GenericDialect {};
    let expr = sqlparser::parser::Parser::new(&dialect)
        .try_with_sql(expression)
        .ok()?
        .parse_expr()
        .ok()?;
    Some(crate::sql_predicates::check_predicates(
        &table.to_lowercase(),
        &expr,
    ))
}

fn add_catalog(graph: &mut KirGraph, d: CatalogDialect, target: &str, data: &Value) {
    let database = data["database"].as_str().unwrap_or_default();
    let owner = data["owner"].as_str().unwrap_or_default();
    let ev = graph.add_evidence(KirEvidence::new(
        SourceLocation::file(target),
        format!("catalog of {owner} in database {database}, reconciled against the dictionary"),
    ));
    let mut o = KirObject::new(
        format!("{database}/{owner}"),
        ObjectKind::Custom(d.catalog_kind().into()),
    )
    .with_evidence(ev);
    o.id = live_id(d, "catalog", &format!("{database}:{owner}"));
    for k in [
        "family",
        "census",
        "listed",
        "columns",
        "folded_not_null",
        "other_constraints",
        "write_check",
        "any_privileges",
        "profile",
        "log_state",
    ] {
        if let Some(v) = data.get(k) {
            o.properties.insert(k.into(), v.clone());
        }
    }
    stamp(&mut o, d, database, owner);
    graph.add_object(o);
}

fn add_table(
    graph: &mut KirGraph,
    d: CatalogDialect,
    i: &Item,
    c: Option<&TableConstraints>,
) -> KirId {
    let single_unique =
        |col: &str| c.is_some_and(|c| c.unique.iter().any(|u| u.len() == 1 && u[0] == col));
    let pk_single = c
        .filter(|c| c.primary_key.len() == 1)
        .map(|c| c.primary_key[0].clone());
    let columns: Vec<Value> = i.detail["columns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|col| {
            let name = col["name"].as_str().unwrap_or_default();
            let mut out = json!({ "name": name, "data_type": col["data_type"] });
            let pk = pk_single.as_deref() == Some(name);
            for (k, v) in [
                ("not_null", col["nullable"] == false || pk),
                ("primary_key", pk),
                ("unique", single_unique(name)),
            ] {
                if v {
                    out[k] = true.into();
                }
            }
            for (from, to) in [
                ("default", "default"),
                ("comment", "description"),
                ("profile", "profile"),
                // RFC 0235: PostgreSQL identity and generated columns.
                ("identity", "identity"),
                ("generated", "generated"),
                // RFC 0298 follow-up: a PostgreSQL enum column's labels, in declared order.
                ("values", "enum_values"),
                // RFC 0323: a MySQL column's character set, collation and `ON UPDATE`.
                ("charset", "charset"),
                ("collation", "collation"),
                ("on_update", "on_update"),
            ] {
                if let Some(v) = col.get(from) {
                    out[to] = v.clone();
                }
            }
            out
        })
        .collect();
    let ev = graph.add_evidence(KirEvidence::new(
        SourceLocation::file(&i.target),
        format!(
            "table {}.{} in the catalog of {}",
            i.owner, i.name, i.database
        ),
    ));
    let mut o = KirObject::new(&i.name, ObjectKind::Table).with_evidence(ev);
    o.id = live_id(
        d,
        "table",
        &format!("{}:{}.{}", i.database, i.owner, i.name),
    );
    o.properties.insert("columns".into(), Value::Array(columns));
    if let Some(c) = c.filter(|c| !c.checks.is_empty()) {
        o.properties
            .insert("check_constraints".into(), Value::Array(c.checks.clone()));
    }
    if let Some(c) = c.filter(|c| !c.primary_key.is_empty()) {
        o.properties
            .insert("primary_key".into(), json!(c.primary_key));
    }
    // RFC 0245: every unique constraint, composite ones included (Apache Ossie `unique_keys`).
    if let Some(c) = c.filter(|c| !c.unique.is_empty()) {
        o.properties.insert("unique_keys".into(), json!(c.unique));
    }
    for (from, to) in [
        ("comment", "description"),
        ("num_rows", "num_rows"),
        ("last_analyzed", "last_analyzed"),
        ("profile", "profile"),
        ("temporary", "temporary"),
        ("partitioned", "partitioned"),
        ("iot_type", "iot_type"),
        // RFC 0235: a PostgreSQL partition; a ClickHouse table's engine and keys.
        ("partition", "partition"),
        ("engine", "engine"),
        ("sorting_key", "sorting_key"),
        ("engine_primary_key", "engine_primary_key"),
        ("partition_key", "partition_key"),
    ] {
        if let Some(v) = i.detail.get(from) {
            o.properties.insert(to.into(), v.clone());
        }
    }
    if let Some(s) = &i.status {
        o.properties.insert("status".into(), json!(s));
    }
    stamp(&mut o, d, &i.database, &i.owner);
    graph.add_object(o)
}

fn add_foreign_key(
    graph: &mut KirGraph,
    d: CatalogDialect,
    i: &Item,
    tables: &BTreeMap<(String, String, String), KirId>,
) -> bool {
    let from = i.detail["table"].as_str().unwrap_or_default();
    let Some(to) = i.detail["references_table"].as_str() else {
        return false;
    };
    let owner = i.detail["references_owner"].as_str().unwrap_or(&i.owner);
    let (Some(from_id), Some(to_id)) = (
        tables.get(&(i.database.clone(), i.owner.clone(), from.to_string())),
        tables.get(&(i.database.clone(), owner.to_string(), to.to_string())),
    ) else {
        return false;
    };
    let desc = format!(
        "{from}.{} → {to}.{}",
        strings(&i.detail["columns"]).join(", "),
        strings(&i.detail["references_columns"]).join(", ")
    );
    let ev = graph.add_evidence(KirEvidence::new(
        SourceLocation::file(&i.target),
        format!("foreign key {} {desc}", i.name),
    ));
    let mut rel = KirRelationship::new(RelationshipKind::ForeignKey, *from_id, *to_id);
    rel.id = live_id(d, "fk", &format!("{}:{}.{}", i.database, i.owner, i.name));
    rel.evidence.push(ev);
    for (k, v) in [
        ("fk_desc", json!(desc)),
        ("constraint", json!(i.name)),
        ("validated", i.detail["validated"].clone()),
        ("on_delete", i.detail["on_delete"].clone()),
        ("origin", json!("live")),
    ] {
        rel.properties.insert(k.into(), v);
    }
    graph.add_relationship(rel);
    true
}

/// A view through RFC 0169's reader: the catalog holds the query only, so the `CREATE VIEW` head
/// is restored around it, and the dialect's rewrites run first.
fn add_view(graph: &mut KirGraph, d: CatalogDialect, i: &Item) -> bool {
    if i.detail.get("text_truncated").is_some() {
        return false;
    }
    let body = i.detail["text"].as_str().unwrap_or_default();
    let (view_graph, _) = match d {
        // `sys.sql_modules` holds the whole `CREATE VIEW` as written; the query is re-headed
        // with the catalog's name, as for the other engines.
        CatalogDialect::SqlServer => {
            let Some(sql) = crate::tsql_routines::view_sql(&i.name, body) else {
                return false;
            };
            read_views(
                &ekos_plugin_sql_dialect_mssql::MsSqlDialectParser::new("mssql"),
                &i.target,
                &sql,
            )
        }
        // `sysviews` holds the whole `CREATE VIEW` as Informix normalised it; re-headed with the
        // catalog's name and read in the generic dialect (there is no Informix grammar).
        CatalogDialect::Informix => {
            let Some(sql) = crate::spl_routines::view_sql(&i.name, body) else {
                return false;
            };
            read_views(
                &crate::sql_dialect_registry::GenericDialectParser,
                &i.target,
                &sql,
            )
        }
        // RFC 0323: `information_schema.VIEWS` holds the query, re-headed with the catalog's name.
        CatalogDialect::MySql => {
            let Some(sql) = crate::mysql_routines::view_sql(&i.name, body) else {
                return false;
            };
            read_views(
                &ekos_plugin_sql_dialect_mysql::MySqlDialectParser::MYSQL,
                &i.target,
                &sql,
            )
        }
        CatalogDialect::Oracle => {
            let sql = format!("CREATE OR REPLACE VIEW \"{}\" AS {body}\n;\n", i.name);
            read_views(
                &ekos_plugin_sql_dialect_oracle::OracleDialectParser,
                &i.target,
                &sql,
            )
        }
        CatalogDialect::Postgres | CatalogDialect::ClickHouse | CatalogDialect::DuckDb => {
            // `pg_get_viewdef` ends the query with `;`.
            let body = body.trim().trim_end_matches(';');
            let head = if i.detail["materialized"] == true {
                "CREATE MATERIALIZED VIEW"
            } else {
                "CREATE VIEW"
            };
            let sql = format!("{head} \"{}\" AS {body}\n;\n", i.name.replace('"', "\"\""));
            if d == CatalogDialect::Postgres {
                read_views(
                    &ekos_plugin_sql_dialect_postgres::PostgresDialectParser,
                    &i.target,
                    &sql,
                )
            } else if d == CatalogDialect::DuckDb {
                // RFC 0259: `duckdb_views().sql` is the query the view was created with.
                read_views(
                    &ekos_plugin_sql_dialect_duckdb::DuckDbDialectParser,
                    &i.target,
                    &sql,
                )
            } else {
                read_views(
                    &ekos_plugin_sql_dialect_clickhouse::ClickHouseDialectParser,
                    &i.target,
                    &sql,
                )
            }
        }
    };
    if view_graph.objects.is_empty() {
        return false;
    }
    merge_stamped(graph, d, view_graph, i);
    true
}

fn read_views(
    parser: &dyn SqlDialectParser,
    target: &str,
    sql: &str,
) -> (KirGraph, crate::view_analyzer::ViewStats) {
    let prepared = parser.preprocess(sql);
    recover_views(target, &prepared, parser.sqlparser_dialect().as_ref())
}

/// A routine: Oracle's through RFC 0210's PL/SQL reader (the dictionary text starts at
/// `FUNCTION name …`); PostgreSQL's through RFC 0163's reader (`pg_get_functiondef` is the whole
/// `CREATE OR REPLACE` statement) and its triggers through the trigger reader. ClickHouse has none.
fn add_routine(graph: &mut KirGraph, d: CatalogDialect, i: &Item) -> Option<PlSqlStats> {
    let text = i.detail["text"].as_str().unwrap_or_default();
    match (d, i.kind.as_str()) {
        (CatalogDialect::Oracle, "function" | "procedure" | "package_body" | "trigger") => {
            let sql = format!("CREATE OR REPLACE {}\n/\n", text.trim_end());
            let (routine_graph, stats) = recover_plsql(&i.target, &sql, None);
            merge_stamped(graph, d, routine_graph, i);
            Some(stats)
        }
        (CatalogDialect::Postgres, "function" | "procedure") => {
            let sql = format!("{};\n", text.trim_end().trim_end_matches(';'));
            let (routine_graph, s) = crate::plpgsql_analyzer::recover_routines(&i.target, &sql);
            merge_stamped(graph, d, routine_graph, i);
            Some(PlSqlStats {
                routines: s,
                ..Default::default()
            })
        }
        // RFC 0252 §3.5: T-SQL at signature fidelity, footprint from a real parse.
        (CatalogDialect::SqlServer, "function" | "procedure" | "trigger") => {
            let (routine_graph, stats) =
                crate::tsql_routines::recover_routine(&i.target, &i.kind, &i.name, &i.detail);
            merge_stamped(graph, d, routine_graph, i);
            Some(stats)
        }
        // RFC 0323: through the MySQL stored-program reader, as a script's routines are.
        (CatalogDialect::MySql, "function" | "procedure" | "trigger" | "event") => {
            let (routine_graph, stats) =
                crate::mysql_routines::recover_routine(&i.target, &i.kind, &i.name, &i.detail);
            merge_stamped(graph, d, routine_graph, i);
            Some(stats)
        }
        // RFC 0252 §3.5: SPL without IR (no Informix SPL reader), footprint from its statements.
        (CatalogDialect::Informix, "function" | "procedure" | "trigger") => {
            let (routine_graph, stats) =
                crate::spl_routines::recover_routine(&i.target, &i.kind, &i.name, &i.detail);
            merge_stamped(graph, d, routine_graph, i);
            Some(stats)
        }
        (CatalogDialect::Postgres, "trigger") => {
            let sql = format!("{};\n", text.trim_end().trim_end_matches(';'));
            let (trigger_graph, s) = crate::trigger_analyzer::recover_triggers_in(
                &i.target,
                &sql,
                &sqlparser::dialect::PostgreSqlDialect {},
                None,
            );
            merge_stamped(graph, d, trigger_graph, i);
            Some(PlSqlStats {
                triggers: s.triggers,
                ..Default::default()
            })
        }
        _ => None,
    }
}

fn merge_stamped(graph: &mut KirGraph, d: CatalogDialect, mut part: KirGraph, i: &Item) {
    for o in &mut part.objects {
        stamp(o, d, &i.database, &i.owner);
        if let Some(s) = &i.status {
            o.properties.insert("status".into(), json!(s));
        }
    }
    graph.objects.extend(part.objects);
    graph.relationships.extend(part.relationships);
    graph.events.extend(part.events);
    graph.evidence.extend(part.evidence);
}

/// The pass over every observation artifact of one dialect's catalog observer.
pub struct OracleCatalogPass {
    dialect: CatalogDialect,
    pass_id: String,
    artifact_ids: Vec<ArtifactId>,
    stats: Arc<Mutex<OracleCatalogStats>>,
}

impl OracleCatalogPass {
    /// The Oracle pass (RFC 0211).
    pub fn new(
        workspace_name: impl Into<String>,
        artifact_ids: Vec<ArtifactId>,
        stats: Arc<Mutex<OracleCatalogStats>>,
    ) -> Self {
        Self::for_dialect(CatalogDialect::Oracle, workspace_name, artifact_ids, stats)
    }

    /// RFC 0235: the pass for any dialect; Oracle's is named `oracle-catalog:<workspace>`.
    pub fn for_dialect(
        dialect: CatalogDialect,
        workspace_name: impl Into<String>,
        artifact_ids: Vec<ArtifactId>,
        stats: Arc<Mutex<OracleCatalogStats>>,
    ) -> Self {
        Self {
            dialect,
            pass_id: format!("{}-catalog:{}", dialect.name(), workspace_name.into()),
            artifact_ids,
            stats,
        }
    }
}

#[async_trait]
impl CompilerPass for OracleCatalogPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    fn cache_inputs(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.artifact_ids.iter().map(ToString::to_string).collect();
        ids.sort();
        ids.push(LOGIC_VERSION.to_string());
        ids.push(crate::sql_predicates::PREDICATES_VERSION.to_string());
        // Routines and views go through those readers: a change to either is a change here.
        ids.push(crate::plpgsql_analyzer::LOGIC_VERSION.to_string());
        ids.push(crate::plsql_analyzer::LOGIC_VERSION.to_string());
        ids.push(crate::view_analyzer::LOGIC_VERSION.to_string());
        if self.dialect == CatalogDialect::SqlServer {
            ids.push(crate::tsql_routines::LOGIC_VERSION.to_string());
        }
        if self.dialect == CatalogDialect::Informix {
            ids.push(crate::spl_routines::LOGIC_VERSION.to_string());
        }
        if self.dialect == CatalogDialect::MySql {
            ids.push(crate::mysql_routines::LOGIC_VERSION.to_string());
            ids.push(crate::mysql_analyzer::LOGIC_VERSION.to_string());
        }
        ids
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        let mut artifacts = Vec::with_capacity(self.artifact_ids.len());
        for id in &self.artifact_ids {
            match ctx.artifact_store.read(id) {
                Ok(Some(json)) => artifacts.push((
                    json["target"].as_str().unwrap_or_default().to_string(),
                    json["data"].clone(),
                )),
                Ok(None) => {}
                Err(e) => ctx.diagnostics.lock().unwrap().warning(
                    self.dialect.diagnostic(1),
                    format!("cannot read {} artifact {id}: {e}", self.dialect.name()),
                ),
            }
        }
        let (graph, stats) = recover_catalog_as(self.dialect, &artifacts);
        if stats.views_unparsed > 0 {
            ctx.diagnostics.lock().unwrap().warning(
                self.dialect.diagnostic(2),
                format!(
                    "{} view(s) from the {} catalog could not be read; they are counted in \
                     the catalog census but have no View object",
                    stats.views_unparsed,
                    self.dialect.display()
                ),
            );
        }
        // RFC 0252 §3.5 / RFC 0154 completeness: every Informix routine is kept without IR.
        let spl = stats.routines.routines.routines;
        if self.dialect == CatalogDialect::Informix && spl > 0 {
            ctx.diagnostics.lock().unwrap().warning(
                self.dialect.diagnostic(3),
                format!(
                    "{spl} Informix routine(s) and trigger action(s) are kept at signature \
                     fidelity without IR: there is no Informix SPL reader yet \
                     (sql-dialect-informix); their footprint comes from the SQL statements \
                     inside them"
                ),
            );
        }
        *self.stats.lock().unwrap() = stats;
        // A catalog read is the database's whole state: it replaces earlier reads, so an object
        // dropped from the database leaves the compiled model too.
        let knowledge =
            ekos_artifact::KnowledgeArtifact::new(&self.pass_id, self.artifact_ids.clone(), graph)
                .superseding_earlier_runs();
        let json = serde_json::to_value(&knowledge)
            .map_err(|e| PassError::failed(format!("serialize KnowledgeArtifact: {e}")))?;
        ctx.artifact_store
            .write(&knowledge.id, &json)
            .map_err(|e| PassError::failed(format!("write artifact: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: &str, name: &str, detail: Value) -> (String, Value) {
        (
            format!("oracle://erp/ADEMPIERE/{kind}/{name}"),
            json!({
                "kind": "object",
                "database": "erp",
                "object": { "kind": kind, "owner": "ADEMPIERE", "name": name, "status": "VALID", "detail": detail },
            }),
        )
    }

    fn catalog() -> Vec<(String, Value)> {
        vec![
            (
                "oracle://erp/ADEMPIERE".into(),
                json!({ "kind": "catalog", "database": "erp", "owner": "ADEMPIERE", "family": "dba",
                        "census": { "TABLE": { "valid": 2, "invalid": 0 } },
                        "write_check": { "result": "refused_by_server", "message": "ORA-01031" },
                        "log_state": { "log_mode": "NOARCHIVELOG" } }),
            ),
            object(
                "table",
                "C_INVOICE",
                json!({ "columns": [
                    { "name": "C_INVOICE_ID", "data_type": "NUMBER(10,0)", "nullable": false },
                    { "name": "ISACTIVE", "data_type": "CHAR(1)", "nullable": false, "default": "'Y'" },
                    { "name": "C_BPARTNER_ID", "data_type": "NUMBER(10,0)", "nullable": true, "comment": "Business partner",
                      "profile": { "tier": "p2", "nulls": 0, "nulls_exact": true } },
                ], "num_rows": 12, "comment": "Invoice",
                   "profile": { "tier": "p2", "row_count": 12, "row_count_exact": true } }),
            ),
            object(
                "table",
                "C_BPARTNER",
                json!({ "columns": [{ "name": "C_BPARTNER_ID", "data_type": "NUMBER(10,0)", "nullable": false }] }),
            ),
            object(
                "primary_key",
                "C_INVOICE_KEY",
                json!({ "table": "C_INVOICE", "columns": ["C_INVOICE_ID"] }),
            ),
            object(
                "primary_key",
                "C_BPARTNER_KEY",
                json!({ "table": "C_BPARTNER", "columns": ["C_BPARTNER_ID"] }),
            ),
            object(
                "check_constraint",
                "C_INVOICE_ISACTIVE_CHECK",
                json!({ "table": "C_INVOICE", "columns": ["ISACTIVE"], "condition": "IsActive IN ('Y','N')" }),
            ),
            object(
                "foreign_key",
                "CBPARTNER_CINVOICE",
                json!({ "table": "C_INVOICE", "columns": ["C_BPARTNER_ID"], "references_owner": "ADEMPIERE",
                        "references_table": "C_BPARTNER", "references_columns": ["C_BPARTNER_ID"],
                        "validated": false, "on_delete": "NO ACTION" }),
            ),
            object(
                "view",
                "C_INVOICE_V",
                json!({ "text": "SELECT i.C_Invoice_ID, bp.Name FROM C_Invoice i INNER JOIN C_BPartner bp ON (i.C_BPartner_ID=bp.C_BPartner_ID)" }),
            ),
            object(
                "function",
                "INVOICEOPEN",
                json!({ "text": "FUNCTION invoiceOpen (p_C_Invoice_ID IN NUMBER) RETURN NUMBER\nAS\n  v_Total NUMBER := 0;\nBEGIN\n  SELECT GrandTotal INTO v_Total FROM C_Invoice WHERE C_Invoice_ID = p_C_Invoice_ID;\n  RETURN v_Total;\nEND invoiceOpen;" }),
            ),
        ]
    }

    #[test]
    fn tables_columns_and_keys_take_the_sql_analyzer_shape() {
        let (g, stats) = recover_catalog(&catalog());
        assert_eq!(
            (stats.catalogs, stats.tables, stats.foreign_keys),
            (1, 2, 1)
        );
        let t = g.objects.iter().find(|o| o.name == "C_INVOICE").unwrap();
        assert_eq!(t.kind, ObjectKind::Table);
        let cols = t.properties["columns"].as_array().unwrap();
        assert_eq!(cols[0]["primary_key"], true);
        assert_eq!(cols[0]["not_null"], true);
        assert_eq!(cols[1]["default"], "'Y'");
        assert!(cols[2].get("not_null").is_none());
        assert_eq!(cols[2]["description"], "Business partner");
        assert_eq!(cols[2]["profile"]["nulls_exact"], true);
        assert_eq!(t.properties["profile"]["row_count"], 12);
        assert_eq!(t.properties["origin"], "live");
        assert_eq!(t.properties["dialect"], "oracle");
        assert_eq!(t.properties["description"], "Invoice");
        let checks = t.properties["check_constraints"].as_array().unwrap();
        assert_eq!(checks[0]["expression"], "IsActive IN ('Y','N')");
        assert!(
            checks[0]["predicates"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
        );
        let fk = g
            .relationships
            .iter()
            .find(|r| r.kind == RelationshipKind::ForeignKey)
            .unwrap();
        assert_eq!(
            fk.properties["fk_desc"],
            "C_INVOICE.C_BPARTNER_ID → C_BPARTNER.C_BPARTNER_ID"
        );
    }

    #[test]
    fn views_and_routines_are_read_like_their_files() {
        let (g, stats) = recover_catalog(&catalog());
        assert_eq!((stats.views, stats.views_unparsed), (1, 0));
        let v = g
            .objects
            .iter()
            .find(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "View"))
            .unwrap();
        assert_eq!(v.properties["origin"], "live");
        let p = g
            .objects
            .iter()
            .find(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "Procedure"))
            .unwrap();
        assert_eq!(p.name.to_lowercase(), "invoiceopen");
        assert_eq!(p.properties["origin"], "live");
        assert_eq!(stats.routines.routines.routines, 1);
        assert!(stats.routines.routines.statements >= 2);
    }

    /// An object an earlier read stored but the newest catalog no longer lists was dropped from
    /// the database: it must not be recovered.
    #[test]
    fn an_object_the_newest_catalog_does_not_list_is_not_recovered() {
        let mut artifacts = catalog();
        let listed: Vec<String> = artifacts
            .iter()
            .filter_map(|(t, _)| t.strip_prefix("oracle://erp/ADEMPIERE/"))
            .filter(|e| *e != "table/C_BPARTNER")
            .map(str::to_string)
            .collect();
        artifacts[0].1["objects"] = json!(listed);
        let (g, stats) = recover_catalog(&artifacts);
        assert_eq!(stats.stale_objects, 1);
        assert!(!g.objects.iter().any(|o| o.name == "C_BPARTNER"));
        assert!(g.objects.iter().any(|o| o.name == "C_INVOICE"));
        // Without a list (a catalog written before it existed) everything is kept.
        let (_, old) = recover_catalog(&catalog());
        assert_eq!(old.stale_objects, 0);
    }

    /// RFC 0212: the dictionary's flags land on the live table of the same name.
    #[test]
    fn dictionary_flags_land_on_the_table() {
        let mut artifacts = catalog();
        artifacts.push((
            "oracle://erp/ADEMPIERE/dictionary".into(),
            json!({ "kind": "dictionary", "database": "erp", "owner": "ADEMPIERE",
                    "tables": [{ "table_name": "C_Invoice", "deleteable": true, "change_log": false }] }),
        ));
        let (g, stats) = recover_catalog(&artifacts);
        assert_eq!(stats.dictionary_tables, 1);
        let t = g.objects.iter().find(|o| o.name == "C_INVOICE").unwrap();
        assert_eq!(t.properties["dictionary"]["deleteable"], true);
        assert_eq!(t.properties["dictionary"]["change_log"], false);
        let other = g.objects.iter().find(|o| o.name == "C_BPARTNER").unwrap();
        assert!(!other.properties.contains_key("dictionary"));
    }

    /// RFC 0256: each dictionary process is one keyed `AppProcess`, the newest read winning.
    #[test]
    fn dictionary_processes_become_keyed_app_processes() {
        let mut artifacts = catalog();
        let dict = |n: u32| {
            json!({ "kind": "dictionary", "database": "erp", "owner": "ADEMPIERE", "tables": [],
                    "processes": [
                        { "value": "C_Invoice_Generate", "name": "Generate Invoices",
                          "classname": "org.compiere.process.InvoiceGenerate", "active": true,
                          "schedules": n },
                        { "value": "AD_Synchronize", "name": "Sync",
                          "procedure_name": "AD_Synchronize", "active": true, "schedules": 0 }
                    ] })
        };
        artifacts.push(("oracle://erp/ADEMPIERE/dictionary".into(), dict(0)));
        artifacts.push(("oracle://erp/ADEMPIERE/dictionary".into(), dict(2)));
        let (g, stats) = recover_catalog(&artifacts);
        assert_eq!(stats.dictionary_processes, 2);
        let p: Vec<&KirObject> = g
            .objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "AppProcess"))
            .collect();
        assert_eq!(p.len(), 2);
        let inv = p.iter().find(|o| o.name == "C_Invoice_Generate").unwrap();
        assert_eq!(inv.properties["schedules"], 2, "the newest read wins");
        assert_eq!(inv.properties["origin"], "live");
        assert!(!inv.properties.contains_key("procedure_name"));
        let sync = p.iter().find(|o| o.name == "AD_Synchronize").unwrap();
        assert_eq!(sync.properties["procedure_name"], "AD_Synchronize");
        assert_eq!(
            inv.id,
            recover_catalog(&artifacts)
                .0
                .objects
                .iter()
                .find(|o| o.name == "C_Invoice_Generate")
                .unwrap()
                .id
        );
    }

    #[test]
    fn the_catalog_summary_is_one_keyed_object_per_owner() {
        let (g, _) = recover_catalog(&catalog());
        let c: Vec<&KirObject> = g
            .objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == CATALOG_KIND))
            .collect();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "erp/ADEMPIERE");
        assert_eq!(
            c[0].properties["write_check"]["result"],
            "refused_by_server"
        );
        assert_eq!(c[0].properties["log_state"]["log_mode"], "NOARCHIVELOG");
    }

    #[test]
    fn ids_are_stable_and_scoped_by_database_and_owner() {
        let (a, _) = recover_catalog(&catalog());
        let (b, _) = recover_catalog(&catalog());
        let ids = |g: &KirGraph| g.objects.iter().map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
        assert_ne!(
            live_id(CatalogDialect::Oracle, "table", "erp:ADEMPIERE.C_INVOICE"),
            live_id(CatalogDialect::Oracle, "table", "erp:OTHER.C_INVOICE")
        );
    }

    /// RFC 0235: generalising the pass must not move an Oracle id (a ledger already holds them).
    #[test]
    fn oracle_ids_keep_their_rfc_0211_key() {
        let expected = KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            b"oracle-live-table:erp:ADEMPIERE.C_INVOICE",
        ));
        let (g, _) = recover_catalog(&catalog());
        assert!(g.objects.iter().any(|o| o.id == expected));
    }

    fn pg_object(kind: &str, name: &str, detail: Value) -> (String, Value) {
        (
            format!("postgres://shop/public/{kind}/{name}"),
            json!({ "kind": "object", "database": "shop",
                    "object": { "kind": kind, "owner": "public", "name": name, "status": null, "detail": detail } }),
        )
    }

    /// What `ekos-plugin-postgres` emits for a small schema.
    fn pg_catalog() -> Vec<(String, Value)> {
        vec![
            (
                "postgres://shop/public".into(),
                json!({ "kind": "catalog", "database": "shop", "owner": "public", "family": "pg_catalog",
                        "census": { "TABLE": { "valid": 2, "invalid": 0 } },
                        "write_check": { "result": "refused_by_server", "message": "permission denied" } }),
            ),
            pg_object(
                "table",
                "customers",
                json!({ "columns": [
                { "name": "id", "data_type": "integer", "nullable": false, "identity": "a" }] }),
            ),
            pg_object(
                "table",
                "orders",
                json!({ "columns": [
                { "name": "id", "data_type": "integer", "nullable": false },
                { "name": "customer_id", "data_type": "integer", "nullable": true },
                { "name": "total", "data_type": "numeric(10,2)", "nullable": false, "default": "0" }],
                "comment": "One order" }),
            ),
            pg_object(
                "primary_key",
                "orders.orders_pkey",
                json!({ "table": "orders", "columns": ["id"] }),
            ),
            pg_object(
                "primary_key",
                "customers.customers_pkey",
                json!({ "table": "customers", "columns": ["id"] }),
            ),
            pg_object(
                "check_constraint",
                "orders.orders_total_check",
                json!({ "table": "orders", "columns": ["total"], "condition": "total >= 0" }),
            ),
            pg_object(
                "foreign_key",
                "orders.orders_customer_fk",
                json!({ "table": "orders", "columns": ["customer_id"],
                "references_owner": "public", "references_table": "customers", "references_columns": ["id"],
                "validated": true, "on_delete": "CASCADE" }),
            ),
            pg_object(
                "view",
                "big_orders",
                json!({ "text": " SELECT id, total\n   FROM orders\n  WHERE total > 100::numeric;" }),
            ),
            pg_object(
                "function",
                "order_total(p integer)",
                json!({ "language": "plpgsql", "text":
                "CREATE OR REPLACE FUNCTION public.order_total(p integer)\n RETURNS numeric\n LANGUAGE plpgsql\nAS $function$\nDECLARE v numeric;\nBEGIN\n  SELECT total INTO v FROM orders WHERE id = p;\n  RETURN v;\nEND;\n$function$\n" }),
            ),
            pg_object(
                "trigger",
                "orders.orders_audit",
                json!({ "table": "orders", "text":
                "CREATE TRIGGER orders_audit AFTER INSERT ON public.orders FOR EACH ROW EXECUTE FUNCTION public.order_audit()" }),
            ),
        ]
    }

    /// RFC 0256: iDempiere on PostgreSQL — the dictionary artifact `ekos-plugin-postgres` emits
    /// gives the same table flags and the same `AppProcess` objects as Oracle's, matched to the
    /// lower-case tables by name.
    #[test]
    fn a_postgres_dictionary_gives_the_same_flags_and_processes_as_oracle() {
        let dict = |db: &str, owner: &str| {
            json!({ "kind": "dictionary", "database": db, "owner": owner,
                    "tables": [
                        { "table_name": "Orders", "deleteable": false, "change_log": true,
                          "view": false, "active": true }],
                    "processes": [
                        { "value": "C_Invoice_Generate", "name": "Generate Invoices",
                          "classname": "org.compiere.process.InvoiceGenerate", "active": true,
                          "schedules": 1 },
                        { "value": "AD_Synchronize", "name": "Sync",
                          "procedure_name": "AD_Synchronize", "active": true, "schedules": 0 }] })
        };
        let mut pg = pg_catalog();
        pg.push((
            "postgres://shop/public/dictionary".into(),
            dict("shop", "public"),
        ));
        let (g, stats) = recover_catalog_as(CatalogDialect::Postgres, &pg);
        assert_eq!(
            (stats.dictionary_tables, stats.dictionary_processes),
            (1, 2)
        );
        let orders = g.objects.iter().find(|o| o.name == "orders").unwrap();
        assert_eq!(orders.properties["dictionary"]["deleteable"], false);
        assert_eq!(orders.properties["dictionary"]["change_log"], true);
        assert_eq!(orders.properties["dictionary"]["table_name"], "Orders");
        let customers = g.objects.iter().find(|o| o.name == "customers").unwrap();
        assert!(!customers.properties.contains_key("dictionary"));

        let mut ora = catalog();
        ora.push((
            "oracle://erp/ADEMPIERE/dictionary".into(),
            dict("erp", "ADEMPIERE"),
        ));
        let (og, _) = recover_catalog(&ora);
        let processes = |g: &KirGraph| -> Vec<(String, serde_json::Map<String, Value>)> {
            g.objects
                .iter()
                .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "AppProcess"))
                .map(|o| {
                    let mut p = o.properties.clone();
                    // Where it was read differs by design; what it is must not.
                    for k in ["database", "owner", "dialect"] {
                        p.remove(k);
                    }
                    (o.name.clone(), p.into_iter().collect())
                })
                .collect()
        };
        let (pp, op) = (processes(&g), processes(&og));
        assert_eq!(pp.len(), 2);
        assert_eq!(pp, op, "PostgreSQL's processes are Oracle's");
        let sync = g
            .objects
            .iter()
            .find(|o| o.name == "AD_Synchronize")
            .unwrap();
        assert_eq!(sync.properties["database"], "shop");
        assert_eq!(sync.properties["owner"], "public");
        assert_ne!(
            sync.id,
            og.objects
                .iter()
                .find(|o| o.name == "AD_Synchronize")
                .unwrap()
                .id,
            "keyed by engine, database and owner"
        );
    }

    /// RFC 0259 D5: a DuckDB file's catalog compiles like PostgreSQL's, its views read by the
    /// DuckDB dialect (here `GROUP BY ALL` and a `QUALIFY`, which only it reads).
    #[test]
    fn a_duckdb_catalog_compiles_with_its_own_dialect() {
        let obj = |kind: &str, name: &str, detail: Value| {
            (
                format!("duckdb://marts/gold/{kind}/{name}"),
                json!({ "kind": "object", "database": "marts",
                        "object": { "kind": kind, "owner": "gold", "name": name, "status": null,
                                    "detail": detail } }),
            )
        };
        let artifacts = vec![
            (
                "duckdb://marts/gold".to_string(),
                json!({ "kind": "catalog", "database": "marts", "owner": "gold",
                        "family": "duckdb_catalog",
                        "census": { "TABLE": { "valid": 1, "invalid": 0 },
                                    "VIEW": { "valid": 1, "invalid": 0 } },
                        "write_check": { "result": "refused_by_server", "message": "read-only" },
                        "objects": ["table/fct_invoice", "view/v_status"] }),
            ),
            obj(
                "table",
                "fct_invoice",
                json!({ "columns": [
                    { "name": "docstatus", "data_type": "VARCHAR", "nullable": true },
                    { "name": "total", "data_type": "DECIMAL(18,2)", "nullable": true }] }),
            ),
            obj(
                "view",
                "v_status",
                json!({ "text": "SELECT docstatus, sum(total) AS t FROM gold.fct_invoice \
                                 GROUP BY ALL QUALIFY rank() OVER (ORDER BY t DESC) <= 3" }),
            ),
        ];
        let (g, stats) = recover_catalog_as(CatalogDialect::DuckDb, &artifacts);
        assert_eq!((stats.catalogs, stats.tables), (1, 1));
        assert_eq!((stats.views, stats.views_unparsed), (1, 0), "{stats:?}");
        let t = g.objects.iter().find(|o| o.name == "fct_invoice").unwrap();
        assert_eq!(t.properties["dialect"], "duckdb");
        assert!(
            g.objects
                .iter()
                .any(|o| o.kind == ObjectKind::Custom("DuckDbCatalog".into()))
        );
    }

    #[test]
    fn a_postgres_catalog_compiles_like_its_ddl_files() {
        let (g, stats) = recover_catalog_as(CatalogDialect::Postgres, &pg_catalog());
        assert_eq!(
            (stats.catalogs, stats.tables, stats.foreign_keys),
            (1, 2, 1)
        );
        assert_eq!((stats.views, stats.views_unparsed), (1, 0));
        assert_eq!(stats.routines.routines.routines, 1);
        assert_eq!(stats.routines.triggers, 1);
        let t = g.objects.iter().find(|o| o.name == "orders").unwrap();
        assert_eq!(t.properties["dialect"], "postgres");
        assert_eq!(t.properties["origin"], "live");
        assert_eq!(t.properties["columns"][0]["primary_key"], true);
        assert_eq!(t.properties["columns"][2]["default"], "0");
        assert_eq!(t.properties["description"], "One order");
        let c = g.objects.iter().find(|o| o.name == "customers").unwrap();
        assert_eq!(c.properties["columns"][0]["identity"], "a");
        let custom = |k: &str| {
            g.objects
                .iter()
                .filter(|o| matches!(&o.kind, ObjectKind::Custom(x) if x == k))
                .count()
        };
        assert_eq!(custom("PostgresCatalog"), 1);
        assert_eq!(custom("OracleCatalog"), 0);
        assert_eq!(custom("View"), 1);
        assert_eq!(custom("Procedure"), 1);
        assert_eq!(custom("Trigger"), 1);
        assert!(
            g.objects
                .iter()
                .filter(
                    |o| matches!(&o.kind, ObjectKind::Custom(k) if k == "Procedure" || k == "View")
                )
                .all(|o| o.properties["dialect"] == "postgres" && o.properties["origin"] == "live")
        );
        // A Postgres table and an Oracle table of the same (database, owner, name) differ.
        assert_ne!(
            live_id(CatalogDialect::Postgres, "table", "shop:public.orders"),
            live_id(CatalogDialect::Oracle, "table", "shop:public.orders")
        );
    }

    #[test]
    fn a_dropped_postgres_object_leaves_with_the_newest_catalog() {
        let mut artifacts = pg_catalog();
        artifacts[0].1["objects"] = json!(["table/orders"]);
        let (g, stats) = recover_catalog_as(CatalogDialect::Postgres, &artifacts);
        assert!(stats.stale_objects > 0);
        assert!(!g.objects.iter().any(|o| o.name == "customers"));
    }

    #[test]
    fn a_clickhouse_catalog_has_tables_with_engine_keys_and_views() {
        let artifacts = vec![
            (
                "clickhouse://wh/analytics".into(),
                json!({ "kind": "catalog", "database": "wh", "owner": "analytics", "family": "system",
                        "census": { "TABLE": { "valid": 1, "invalid": 0 } } }),
            ),
            (
                "clickhouse://wh/analytics/table/events".into(),
                json!({ "kind": "object", "database": "wh", "object": { "kind": "table", "owner": "analytics",
                        "name": "events", "status": null, "detail": { "engine": "MergeTree", "sorting_key": "ts, id",
                        "columns": [{ "name": "id", "data_type": "UInt64", "nullable": false },
                                    { "name": "note", "data_type": "Nullable(String)", "nullable": true }] } } }),
            ),
            (
                "clickhouse://wh/analytics/view/daily".into(),
                json!({ "kind": "object", "database": "wh", "object": { "kind": "view", "owner": "analytics",
                        "name": "daily", "status": null,
                        "detail": { "text": "SELECT toDate(ts) AS d, count() AS n FROM analytics.events GROUP BY d" } } }),
            ),
        ];
        let (g, stats) = recover_catalog_as(CatalogDialect::ClickHouse, &artifacts);
        assert_eq!((stats.tables, stats.views, stats.views_unparsed), (1, 1, 0));
        let t = g.objects.iter().find(|o| o.name == "events").unwrap();
        assert_eq!(t.properties["engine"], "MergeTree");
        assert_eq!(t.properties["sorting_key"], "ts, id");
        assert_eq!(t.properties["dialect"], "clickhouse");
        assert_eq!(t.properties["columns"][0]["not_null"], true);
        assert!(t.properties["columns"][1].get("not_null").is_none());
        assert!(
            g.objects
                .iter()
                .any(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "ClickHouseCatalog"))
        );
    }

    /// RFC 0252 §3.5: a SQL Server catalog — tables with keys and an FK, a view re-headed from
    /// its `sys.sql_modules` text, a procedure and a trigger at signature fidelity.
    #[test]
    fn a_sqlserver_catalog_compiles_tables_views_routines_and_triggers() {
        let obj = |kind: &str, name: &str, detail: Value| -> (String, Value) {
            (
                format!("sqlserver://erp/sales/{kind}/{name}"),
                json!({ "kind": "object", "database": "erp", "object": { "kind": kind,
                        "owner": "sales", "name": name, "status": null, "detail": detail } }),
            )
        };
        let artifacts = vec![
            (
                "sqlserver://erp/sales".into(),
                json!({ "kind": "catalog", "database": "erp", "owner": "sales", "family": "sys",
                        "census": { "TABLE": { "valid": 2, "invalid": 0 } },
                        "write_check": { "result": "refused_by_server", "method": "permissions" } }),
            ),
            obj(
                "table",
                "customers",
                json!({ "columns": [
                { "name": "id", "data_type": "int", "nullable": false, "identity": "IDENTITY" }] }),
            ),
            obj(
                "table",
                "orders",
                json!({ "comment": "One order", "columns": [
                { "name": "id", "data_type": "bigint", "nullable": false },
                { "name": "customer_id", "data_type": "int", "nullable": true },
                { "name": "total", "data_type": "decimal(12,2)", "nullable": false }],
                "profile": { "tier": "p0", "row_count": 3, "row_count_exact": false } }),
            ),
            obj(
                "primary_key",
                "orders.PK_orders",
                json!({ "table": "orders", "columns": ["id"], "validated": true }),
            ),
            obj(
                "check_constraint",
                "orders.CK_total",
                json!({ "table": "orders", "columns": [],
                "validated": true, "condition": "[total]>=(0)" }),
            ),
            obj(
                "foreign_key",
                "orders.FK_orders_customers",
                json!({ "table": "orders",
                "columns": ["customer_id"], "references_owner": "sales", "references_table": "customers",
                "references_columns": ["id"], "validated": true, "on_delete": "NO ACTION" }),
            ),
            obj(
                "view",
                "big_orders",
                json!({ "language": "tsql",
                "text": "CREATE VIEW [sales].[big_orders] AS SELECT id, total FROM sales.orders WHERE total > 100" }),
            ),
            obj(
                "procedure",
                "close_order",
                json!({ "language": "tsql", "arguments": ["@id bigint"],
                "text": "CREATE PROCEDURE sales.close_order @id bigint AS\nBEGIN\n  DELETE FROM sales.orders WHERE id = @id;\nEND" }),
            ),
            obj(
                "trigger",
                "orders_audit",
                json!({ "language": "tsql", "table": "orders",
                "timing": "AFTER", "events": ["INSERT"],
                "text": "CREATE TRIGGER sales.orders_audit ON sales.orders AFTER INSERT AS SELECT id FROM inserted" }),
            ),
        ];
        let (g, stats) = recover_catalog_as(CatalogDialect::SqlServer, &artifacts);
        assert_eq!(
            (
                stats.catalogs,
                stats.tables,
                stats.foreign_keys,
                stats.views,
                stats.views_unparsed
            ),
            (1, 2, 1, 1, 0)
        );
        assert_eq!(
            (stats.routines.routines.routines, stats.routines.triggers),
            (2, 1)
        );
        let orders = g.objects.iter().find(|o| o.name == "orders").unwrap();
        assert_eq!(orders.properties["dialect"], "sqlserver");
        assert_eq!(orders.properties["origin"], "live");
        assert_eq!(orders.properties["owner"], "sales");
        assert_eq!(orders.properties["description"], "One order");
        assert_eq!(orders.properties["columns"][0]["primary_key"], true);
        assert!(orders.properties["check_constraints"][0]["expression"] == "[total]>=(0)");
        let kinds = |k: &str| {
            g.objects
                .iter()
                .filter(|o| o.kind == ObjectKind::Custom(k.into()))
                .count()
        };
        assert_eq!(
            (
                kinds("View"),
                kinds("Procedure"),
                kinds("Trigger"),
                kinds("SqlServerCatalog")
            ),
            (1, 2, 1, 1)
        );
        let view = g
            .objects
            .iter()
            .find(|o| o.kind == ObjectKind::Custom("View".into()))
            .unwrap();
        assert_eq!(view.name, "big_orders");
        assert!(view.properties["reads"].to_string().contains("orders"));
        let p = g.objects.iter().find(|o| o.name == "close_order").unwrap();
        assert!(p.properties["writes"].to_string().contains("orders"));
        assert_eq!(p.properties["dialect"], "sqlserver");
    }

    /// RFC 0252 §3.5: an Informix catalog — tables with keys and an FK, a view re-headed from its
    /// `sysviews` text, an SPL procedure without IR and a trigger.
    #[test]
    fn an_informix_catalog_compiles_tables_views_routines_and_triggers() {
        let obj = |kind: &str, name: &str, detail: Value| -> (String, Value) {
            (
                format!("informix://shop/sales/{kind}/{name}"),
                json!({ "kind": "object", "database": "shop", "object": { "kind": kind,
                        "owner": "sales", "name": name, "status": null, "detail": detail } }),
            )
        };
        let artifacts = vec![
            (
                "informix://shop/sales".into(),
                json!({ "kind": "catalog", "database": "shop", "owner": "sales",
                        "family": "systables",
                        "census": { "TABLE": { "valid": 2, "invalid": 0 } },
                        "write_check": { "result": "refused_by_server", "method": "permissions" } }),
            ),
            obj(
                "table",
                "customers",
                json!({ "columns": [
                { "name": "id", "data_type": "serial", "nullable": false, "identity": "SERIAL" }] }),
            ),
            obj(
                "table",
                "orders",
                json!({ "columns": [
                { "name": "id", "data_type": "serial8", "nullable": false },
                { "name": "customer_id", "data_type": "integer", "nullable": true }],
                "num_rows": 4,
                "profile": { "tier": "p0", "row_count": 4, "row_count_exact": false } }),
            ),
            obj(
                "primary_key",
                "orders.pk_orders",
                json!({ "table": "orders", "columns": ["id"], "validated": true }),
            ),
            obj(
                "foreign_key",
                "orders.fk_orders_customers",
                json!({ "table": "orders",
                "columns": ["customer_id"], "references_owner": "sales", "references_table": "customers",
                "references_columns": ["id"], "validated": true, "on_delete": "NO ACTION" }),
            ),
            obj(
                "view",
                "big_orders",
                json!({ "language": "informix",
                "text": "create view \"sales\".big_orders (id,customer_id) as select x0.id ,x0.customer_id from \"sales\".orders x0 where (x0.id > 100 ) ;" }),
            ),
            obj(
                "procedure",
                "close_order",
                json!({ "language": "spl", "comment": "Closes one order",
                "text": "CREATE PROCEDURE \"sales\".close_order(p_id INT8)\n  DELETE FROM \"sales\".orders WHERE id = p_id;\nEND PROCEDURE" }),
            ),
            obj(
                "trigger",
                "orders_audit",
                json!({ "language": "informix", "table": "orders", "timing": "AFTER",
                "events": ["INSERT"],
                "text": "create trigger \"sales\".orders_audit insert on \"sales\".orders referencing new as n\nfor each row (insert into \"sales\".order_log (order_id) values (n.id))",
                "action": "for each row (insert into \"sales\".order_log (order_id) values (n.id))" }),
            ),
        ];
        let (g, stats) = recover_catalog_as(CatalogDialect::Informix, &artifacts);
        assert_eq!(
            (
                stats.catalogs,
                stats.tables,
                stats.foreign_keys,
                stats.views,
                stats.views_unparsed
            ),
            (1, 2, 1, 1, 0)
        );
        assert_eq!(
            (stats.routines.routines.routines, stats.routines.triggers),
            (2, 1)
        );
        let orders = g.objects.iter().find(|o| o.name == "orders").unwrap();
        assert_eq!(orders.properties["dialect"], "informix");
        assert_eq!(orders.properties["origin"], "live");
        assert_eq!(orders.properties["columns"][0]["primary_key"], true);
        let kinds = |k: &str| {
            g.objects
                .iter()
                .filter(|o| o.kind == ObjectKind::Custom(k.into()))
                .count()
        };
        assert_eq!(
            (
                kinds("View"),
                kinds("Procedure"),
                kinds("Trigger"),
                kinds("InformixCatalog")
            ),
            (1, 2, 1, 1)
        );
        let view = g
            .objects
            .iter()
            .find(|o| o.kind == ObjectKind::Custom("View".into()))
            .unwrap();
        assert!(view.properties["reads"].to_string().contains("orders"));
        let p = g.objects.iter().find(|o| o.name == "close_order").unwrap();
        assert!(p.properties["writes"].to_string().contains("orders"));
        assert_eq!(p.properties["ir"], false);
        assert_eq!(p.properties["description"], "Closes one order");
    }
}
