//! Quality rules, their results and scores (RFC 0318 §2–3, P6.8 slice 1).
//!
//! Pure. A score is **computed from rule results, never asserted**:
//!
//! - **Rules** are the checks the pipeline already runs (§2.2 step 1): every dbt test on a silver or gold column
//!   (`dbt_tests` on the compiled dbt `Table`), every bronze reconciliation and every mart reconciliation the
//!   lakehouse recorded. All are `active`; steward-authored rules are slice 2.
//! - **Results** come from the lakehouse's facts: a model's latest `LakehouseRun` (ok = built and every attached test
//!   passed; failed = the failing tests named with dbt's message), a table's latest reconciliation `LakehouseMetric`
//!   (verdict and whether the planted control fired), a measure's latest `mart_reconcile`. Counts only, never a row.
//! - **Scores** are the severity-weighted share of an asset's rules that passed on the last run (critical 4, high 3,
//!   medium 2, low 1). A failed reconciliation, or a planted control that did not fire, makes the asset
//!   **unverified**: the number is then not a grade. An asset with no rule has **no score**.

use crate::assets::{AssetType, Index, Layer};
use ekos_kir::KirObject;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn weight(self) -> u32 {
        match self {
            Severity::Low => 1,
            Severity::Medium => 2,
            Severity::High => 3,
            Severity::Critical => 4,
        }
    }
}

/// One rule. `asset` is the qualified name it checks (a column, a table).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub asset: String,
    /// The table the rule's results come from (`dolibarr.llx_societe`, `gold.sales`): a run fact's `table`.
    pub table: String,
    /// The layer of the runs that test it (`silver`, `gold`): bronze, silver and gold runs of one table share its
    /// name, so a run is matched on both. Empty for a reconciliation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layer: String,
    pub check: String,
    /// completeness, uniqueness, validity, consistency, reconciliation.
    pub dimension: String,
    pub severity: Severity,
    /// Where the rule comes from: `dbt test`, `reconciliation`, `mart reconciliation`.
    pub source: String,
    /// The dbt test's name, or its prefix (`relationships_<model>_<column>__…`), for matching a failure to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
    /// For a mart reconciliation, the measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
    pub state: String,
}

/// What a check does and how much a failure weighs, for the checks the pipeline generates.
fn check_meta(check: &str) -> (&'static str, Severity) {
    match check {
        "not_null" => ("completeness", Severity::High),
        "unique" => ("uniqueness", Severity::High),
        "accepted_values" => ("validity", Severity::Medium),
        // Generated as warnings: an orphan reference is reported, the load goes on.
        "relationships" => ("consistency", Severity::Low),
        "reconciliation" | "mart_reconciliation" => ("reconciliation", Severity::Critical),
        _ => ("validity", Severity::Medium),
    }
}

/// The namespace of rule ids. Fixed: changing it changes every id.
const RULES: Uuid = Uuid::from_bytes([
    0x3c, 0x91, 0x0d, 0x5e, 0x27, 0x6a, 0x4b, 0x8f, 0xa4, 0x12, 0x6e, 0x70, 0x9b, 0x2d, 0xc1, 0x58,
]);

fn rule_id(asset: &str, check: &str) -> String {
    Uuid::new_v5(&RULES, format!("{asset}:{check}").as_bytes()).to_string()
}

fn rule(asset: String, table: String, check: &str, source: &str) -> Rule {
    let (dimension, severity) = check_meta(check);
    Rule {
        id: rule_id(&asset, check),
        asset,
        table,
        layer: String::new(),
        check: check.into(),
        dimension: dimension.into(),
        severity,
        source: source.into(),
        test: None,
        measure: None,
        state: "active".into(),
    }
}

/// A model's run table key, as the lakehouse records it: `schema__t` → `schema.t`, `gold__m` → `gold.m`.
pub fn run_table(model: &str) -> String {
    match model.split_once("__") {
        Some((schema, t)) => format!("{schema}.{t}"),
        None => model.to_string(),
    }
}

/// One `LakehouseRun` fact, as much of it as quality needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunFact {
    pub table: String,
    pub layer: String,
    pub run_id: String,
    pub status: String,
    #[serde(default)]
    pub message: Option<String>,
    pub at: String,
}

