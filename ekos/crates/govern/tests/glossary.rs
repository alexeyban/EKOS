//! The glossary (RFC 0316 §2): approval bound to what it approved, drafts from business meanings, links, impact.

use ekos_govern::assets::build;
use ekos_govern::glossary::{
    Approval, Link, Status, Term, deciders, history, impact, latest, proposals, since_approval,
    terms_of,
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

#[test]
fn what_changed_since_approval_is_read_against_the_approved_version() {
    let mut t = term();
    let draft = t.clone();
    assert_eq!(
        since_approval(std::slice::from_ref(&draft), &t),
        None,
        "never approved"
    );
    t.approval = Some(Approval {
        by: "ann".into(),
        at: "2026-12-22T10:00:00Z".into(),
        digest: t.digest(),
    });
    let approved = t.clone();
    assert_eq!(
        since_approval(&[draft.clone(), approved.clone()], &t),
        None,
        "still as approved"
    );
    // An owner change is not bound by the approval; a definition and a link are.
    t.owner = Some("bob".into());
    t.definition = "A customer with the flag Y".into();
    t.links.push(Link {
        asset: "script/postgres/customer.c_vip".into(),
        how: "person".into(),
    });
    let changes = since_approval(&[draft, approved, t.clone()], &t).expect("approved once");
    let fields: Vec<&str> = changes.iter().map(|c| c.field).collect();
    assert_eq!(fields, ["definition", "links"]);
    assert_eq!(changes[0].approved, json!("A customer flagged Y"));
    assert_eq!(changes[1].now.as_array().map(Vec::len), Some(2));
    // The approved version is not in the history: nothing to compare with, never a guess.
    assert_eq!(since_approval(&[t.clone()], &t), None);
}

#[test]
fn a_term_is_decided_by_its_owner_and_its_domains_owners() {
    let t = term();
    assert_eq!(deciders(&t, &["lee".into(), "ann".into()]), ["ann", "lee"]);
    let mut nobody = term();
    nobody.owner = None;
    assert!(deciders(&nobody, &[]).is_empty());
}
