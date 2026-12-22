//! Quality (RFC 0318 §2–3): rules are the checks the pipeline runs, results come from its facts, and a score is
//! computed — a planted failure moves it, a control that did not fire makes it unverified whatever the pass rate, and
//! an asset with no rule has no score.

use ekos_govern::assets::build;
use ekos_govern::quality::{
    Band, CheckFact, DEFAULT_THRESHOLDS, Outcome, RunFact, View, facts, results, rules, trend,
};
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

/// A bronze copy, a silver model with three tested columns, a second silver model it references, a gold mart.
fn estate() -> Vec<KirObject> {
    vec![
        obj(
            "llx_societe",
            ObjectKind::Table,
            json!({ "dbt_kind": "source", "dbt_source": "doli_dolibarr" }),
        ),
        obj(
            "dolibarr__llx_societe",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/silver/dolibarr__llx_societe.sql", "columns": [
                { "name": "rowid", "dbt_tests": ["unique", "not_null"] },
                { "name": "fk_pays", "dbt_tests": ["relationships"] },
                { "name": "nom" }
            ] }),
        ),
        obj(
            "dolibarr__llx_c_country",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/silver/dolibarr__llx_c_country.sql", "columns": [
                { "name": "rowid", "dbt_tests": ["unique"] }
            ] }),
        ),
        obj(
            "gold__sales",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/gold/gold__sales.sql", "columns": [{ "name": "sales" }] }),
        ),
    ]
}

fn run(table: &str, status: &str, message: Option<&str>, at: &str) -> RunFact {
    RunFact {
        table: table.into(),
        layer: "silver".into(),
        run_id: format!("run-{at}"),
        status: status.into(),
        message: message.map(str::to_string),
        at: at.into(),
    }
}

fn recon(verdict: &str, control: Option<bool>, at: &str) -> CheckFact {
    CheckFact {
        table: "dolibarr.llx_societe".into(),
        measure: None,
        run_id: format!("r-{at}"),
        verdict: verdict.into(),
        control_fired: control,
        at: at.into(),
    }
}

const SOCIETE: &str = "lakehouse/silver/dolibarr__llx_societe";
const BRONZE: &str = "lakehouse/bronze/doli_dolibarr.llx_societe";

#[test]
fn rules_are_the_tests_and_reconciliations_the_pipeline_runs() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let checks = vec![
        recon("green", Some(true), "2026-12-18T10:00:00Z"),
        CheckFact {
            table: "gold.sales".into(),
            measure: Some("sales".into()),
            run_id: "g".into(),
            verdict: "equal".into(),
            control_fired: None,
            at: "2026-12-18T10:00:00Z".into(),
        },
    ];
    let r = rules(&idx, &refs, &checks);
    let mut got: Vec<(String, String)> = r
        .iter()
        .map(|r| (r.asset.clone(), r.check.clone()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            (BRONZE.to_string(), "reconciliation".to_string()),
            (
                "lakehouse/gold/gold__sales.sales".to_string(),
                "mart_reconciliation".to_string()
            ),
            (
                "lakehouse/silver/dolibarr__llx_c_country.rowid".to_string(),
                "unique".to_string()
            ),
            (format!("{SOCIETE}.fk_pays"), "relationships".to_string()),
            (format!("{SOCIETE}.rowid"), "not_null".to_string()),
            (format!("{SOCIETE}.rowid"), "unique".to_string()),
        ]
    );
    assert!(r.iter().all(|r| r.state == "active"));
    // Ids are stable: the same rule on the next compile.
    assert_eq!(rules(&idx, &refs, &checks), r);
}