/// One reconciliation `LakehouseMetric`: a bronze table's (`verdict`, `control_fired`) or a mart measure's (`equal`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckFact {
    pub table: String,
    #[serde(default)]
    pub measure: Option<String>,
    pub run_id: String,
    /// `green`, `diverged`, `unverified`; for a measure, `equal` or `different`.
    pub verdict: String,
    /// `None`: no rows to plant a control in.
    #[serde(default)]
    pub control_fired: Option<bool>,
    pub at: String,
}

fn text(o: &KirObject, k: &str) -> Option<String> {
    o.properties
        .get(k)
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The quality facts among the ledger's objects: run facts and reconciliation metrics.
pub fn facts(objects: &[&KirObject]) -> (Vec<RunFact>, Vec<CheckFact>) {
    let mut runs = Vec::new();
    let mut checks = Vec::new();
    for o in objects {
        let kind = match &o.kind {
            ekos_kir::ObjectKind::Custom(k) => k.as_str(),
            _ => continue,
        };
        let at = o.created_at.to_rfc3339();
        let Some(table) = text(o, "table") else {
            continue;
        };
        if kind == "LakehouseRun" {
            runs.push(RunFact {
                table,
                layer: text(o, "layer").unwrap_or_default(),
                run_id: text(o, "run_id").unwrap_or_default(),
                status: text(o, "status").unwrap_or_default(),
                message: text(o, "message"),
                at,
            });
        } else if kind == "LakehouseMetric" {
            match text(o, "metric").as_deref() {
                Some("reconciliation") => checks.push(CheckFact {
                    table,
                    measure: None,
                    run_id: text(o, "run_id").unwrap_or_default(),
                    verdict: text(o, "verdict").unwrap_or_default(),
                    control_fired: o.properties.get("control_fired").and_then(Value::as_bool),
                    at,
                }),
                Some("mart_reconcile") => {
                    let equal = o.properties.get("equal").and_then(Value::as_bool) == Some(true);
                    checks.push(CheckFact {
                        table,
                        measure: text(o, "measure"),
                        run_id: text(o, "gold_run_id").unwrap_or_default(),
                        verdict: if equal { "equal" } else { "different" }.into(),
                        control_fired: None,
                        at,
                    });
                }
                _ => {}
            }
        }
    }
    (runs, checks)
}

/// The rules the pipeline already runs: dbt tests on silver and gold columns, and the reconciliations recorded.
pub fn rules(idx: &Index, objects: &[&KirObject], checks: &[CheckFact]) -> Vec<Rule> {
    let mut out = Vec::new();
    for o in objects {
        let Some(a) = idx.main_of(&o.id) else {
            continue;
        };
        if !matches!(a.layer, Layer::Silver | Layer::Gold) || a.asset_type != AssetType::Table {
            continue;
        }
        let table = run_table(&o.name);
        for col in o
            .properties
            .get("columns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(name) = col.get("name").and_then(Value::as_str) else {
                continue;
            };
            for t in col
                .get("dbt_tests")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(check) = t.as_str() else { continue };
                let mut r = rule(
                    format!("{}.{name}", a.qualified_name),
                    table.clone(),
                    check,
                    "dbt test",
                );
                r.test = Some(format!("{check}_{}_{name}", o.name));
                r.layer = if a.layer == Layer::Gold {
                    "gold"
                } else {
                    "silver"
                }
                .into();
                out.push(r);
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for c in checks {
        if !seen.insert((c.table.clone(), c.measure.clone())) {
            continue;
        }
        let r = match &c.measure {
            None => bronze_of(idx, &c.table)
                .map(|qn| rule(qn, c.table.clone(), "reconciliation", "reconciliation")),
            Some(m) => {
                let model = c.table.replacen('.', "__", 1);
                idx.by_qualified_name(&format!("lakehouse/gold/{model}"))
                    .map(|a| {
                        let mut r = rule(
                            format!("{}.{m}", a.qualified_name),
                            c.table.clone(),
                            "mart_reconciliation",
                            "mart reconciliation",
                        );
                        r.measure = Some(m.clone());
                        r
                    })
            }
        };
        out.extend(r);
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// The bronze asset a reconciliation's `owner.table` names: the bronze table of that name whose source ends with the
/// owner (`doli_dolibarr` for `dolibarr`), or the only one of that name.
fn bronze_of(idx: &Index, table: &str) -> Option<String> {
    let (owner, name) = table.rsplit_once('.').unwrap_or(("", table));
    let found: Vec<&str> = idx
        .assets
        .iter()
        .filter(|a| {
            a.layer == Layer::Bronze
                && a.asset_type == AssetType::Table
                && a.name.eq_ignore_ascii_case(name)
        })
        .map(|a| a.qualified_name.as_str())
        .collect();
    if found.len() == 1 {
        return Some(found[0].to_string());
    }
    let by_owner: Vec<&&str> = found
        .iter()
        .filter(|q| {
            q.rsplit_once('.').is_some_and(|(src, _)| {
                src.to_ascii_lowercase()
                    .ends_with(&owner.to_ascii_lowercase())
            })
        })
        .collect();
    (by_owner.len() == 1).then(|| by_owner[0].to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    /// No result on the last run (never run, or the model did not build, so its tests did not run). Not a pass.
    NotRun,
}

/// One rule's last result: pass, fail (with dbt's failing count when it gives one) or not run, and from which run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Result {
    pub rule: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// How the outcome was read, in words.
    pub basis: String,
    /// For a reconciliation: the planted control did not fire, or the comparison diverged — the asset is unverified.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unverifies: bool,
}

/// A failed run's message, as the lakehouse writes it: `<test>: <dbt message>; <test>: …`.
fn failures(message: &str) -> Vec<(&str, Option<u64>)> {
    message
        .split("; ")
        .filter_map(|e| e.split_once(": "))
        .map(|(name, msg)| (name, failing_count(msg)))
        .collect()
}

/// `Got 5 results, configured to …` → 5.
fn failing_count(msg: &str) -> Option<u64> {
    let rest = msg.strip_prefix("Got ")?;
    rest.split_whitespace().next()?.parse().ok()
}

fn names_test(entry: &str, test: &str) -> bool {
    entry == test
        || entry
            .strip_prefix(test)
            .is_some_and(|r| r.starts_with("__"))
}

/// The latest of each key, by time.
fn latest<T, K: Ord>(
    items: &[T],
    key: impl Fn(&T) -> K,
    at: impl Fn(&T) -> &str,
) -> BTreeMap<K, &T> {
    let mut m: BTreeMap<K, &T> = BTreeMap::new();
    for i in items {
        let k = key(i);
        if m.get(&k).is_none_or(|old| at(old) < at(i)) {
            m.insert(k, i);
        }
    }
    m
}

/// Each rule's result on the last run it has.
pub fn results(rules: &[Rule], runs: &[RunFact], checks: &[CheckFact]) -> Vec<Result> {
    let last_run = latest(runs, |r| (r.table.clone(), r.layer.clone()), |r| &r.at);
    let last_check = latest(checks, |c| (c.table.clone(), c.measure.clone()), |c| &c.at);
    rules
        .iter()
        .map(|r| match r.check.as_str() {
            "reconciliation" | "mart_reconciliation" => check_result(
                r,
                last_check
                    .get(&(r.table.clone(), r.measure.clone()))
                    .copied(),
            ),
            _ => test_result(
                r,
                last_run.get(&(r.table.clone(), r.layer.clone())).copied(),
            ),
        })
        .collect()
}

fn test_result(r: &Rule, run: Option<&RunFact>) -> Result {
    let mut out = Result {
        rule: r.id.clone(),
        outcome: Outcome::NotRun,
        failing: None,
        run_id: None,
        at: None,
        basis: "no run recorded".into(),
        unverifies: false,
    };
    let Some(run) = run else { return out };
    out.run_id = Some(run.run_id.clone());
    out.at = Some(run.at.clone());
    if run.status == "ok" {
        out.outcome = Outcome::Pass;
        out.basis = "the model built and every test on it passed".into();
        return out;
    }
    let entries = failures(run.message.as_deref().unwrap_or_default());
    let test = r.test.as_deref().unwrap_or_default();
    if let Some((_, n)) = entries.iter().find(|(e, _)| names_test(e, test)) {
        out.outcome = Outcome::Fail;
        out.failing = *n;
        out.basis = "named among the run's failing tests".into();
    } else if entries.iter().any(|(_, n)| n.is_some()) {
        out.outcome = Outcome::Pass;
        out.basis = "the run failed on other tests; this one is not among them".into();
    } else {
        out.basis = "the model did not build, so its tests did not run".into();
    }
    out
}

fn check_result(r: &Rule, c: Option<&CheckFact>) -> Result {
    let mut out = Result {
        rule: r.id.clone(),
        outcome: Outcome::NotRun,
        failing: None,
        run_id: None,
        at: None,
        basis: "no reconciliation recorded".into(),
        unverifies: false,
    };
    let Some(c) = c else { return out };
    out.run_id = Some(c.run_id.clone());
    out.at = Some(c.at.clone());
    let (outcome, basis, unverifies) = match (c.verdict.as_str(), c.control_fired) {
        (_, Some(false)) => (
            Outcome::Fail,
            "the planted control did not fire: agreement proves nothing",
            true,
        ),
        ("green", _) => (
            Outcome::Pass,
            "every tier agreed with the source and the planted control fired",
            false,
        ),
        ("equal", _) => (Outcome::Pass, "the measure's total equals silver's", false),
        ("diverged", _) => (
            Outcome::Fail,
            "a tier found a difference from the source",
            true,
        ),
        ("different", _) => (
            Outcome::Fail,
            "the measure's total differs from silver's",
            true,
        ),
        _ => (
            Outcome::Fail,
            "the reconciliation could not verify the table",
            true,
        ),
    };
    out.outcome = outcome;
    out.basis = basis.into();
    out.unverifies = unverifies;
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Good,
    Warning,
    Failing,
}

/// Thresholds a score is banded against (RFC 0318 §3). Per domain and for critical data elements in slice 2.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    pub good: f64,
    pub warning: f64,
}

pub const DEFAULT_THRESHOLDS: Thresholds = Thresholds {
    good: 0.95,
    warning: 0.80,
};

/// An asset's (or a domain's) score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub rules: usize,
    pub passed: usize,
    pub failed: usize,
    pub not_run: usize,
    /// Severity-weighted share passed, 0–1; `None` with no rule.
    pub score: Option<f64>,
    /// `scored`, `unverified` (a reconciliation failed or its control did not fire), `no_rules`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<Band>,
    /// The worst contributing results: failed first, by severity.
    pub worst: Vec<Worst>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worst {
    pub asset: String,
    pub check: String,
    pub severity: Severity,
    pub result: Result,
}

/// The score over a set of rules and their results.
pub fn score(pairs: &[(&Rule, &Result)], t: Thresholds) -> Score {
    let (mut total, mut good) = (0u32, 0u32);
    let mut s = Score {
        rules: pairs.len(),
        passed: 0,
        failed: 0,
        not_run: 0,
        score: None,
        state: "no_rules".into(),
        band: None,
        worst: vec![],
    };
    let mut unverified = false;
    for (r, res) in pairs {
        let w = r.severity.weight();
        total += w;
        match res.outcome {
            Outcome::Pass => {
                good += w;
                s.passed += 1;
            }
            Outcome::Fail => s.failed += 1,
            Outcome::NotRun => s.not_run += 1,
        }
        unverified |= res.unverifies;
    }
    if total == 0 {
        return s;
    }
    let value = f64::from(good) / f64::from(total);
    s.score = Some(value);
    if unverified {
        s.state = "unverified".into();
    } else {
        s.state = "scored".into();
        s.band = Some(if value >= t.good {
            Band::Good
        } else if value >= t.warning {
            Band::Warning
        } else {
            Band::Failing
        });
    }
    let mut bad: Vec<&(&Rule, &Result)> = pairs
        .iter()
        .filter(|(_, x)| x.outcome != Outcome::Pass)
        .collect();
    bad.sort_by_key(|(r, x)| {
        (
            x.outcome != Outcome::Fail,
            std::cmp::Reverse(r.severity),
            r.asset.clone(),
        )
    });
    s.worst = bad
        .into_iter()
        .take(5)
        .map(|(r, x)| Worst {
            asset: r.asset.clone(),
            check: r.check.clone(),
            severity: r.severity,
            result: (*x).clone(),
        })
        .collect();
    s
}

/// Rules and results, with what an asset's score is built from.
pub struct View<'a> {
    pub rules: &'a [Rule],
    pub results: HashMap<&'a str, &'a Result>,
}

impl<'a> View<'a> {
    pub fn new(rules: &'a [Rule], results: &'a [Result]) -> Self {
        Self {
            rules,
            results: results.iter().map(|r| (r.rule.as_str(), r)).collect(),
        }
    }

    /// The rules an asset is scored on: its own, and for a table also its columns'.
    pub fn of(&self, qualified_name: &str) -> Vec<(&'a Rule, &'a Result)> {
        let prefix = format!("{qualified_name}.");
        self.rules
            .iter()
            .filter(|r| {
                r.asset == qualified_name
                    || r.asset
                        .strip_prefix(&prefix)
                        .is_some_and(|c| !c.contains('.'))
            })
            .filter_map(|r| self.results.get(r.id.as_str()).map(|x| (r, *x)))
            .collect()
    }

    pub fn score_of(&self, qualified_name: &str, t: Thresholds) -> Score {
        score(&self.of(qualified_name), t)
    }
}

/// One run of a table, for the trend: how many of its tests passed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: String,
    pub run_id: String,
    pub passed: usize,
    pub tests: usize,
}

/// The trend of a table's tests, oldest first, over its last `last` runs of the layer they test: how many passed on
/// each. `rules` are one table's dbt tests (one `table` and `layer`); anything else gives no trend.
pub fn trend(rules: &[&Rule], runs: &[RunFact], last: usize) -> Vec<Point> {
    let tests: Vec<&&Rule> = rules.iter().filter(|r| r.test.is_some()).collect();
    let keys: std::collections::BTreeSet<(&str, &str)> = tests
        .iter()
        .map(|r| (r.table.as_str(), r.layer.as_str()))
        .collect();
    let [(table, layer)] = keys.into_iter().collect::<Vec<_>>()[..] else {
        return vec![];
    };
    let mut mine: Vec<&RunFact> = runs
        .iter()
        .filter(|r| r.table == table && r.layer == layer)
        .collect();
    mine.sort_by(|a, b| a.at.cmp(&b.at));
    let start = mine.len().saturating_sub(last);
    mine[start..]
        .iter()
        .map(|run| Point {
            at: run.at.clone(),
            run_id: run.run_id.clone(),
            passed: tests
                .iter()
                .filter(|r| test_result(r, Some(run)).outcome == Outcome::Pass)
                .count(),
            tests: tests.len(),
        })
        .collect()
}

/// An asset page's quality facet: the score, every rule with its last result (failed first), and the trend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facet {
    pub score: Score,
    pub thresholds: Thresholds,
    pub rules: Vec<RuleResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trend: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleResult {
    pub rule: Rule,
    pub result: Result,
}

/// The facet for an asset; `None` when no rule checks it or its columns.
pub fn facet(
    view: &View<'_>,
    runs: &[RunFact],
    qualified_name: &str,
    t: Thresholds,
) -> Option<Facet> {
    let pairs = view.of(qualified_name);
    if pairs.is_empty() {
        return None;
    }
    let score = score(&pairs, t);
    let mut rules: Vec<RuleResult> = pairs
        .iter()
        .map(|(r, x)| RuleResult {
            rule: (*r).clone(),
            result: (*x).clone(),
        })
        .collect();
    rules.sort_by_key(|x| {
        (
            x.result.outcome != Outcome::Fail,
            x.result.outcome != Outcome::NotRun,
            std::cmp::Reverse(x.rule.severity),
            x.rule.asset.clone(),
        )
    });
    let mine: Vec<&Rule> = pairs.iter().map(|(r, _)| *r).collect();
    let trend = trend(&mine, runs, 10);
    Some(Facet {
        score,
        thresholds: t,
        rules,
        trend,
    })
}
