//! The policy compiler (RFC 0318 §5, P6.17): approved policies over labelled tables become grants, and [`resolve`]
//! is the one rule an enforcement point applies — deny by default for labelled columns, the kindest named mask, rows
//! any grant admits.

use ekos_govern::assets::build;
use ekos_govern::compile::{compile, resolve};
use ekos_govern::labels::{Placed, State};
use ekos_govern::policies::{Act, Policy, Spec};
use ekos_govern::products::Product;
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;
use std::collections::HashMap;

fn table(name: &str, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, ObjectKind::Table);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn label(node: &str, label: &str, state: State) -> Placed {
    Placed {
        node: node.into(),
        label: label.into(),
        level: "confidential".into(),
        state,
        origin: "own".into(),
        basis: "review".into(),
        path: vec![],
        decided: None,
    }
}

fn approved(spec: serde_json::Value) -> Policy {
    let s: Spec = serde_json::from_value(spec).unwrap();
    let mut p = Policy::from_spec(s, "ann").unwrap();
    p.approval = Some(Act {
        by: "lee".into(),
        at: "2026-12-24T10:00:00Z".into(),
        digest: p.digest(),
        reason: String::new(),
    });
    p
}

const T: &str = "crm_db/app.customer";

fn catalog() -> (ekos_govern::assets::Index, Vec<Placed>, Vec<Product>) {
    let objects = vec![
        table(
            "customer",
            json!({"origin": "live", "database": "crm_db", "owner": "app", "columns": ["id", "email", "phone", "org_id"]}),
        ),
        table(
            "orders",
            json!({"origin": "live", "database": "crm_db", "owner": "app", "columns": ["id", "amount"]}),
        ),
    ];
    let idx = build(&objects, &[], None, &|_| None);
    let labels = vec![
        label(&format!("{T}.email"), "personal-data", State::Applied),
        label(&format!("{T}.phone"), "personal-data", State::Confirmed),
        label(&format!("{T}.org_id"), "personal-data", State::Downgraded),
    ];
    let product: Product = serde_json::from_value(json!({
        "name": "crm", "tables": [T, "crm_db/app.orders"],
    }))
    .unwrap();
    (idx, labels, vec![product])
}

#[test]
fn labelled_columns_are_masked_for_everyone_until_a_grant_names_them() {
    let (idx, labels, products) = catalog();
    let c = compile(&[], &labels, &idx, &products, &HashMap::new(), "2026-12-24");
    assert_eq!(
        c.labelled[T].keys().collect::<Vec<_>>(),
        ["email", "phone"],
        "a downgraded label is no label"
    );
    let r = resolve(&c.labelled, &c.grants, "bi", T);
    assert_eq!(r.masks["email"], "null");
    assert_eq!(r.masks["phone"], "null");
    assert!(r.row_filter.is_none() && r.policies.is_empty());
    assert!(resolve(&c.labelled, &c.grants, "bi", "crm_db/app.orders").is_open());
}

#[test]
fn a_grant_gives_its_group_the_kindest_mask_it_names_and_its_rows() {
    let (idx, labels, products) = catalog();
    let policies = vec![
        approved(
            json!({"policy": "analysts-crm", "on": {"product": "crm"}, "grant": ["read"],
                        "to": {"group": "analysts"}, "row_filter": "org_id IN (11, 12)",
                        "mask": {"personal-data": "hash"}}),
        ),
        approved(
            json!({"policy": "analysts-phone", "on": {"asset": T}, "grant": ["read"],
                        "to": {"group": "analysts"}, "row_filter": "org_id = 13",
                        "mask": {"phone": "partial"}}),
        ),
        approved(
            json!({"policy": "stewards", "on": {"label": "personal-data"}, "grant": ["read"],
                        "to": {"group": "stewards"}, "mask": {"personal-data": "none"}}),
        ),
    ];
    let c = compile(
        &policies,
        &labels,
        &idx,
        &products,
        &HashMap::new(),
        "2026-12-24",
    );
    assert_eq!(c.grants.len(), 3, "{:?}", c.skipped);
    let a = resolve(&c.labelled, &c.grants, "analysts", T);
    assert_eq!(a.masks["email"], "hash");
    assert_eq!(
        a.masks["phone"], "partial",
        "the kindest named: the column's own partial over the label's hash"
    );
    assert_eq!(
        a.row_filter.as_deref(),
        Some("(org_id IN (11, 12)) OR (org_id = 13)")
    );
    assert_eq!(a.policies, ["analysts-crm", "analysts-phone"]);
    let s = resolve(&c.labelled, &c.grants, "stewards", T);
    assert!(
        s.masks.is_empty() && s.row_filter.is_none(),
        "`none` shows the column"
    );
    // The product's other table: rows filtered, nothing labelled.
    let o = resolve(&c.labelled, &c.grants, "analysts", "crm_db/app.orders");
    assert_eq!(o.row_filter.as_deref(), Some("(org_id IN (11, 12))"));
    assert!(o.masks.is_empty());
    // Someone else still sees the masks.
    assert_eq!(
        resolve(&c.labelled, &c.grants, "bi", T).masks["email"],
        "null"
    );
}

#[test]
fn only_approved_unexpired_grants_to_groups_compile() {
    let (idx, labels, products) = catalog();
    let mut draft = approved(
        json!({"policy": "draft", "on": {"product": "crm"}, "grant": ["read"],
                                    "to": {"group": "g"}}),
    );
    draft.approval = None;
    let expired = approved(
        json!({"policy": "old", "on": {"product": "crm"}, "grant": ["read"],
                                  "to": {"group": "g"}, "expires": "2026-12-01"}),
    );
    let person = approved(
        json!({"policy": "one", "on": {"product": "crm"}, "grant": ["read"],
                                 "to": {"person": "ann@x"}}),
    );
    let nowhere = approved(
        json!({"policy": "none", "on": {"product": "missing"}, "grant": ["read"],
                                  "to": {"group": "g"}}),
    );
    let c = compile(
        &[draft, expired, person, nowhere],
        &labels,
        &idx,
        &products,
        &HashMap::new(),
        "2026-12-24",
    );
    assert!(c.grants.is_empty());
    let why: Vec<&str> = c.skipped.iter().map(String::as_str).collect();
    assert!(why.iter().any(|s| s.starts_with("draft: draft")), "{why:?}");
    assert!(why.iter().any(|s| s.starts_with("old: expired")), "{why:?}");
    assert!(why.iter().any(|s| s.contains("a person")), "{why:?}");
    assert!(
        why.iter().any(|s| s.contains("reaches no table")),
        "{why:?}"
    );
}