#[test]
fn a_planted_failing_row_fails_its_rule_and_moves_score_and_band() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let checks = vec![recon("green", Some(true), "2026-12-18T10:00:00Z")];
    let r = rules(&idx, &refs, &checks);

    let clean = vec![run(
        "dolibarr.llx_societe",
        "ok",
        None,
        "2026-12-18T11:00:00Z",
    )];
    let res = results(&r, &clean, &checks);
    let v = View::new(&r, &res);
    let s = v.score_of(SOCIETE, DEFAULT_THRESHOLDS);
    assert_eq!(
        (s.rules, s.passed, s.state.as_str(), s.band),
        (3, 3, "scored", Some(Band::Good))
    );

    // A duplicate key planted in silver: the unique test fails on the next run, with dbt's count.
    let planted = vec![
        clean[0].clone(),
        run(
            "dolibarr.llx_societe",
            "failed",
            Some("unique_dolibarr__llx_societe_rowid: Got 1 result, configured to fail if != 0"),
            "2026-12-18T12:00:00Z",
        ),
    ];
    let res = results(&r, &planted, &checks);
    let v = View::new(&r, &res);
    let s = v.score_of(SOCIETE, DEFAULT_THRESHOLDS);
    assert_eq!((s.passed, s.failed), (2, 1), "the latest run decides");
    // high 3 failed of high 3 + high 3 + low 1 → 4/7.
    assert!((s.score.unwrap() - 4.0 / 7.0).abs() < 1e-9);
    assert_eq!(s.band, Some(Band::Failing));
    assert_eq!(s.worst[0].check, "unique");
    assert_eq!(s.worst[0].result.failing, Some(1));
    // The column's own score moves; its neighbour's does not.
    assert_eq!(
        v.score_of(&format!("{SOCIETE}.rowid"), DEFAULT_THRESHOLDS)
            .failed,
        1
    );
    assert_eq!(
        v.score_of(&format!("{SOCIETE}.fk_pays"), DEFAULT_THRESHOLDS)
            .failed,
        0
    );
}

#[test]
fn a_relationships_failure_belongs_to_the_model_that_declares_it() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let r = rules(&idx, &refs, &[]);
    let msg = "relationships_dolibarr__llx_societe_fk_pays__rowid__ref_dolibarr__llx_c_country_: Got 5 results, configured to warn if != 0";
    // dbt marks both models of a relationships test failed; the lakehouse writes the message on both.
    let runs = vec![
        run(
            "dolibarr.llx_societe",
            "failed",
            Some(msg),
            "2026-12-18T11:00:00Z",
        ),
        run(
            "dolibarr.llx_c_country",
            "failed",
            Some(msg),
            "2026-12-18T11:00:00Z",
        ),
    ];
    let res = results(&r, &runs, &[]);
    let v = View::new(&r, &res);
    let fk = v.score_of(&format!("{SOCIETE}.fk_pays"), DEFAULT_THRESHOLDS);
    assert_eq!((fk.failed, fk.worst[0].result.failing), (1, Some(5)));
    let country = v.score_of(
        "lakehouse/silver/dolibarr__llx_c_country",
        DEFAULT_THRESHOLDS,
    );
    assert_eq!(
        (country.passed, country.failed),
        (1, 0),
        "the referenced model's own tests passed"
    );
}

#[test]
fn a_model_that_did_not_build_has_tests_not_run_never_passed() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let r = rules(&idx, &refs, &[]);
    let runs = vec![run(
        "dolibarr.llx_societe",
        "failed",
        Some("Database Error: relation does not exist"),
        "2026-12-18T11:00:00Z",
    )];
    let res = results(&r, &runs, &[]);
    let s = View::new(&r, &res).score_of(SOCIETE, DEFAULT_THRESHOLDS);
    assert_eq!((s.passed, s.not_run, s.score), (0, 3, Some(0.0)));
    // No run at all: not run either.
    let s = View::new(&r, &results(&r, &[], &[])).score_of(SOCIETE, DEFAULT_THRESHOLDS);
    assert_eq!(s.not_run, 3);
}

