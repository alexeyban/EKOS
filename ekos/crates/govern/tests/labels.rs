//! Labels (RFC 0316 §4): applied before anyone confirms, stopped only with a recorded reason, propagated along
//! lineage. The property test: over random lineage graphs, a label never disappears downstream without a reason.

use ekos_govern::assets::build;
use ekos_govern::labels::{
    Decision, Edges, Evidence, State, bronze_edges, compute, lineage_edges, of_asset,
};
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

/// A source table with an e-mail column, its script twin, its bronze copy, a silver model and a gold mart.
fn estate() -> Vec<KirObject> {
    vec![
        obj(
            "customer",
            ObjectKind::Table,
            json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": ["id", "email", "name"] }),
        ),
        obj(
            "customer",
            ObjectKind::Table,
            json!({ "dialect": "mysql", "columns": ["id", "email", "name"] }),
        ),
        obj(
            "customer",
            ObjectKind::Table,
            json!({ "dbt_kind": "source", "dbt_source": "bronze_app" }),
        ),
        obj(
            "app__customer",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/silver/app__customer.sql", "column_lineage": { "email": ["customer", "email"], "name": ["customer", "name"] } }),
        ),
        obj(
            "gold__contacts",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/gold/gold__contacts.sql", "column_lineage": { "contact": ["app__customer", "email"] } }),
        ),
    ]
}

fn edges_of(objects: &[KirObject]) -> (ekos_govern::Index, Edges) {
    let idx = build(objects, &[], None, &|_| None);
    let mut edges = bronze_edges(&idx);
    let refs: Vec<&KirObject> = objects.iter().collect();
    for (k, v) in lineage_edges(&idx, &refs) {
        edges.entry(k).or_default().extend(v);
    }
    (idx, edges)
}

fn email(decision: Option<serde_json::Value>) -> Evidence {
    Evidence {
        table: "customer".into(),
        column: "email".into(),
        label: "email".into(),
        basis: "column_name".into(),
        decision,
    }
}

#[test]
fn a_proposal_is_applied_at_once_and_follows_the_data_to_gold() {
    let objects = estate();
    let (idx, edges) = edges_of(&objects);
    let v = compute(&idx, &[email(None)], &edges, &[]);
    let nodes: BTreeMap<&str, (&State, &str)> = v
        .labels
        .iter()
        .map(|p| (p.node.as_str(), (&p.state, p.origin.as_str())))
        .collect();
    assert_eq!(
        nodes["crm_db/app.customer.email"],
        (&State::Applied, "own"),
        "applied before anyone confirms"
    );
    assert_eq!(nodes["script/mysql/customer.email"].1, "own");
    assert_eq!(
        nodes["lakehouse/bronze/bronze_app.customer.email"].1,
        "propagated"
    );
    assert_eq!(
        nodes["lakehouse/silver/app__customer.email"].1,
        "propagated"
    );
    let gold = v
        .labels
        .iter()
        .find(|p| p.node == "lakehouse/gold/gold__contacts.contact")
        .expect("a renamed column keeps the label");
    assert_eq!(
        gold.path.first().map(String::as_str),
        Some("crm_db/app.customer.email")
    );
    assert!(
        !nodes.contains_key("lakehouse/silver/app__customer.name"),
        "only the labelled column"
    );
    // A table's page lists its labelled columns.
    assert_eq!(
        of_asset(&v, &idx, "lakehouse/silver/app__customer").len(),
        1
    );
}

#[test]
fn the_review_decides_and_a_mask_is_the_recorded_exception() {
    let objects = estate();
    let (idx, edges) = edges_of(&objects);
    let rejected = compute(
        &idx,
        &[email(Some(json!({ "pii": "reject" })))],
        &edges,
        &[],
    );
    assert!(
        rejected
            .labels
            .iter()
            .all(|p| p.origin == "own" && p.state == State::Downgraded),
        "a rejection stops it at the source"
    );
    assert!(!rejected.exceptions.is_empty());

    let masked = compute(
        &idx,
        &[email(Some(json!({ "pii": "confirm", "mask": "hash" })))],
        &edges,
        &[],
    );
    let silver = masked
        .labels
        .iter()
        .find(|p| p.node == "lakehouse/silver/app__customer.email")
        .unwrap();
    assert_eq!(
        silver.state,
        State::Applied,
        "the label stays on the masked column"
    );
    assert!(
        masked
            .exceptions
            .iter()
            .any(|e| e.node == silver.node && e.reason.contains("hash"))
    );
    assert!(
        !masked
            .labels
            .iter()
            .any(|p| p.node.starts_with("lakehouse/gold/")),
        "past the mask it does not go on"
    );
    assert_eq!(
        masked
            .labels
            .iter()
            .find(|p| p.node == "crm_db/app.customer.email")
            .unwrap()
            .state,
        State::Confirmed
    );
}

