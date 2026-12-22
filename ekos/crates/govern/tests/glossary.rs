//! The glossary (RFC 0316 §2): approval bound to what it approved, drafts from business meanings, links, impact.

use ekos_govern::assets::build;
use ekos_govern::glossary::{
    Approval, Link, Status, Term, history, impact, latest, proposals, terms_of,
};
use ekos_kir::{KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::json;

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn term() -> Term {
    Term {
        domain: "Marketing".into(),
        name: "Preferred customer".into(),
        definition: "A customer flagged Y".into(),
        synonyms: vec!["VIP".into()],
        parent: None,
        owner: Some("ann".into()),
        links: vec![Link {
            asset: "script/postgres/customer.c_flag".into(),
            how: "concept".into(),
        }],
        source: "person".into(),
        approval: None,
        deprecated: None,
        changed_by: "sam".into(),
    }
}

#[test]
fn an_approval_holds_for_what_it_approved() {
    let mut t = term();
    assert_eq!(t.status(), Status::Draft);
    t.approval = Some(Approval {
        by: "ann".into(),
        at: "2026-12-22T00:00:00Z".into(),
        digest: t.digest(),
    });
    assert_eq!(t.status(), Status::Approved);
    t.owner = Some("bob".into());
    t.source = "import".into();
    assert_eq!(
        t.status(),
        Status::Approved,
        "the owner and the source are not what is approved"
    );
    t.definition = "A customer flagged Y in the CRM".into();
    assert_eq!(t.status(), Status::Changed);
    t.deprecated = Some(Approval {
        by: "ann".into(),
        at: "2026-12-23T00:00:00Z".into(),
        digest: String::new(),
    });
    assert_eq!(t.status(), Status::Deprecated);
}

#[test]
fn versions_are_history_and_the_newest_is_the_term() {
    let mut t = term();
    let v1 = t.to_object();
    t.definition = "second".into();
    let mut v2 = t.to_object();
    v2.created_at = v1.created_at + chrono::Duration::seconds(5);
    assert_eq!(v1.id, v2.id, "one id per domain and name");
    assert_eq!(latest(&[v2.clone(), v1.clone()])[0].definition, "second");
    let h = history(&[v2, v1.clone()], &v1.id);
    assert_eq!(
        h.iter()
            .map(|(_, t)| t.definition.as_str())
            .collect::<Vec<_>>(),
        ["A customer flagged Y", "second"]
    );
}

#[test]
fn a_business_meaning_is_a_draft_linked_to_the_columns_its_rule_reads() {
    let customer = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dialect": "postgres", "columns": ["c_id", "c_flag"] }),
    );
    let concept = obj(
        "PreferredCustomers",
        ObjectKind::BusinessConcept,
        json!({ "definition": "customer.c_flag IN ('Y')", "predicates": ["customer.c_flag IN ('Y')", "x = 'a.b'"], "tables": ["customer"], "status": "hypothesis" }),
    );
    let idx = build(std::slice::from_ref(&customer), &[], None, &|_| None);
    let p = proposals(&[customer, concept], &idx, &[], None);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].definition, "customer.c_flag IN ('Y')");
    assert_eq!(
        p[0].links,
        [Link {
            asset: "script/postgres/customer.c_flag".into(),
            how: "concept".into()
        }],
        "a.b inside quotes is no column"
    );
    assert_eq!(p[0].status, "hypothesis");
    assert!(p[0].existing.is_none());
}

#[test]
fn a_column_carries_its_tables_terms_and_impact_follows_lineage() {
    let customer = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dialect": "postgres", "columns": ["c_id", "c_flag"] }),
    );
    let view = obj(
        "v_vip",
        ObjectKind::Custom("View".into()),
        json!({ "dialect": "postgres" }),
    );
    let mart = obj(
        "gold__vip_sales",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/gold/gold__vip_sales.sql" }),
    );
    let rels = vec![
        KirRelationship::new(RelationshipKind::DependsOn, view.id, customer.id),
        KirRelationship::new(RelationshipKind::DependsOn, mart.id, view.id),
    ];
    let idx = build(&[customer.clone(), view, mart], &rels, None, &|_| None);
    let mut t = term();
    t.links = vec![Link {
        asset: "script/postgres/customer".into(),
        how: "person".into(),
    }];
    let terms = vec![t.clone()];
    assert_eq!(
        terms_of(&terms, &idx, "script/postgres/customer.c_flag").len(),
        1,
        "a column carries its table's terms"
    );
    let rels_of = |id: &ekos_kir::KirId| {
        rels.iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let hit = impact(&idx, &t, &rels_of, 3);
    assert_eq!(hit["view"], ["script/postgres/v_vip"]);
    assert_eq!(
        hit["table"],
        ["lakehouse/gold/gold__vip_sales", "script/postgres/customer"]
    );
    let near = impact(&idx, &t, &rels_of, 1);
    assert!(
        !near
            .get("table")
            .is_some_and(|v| v.iter().any(|q| q.contains("gold"))),
        "depth limits the walk"
    );
}