#[test]
fn without_the_planted_control_the_asset_is_unverified_whatever_its_pass_rate() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    for (checks, state) in [
        (
            vec![recon("green", Some(true), "2026-12-18T10:00:00Z")],
            "scored",
        ),
        // Every tier agreed, but the control did not fire.
        (
            vec![recon("green", Some(false), "2026-12-18T10:00:00Z")],
            "unverified",
        ),
        (
            vec![recon("diverged", Some(true), "2026-12-18T10:00:00Z")],
            "unverified",
        ),
        (
            vec![
                recon("green", Some(true), "2026-12-18T10:00:00Z"),
                recon("unverified", Some(false), "2026-12-18T11:00:00Z"),
            ],
            "unverified",
        ),
        // No rows to plant in: not applicable, not a failure.
        (vec![recon("green", None, "2026-12-18T10:00:00Z")], "scored"),
    ] {
        let r = rules(&idx, &refs, &checks);
        let res = results(&r, &[], &checks);
        let s = View::new(&r, &res).score_of(BRONZE, DEFAULT_THRESHOLDS);
        assert_eq!(s.state, state, "{checks:?}");
        if state == "unverified" {
            assert_eq!(s.band, None, "an unverified number is not a grade");
        }
    }
}

#[test]
fn an_asset_with_no_rule_has_no_score() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let r = rules(&idx, &refs, &[]);
    let res = results(&r, &[], &[]);
    let s = View::new(&r, &res).score_of(&format!("{SOCIETE}.nom"), DEFAULT_THRESHOLDS);
    assert_eq!(
        (s.rules, s.score, s.state.as_str(), s.band),
        (0, None, "no_rules", None)
    );
}

#[test]
fn results_hold_counts_never_values_and_facts_are_read_from_the_ledger() {
    let mut run_fact = obj(
        "dolibarr.llx_societe silver run x",
        ObjectKind::Custom("LakehouseRun".into()),
        json!({ "table": "dolibarr.llx_societe", "layer": "silver", "run_id": "x", "status": "failed", "message": "unique_dolibarr__llx_societe_rowid: Got 2 results, configured to fail if != 0" }),
    );
    run_fact.created_at = "2026-12-18T12:00:00Z".parse().unwrap();
    let metric = obj(
        "m",
        ObjectKind::Custom("LakehouseMetric".into()),
        json!({ "table": "dolibarr.llx_societe", "metric": "reconciliation", "run_id": "y", "verdict": "green", "control_fired": true }),
    );
    let (runs, checks) = facts(&[&run_fact, &metric]);
    assert_eq!((runs.len(), checks.len()), (1, 1));
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let r = rules(&idx, &refs, &checks);
    let res = results(&r, &runs, &checks);
    let failed: Vec<_> = res.iter().filter(|x| x.outcome == Outcome::Fail).collect();
    assert_eq!(failed.len(), 1);
    // Sorted: with serde_json's `preserve_order` (on when built with the CLI) the keys come in field order.
    let mut keys: Vec<String> = serde_json::to_value(failed[0])
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        ["at", "basis", "failing", "outcome", "rule", "run_id"],
        "a result is counts and provenance only"
    );

    let t = trend(
        &r.iter()
            .filter(|r| r.table == "dolibarr.llx_societe")
            .collect::<Vec<_>>(),
        &runs,
        10,
    );
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].passed, t[0].tests), (2, 3));
}

/// Found on Dolibarr: bronze loads and silver builds of one table share its name. A bronze load that ran after the
/// silver build must not read as the silver tests passing, nor show in their trend.
#[test]
fn a_bronze_load_is_not_a_silver_test_run() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    let r = rules(&idx, &refs, &[]);
    let silver = run(
        "dolibarr.llx_societe",
        "failed",
        Some("unique_dolibarr__llx_societe_rowid: Got 1 result, configured to fail if != 0"),
        "2026-12-18T11:00:00Z",
    );
    let mut bronze = run("dolibarr.llx_societe", "ok", None, "2026-12-18T12:00:00Z");
    bronze.layer = "bronze".into();
    let runs = vec![silver, bronze];
    let res = results(&r, &runs, &[]);
    let v = View::new(&r, &res);
    assert_eq!(v.score_of(SOCIETE, DEFAULT_THRESHOLDS).failed, 1);
    let mine: Vec<_> = r
        .iter()
        .filter(|x| x.table == "dolibarr.llx_societe")
        .collect();
    let t = trend(&mine, &runs, 10);
    assert_eq!(
        t.iter().map(|p| (p.passed, p.tests)).collect::<Vec<_>>(),
        [(2, 3)],
        "one silver run, no bronze point"
    );
}
