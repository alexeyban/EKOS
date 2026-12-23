//! Estate health (RFC 0318 §7): every count is the length of its list, every item carries the action that clears
//! it, and a decision a person makes takes the item off its list.

use ekos_govern::assets::build;
use ekos_govern::domains::{Domain, Rule, assign};
use ekos_govern::glossary::Term;
use ekos_govern::health::{Inputs, List, UNASSIGNED, compute};
use ekos_govern::labels::{Decision, Evidence, bronze_edges, compute as labels};
use ekos_govern::quality::Score;
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn estate() -> Vec<KirObject> {
    vec![
        obj(
            "customer",
            ObjectKind::Table,
            json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": [{"name": "id", "comment": "the key"}, {"name": "email"}] }),
        ),
        obj(
            "invoice",
            ObjectKind::Table,
            json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": ["id"] }),
        ),
        obj(
            "customer",
            ObjectKind::Table,
            json!({ "dbt_kind": "source", "dbt_source": "bronze_app" }),
        ),
    ]
}

fn sales(owners: &[&str]) -> Domain {
    Domain {
        name: "Sales".into(),
        description: String::new(),
        owners: owners.iter().map(ToString::to_string).collect(),
        stewards: vec![],
        rules: vec![Rule::parse("name:customer").unwrap()],
        confirmation: None,
        changed_by: "sam".into(),
    }
}

fn draft(name: &str, domain: &str) -> Term {
    Term {
        domain: domain.into(),
        name: name.into(),
        definition: String::new(),
        synonyms: vec![],
        parent: None,
        owner: None,
        links: vec![],
        source: "person".into(),
        approval: None,
        deprecated: None,
        changed_by: "sam".into(),
    }
}

fn no_rules() -> Score {
    Score {
        rules: 0,
        passed: 0,
        failed: 0,
        not_run: 0,
        score: None,
        state: "no_rules".into(),
        band: None,
        worst: vec![],
    }
}

fn email() -> Evidence {
    Evidence {
        table: "customer".into(),
        column: "email".into(),
        label: "email".into(),
        basis: "column_name".into(),
        decision: None,
    }
}

#[test]
fn every_count_is_its_list_and_every_item_says_what_clears_it() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let domains = vec![sales(&[])];
    let places = assign(&idx, &domains);
    let mut descriptions = BTreeMap::new();
    for a in &idx.assets {
        if a.qualified_name.ends_with("customer.id") {
            descriptions.insert(a.qualified_name.clone(), "the key".to_string());
        }
    }
    let view = labels(&idx, &[email()], &bronze_edges(&idx), &[]);
    let bronze = idx
        .assets
        .iter()
        .find(|a| {
            a.layer == ekos_govern::assets::Layer::Bronze
                && a.asset_type == ekos_govern::AssetType::Table
        })
        .expect("a bronze table");
    let scores = HashMap::from([(bronze.qualified_name.clone(), no_rules())]);
    let terms = vec![draft("Customer", "Sales"), draft("Invoice", "Nowhere")];
    let h = compute(&Inputs {
        index: &idx,
        places: &places,
        domains: &domains,
        descriptions: &descriptions,
        terms: &terms,
        labels: &view,
        scores: &scores,
    });

    for d in &h.domains {
        for l in List::ALL {
            assert_eq!(
                d.counts[l.word()],
                h.list(l, Some(&d.domain)).len(),
                "{} {}",
                d.domain,
                l.word()
            );
        }
    }
    let sales = h.domains.iter().find(|d| d.domain == "Sales").unwrap();
    // The customer tables are in Sales, which has no owner; invoice is in no domain.
    assert!(sales.assets >= 2 && sales.owned == 0);
    let unowned = h.list(List::Unowned, Some("Sales"));
    assert!(unowned.iter().all(|i| i.action.kind == "assign_owner" && i.action.domain.as_deref() == Some("Sales")));
    let elsewhere = h.list(List::Unowned, Some("unassigned"));
    assert!(
        elsewhere
            .iter()
            .any(|i| i.subject.contains("invoice") && i.action.kind == "assign_domain")
    );
    // Columns: customer.id is described where the comment is; email is not.
    assert!(
        h.list(List::Undescribed, None)
            .iter()
            .any(|i| i.subject.ends_with("customer.email"))
    );
    assert!(
        !h.list(List::Undescribed, None)
            .iter()
            .any(|i| i.subject == descriptions.keys().next().unwrap().as_str())
    );
    // The bronze copy has no rule.
    assert_eq!(h.list(List::NoRules, None).len(), 1);
    // A term in a domain the catalog does not have is unassigned.
    assert_eq!(h.list(List::DraftTerms, Some("Sales")).len(), 1);
    assert_eq!(h.list(List::DraftTerms, Some(UNASSIGNED)).len(), 1);
    // The e-mail label applied on its own table waits for a person.
    let waiting = h.list(List::UnconfirmedLabels, None);
    assert!(
        !waiting.is_empty()
            && waiting
                .iter()
                .all(|i| i.action.kind == "confirm_label" && i.asset.is_some())
    );
}

#[test]
fn a_decision_takes_the_item_off_its_list() {
    let objects = estate();
    let idx = build(&objects, &[], None, &|_| None);
    let edges = bronze_edges(&idx);
    let domains = vec![sales(&["ann"])];
    let places = assign(&idx, &domains);
    let empty = BTreeMap::new();
    let scores = HashMap::new();
    let before = labels(&idx, &[email()], &edges, &[]);
    let node = before
        .labels
        .iter()
        .find(|p| p.origin == "own")
        .map(|p| p.node.clone())
        .expect("an own label");
    let inputs = |v| Inputs {
        index: &idx,
        places: &places,
        domains: &domains,
        descriptions: &empty,
        terms: &[],
        labels: v,
        scores: &scores,
    };
    let h = compute(&inputs(&before));
    assert!(
        h.list(List::UnconfirmedLabels, None)
            .iter()
            .any(|i| i.subject == node)
    );
    // With an owner, Sales's assets are owned; only invoice (no domain) is unowned.
    assert!(h.list(List::Unowned, Some("Sales")).is_empty());

    let confirmed = Decision {
        node: node.clone(),
        label: "email".into(),
        state: "confirmed".into(),
        reason: String::new(),
        by: "ann".into(),
        at: "2026-12-23T00:00:00Z".into(),
    };
    let after = labels(&idx, &[email()], &edges, &[confirmed]);
    let h = compute(&inputs(&after));
    assert!(
        !h.list(List::UnconfirmedLabels, None)
            .iter()
            .any(|i| i.subject == node)
    );
    let sales = h.domains.iter().find(|d| d.domain == "Sales").unwrap();
    assert!(sales.labels_confirmed >= 1);
}