#[test]
fn a_persons_downgrade_downstream_is_kept_with_its_reason() {
    let objects = estate();
    let (idx, edges) = edges_of(&objects);
    let d = Decision {
        node: "lakehouse/silver/app__customer.email".into(),
        label: "email".into(),
        state: "downgraded".into(),
        reason: "hashed in the view the mart reads".into(),
        by: "ann".into(),
        at: "2026-12-22".into(),
    };
    let v = compute(&idx, &[email(None)], &edges, &[d]);
    let p = v
        .labels
        .iter()
        .find(|p| p.node == "lakehouse/silver/app__customer.email")
        .unwrap();
    assert_eq!(p.state, State::Downgraded);
    assert!(p.decided.as_deref().unwrap().contains("ann"));
    assert!(v.exceptions.iter().any(|e| e.reason.contains("hashed")));
    assert!(
        !v.labels
            .iter()
            .any(|p| p.node.starts_with("lakehouse/gold/"))
    );
}

#[test]
fn over_random_graphs_a_label_never_disappears_without_a_reason() {
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n.max(1)
    };
    let idx = build(&[], &[], None, &|_| None);
    for _ in 0..300 {
        // Nodes n0..nk in topological order; random forward edges; a random set of downgrades.
        let k = 3 + next(25) as usize;
        let mut edges = Edges::new();
        for i in 1..k {
            for _ in 0..1 + next(2) {
                let from = next(i as u64) as usize;
                edges
                    .entry(format!("x/n{from}.c"))
                    .or_default()
                    .insert(format!("x/n{i}.c"));
            }
        }
        let mut decisions = Vec::new();
        for i in 1..k {
            if next(6) == 0 {
                decisions.push(Decision {
                    node: format!("x/n{i}.c"),
                    label: "email".into(),
                    state: "downgraded".into(),
                    reason: "test".into(),
                    by: "p".into(),
                    at: "t".into(),
                });
            }
        }
        // Evidence lands on source tables by name; here the source is placed by hand: seed n0 as labelled through a
        // single-node view, then check propagation over `edges` directly.
        let v = compute_from(&idx, &edges, &decisions);
        let labelled: BTreeSet<&str> = v.labels.iter().map(|p| p.node.as_str()).collect();
        let stopped: BTreeSet<&str> = v.exceptions.iter().map(|e| e.node.as_str()).collect();
        for (from, tos) in &edges {
            if labelled.contains(from.as_str()) && !stopped.contains(from.as_str()) {
                for to in tos {
                    assert!(
                        labelled.contains(to.as_str()),
                        "{from} → {to}: the label disappeared without a reason"
                    );
                }
            }
        }
    }
}

/// Propagation from `x/n0.c` over `edges`: the same walk `compute` makes after placing evidence.
fn compute_from(
    idx: &ekos_govern::Index,
    edges: &Edges,
    decisions: &[Decision],
) -> ekos_govern::labels::View {
    let mut with_root = edges.clone();
    // A synthetic source column whose only edge is to n0: evidence for it is placed by `seeded`.
    with_root
        .entry("x/root.c".into())
        .or_default()
        .insert("x/n0.c".into());
    ekos_govern::labels::propagate(idx, &with_root, decisions, "x/root.c", "email")
}

#[test]
fn every_pii_class_of_the_review_has_a_label() {
    use ekos_common::pii::PiiClass::*;
    for c in [
        Email,
        Phone,
        NationalId,
        PaymentCard,
        BankAccount,
        PersonName,
        PostalAddress,
        DateOfBirth,
        IpAddress,
        Credential,
        Unspecified,
    ] {
        let name = serde_json::to_value(c)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            ekos_govern::labels::def(&name).is_some(),
            "{name}: a review class with no label would be dropped"
        );
    }
}
