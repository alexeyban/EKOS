//! Domains (RFC 0315 §4): rules, assignment, confirmation bound to a digest, suggestions from structure.

use ekos_govern::assets::build;
use ekos_govern::domains::{
    Confirmation, Domain, Rule, State, assign, coverage, glob, latest, suggest,
};
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;

fn table(name: &str, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, ObjectKind::Table);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn estate() -> Vec<KirObject> {
    let live = |n: &str| {
        table(
            n,
            json!({ "origin": "live", "database": "erp", "owner": "app", "columns": ["id", "amount"] }),
        )
    };
    vec![
        live("c_invoice"),
        live("c_invoiceline"),
        live("c_order"),
        live("m_product"),
        live("ad_table"),
    ]
}

fn domain(name: &str, rules: &[&str]) -> Domain {
    Domain {
        name: name.into(),
        description: String::new(),
        owners: vec!["ann".into()],
        stewards: vec![],
        rules: rules.iter().map(|r| Rule::parse(r).unwrap()).collect(),
        confirmation: None,
        changed_by: "admin".into(),
    }
}

#[test]
fn globs_and_rules() {
    assert!(glob("c_invoice*", "c_invoiceline"));
    assert!(glob("c_?nvoice", "c_invoice"));
    assert!(!glob("c_invoice", "c_invoiceline"));
    assert!(Rule::parse("price:*").is_err());
    assert!(Rule::parse("name:").is_err());
    assert_eq!(Rule::parse("layer:source").unwrap().text(), "layer:source");
}

#[test]
fn every_asset_is_in_one_domain_or_unassigned_and_the_most_specific_rule_wins() {
    let idx = build(&estate(), &[], None, &|_| None);
    let domains = vec![
        domain("Finance", &["name:c_invoice*"]),
        domain("Sales", &["name:c_*"]),
    ];
    let places = assign(&idx, &domains);
    let place = |qn: &str| places.get(&idx.by_qualified_name(qn).unwrap().id).cloned();
    let inv = place("erp/app.c_invoice").unwrap();
    assert_eq!(
        (inv.domain.as_str(), inv.also_matched.as_slice()),
        ("Finance", ["Sales".to_string()].as_slice())
    );
    assert_eq!(place("erp/app.c_order").unwrap().domain, "Sales");
    assert_eq!(
        place("erp/app.c_invoice.amount").unwrap().domain,
        "Finance",
        "a column is where its table is"
    );
    assert!(place("erp/app.m_product").is_none());
    let c = coverage(&idx, &places);
    assert_eq!(c.per_domain["Finance"], (2, 2));
    assert_eq!(c.unassigned, 2, "m_product and ad_table");
}

#[test]
fn a_confirmation_holds_only_for_the_rules_and_owners_it_was_given_for() {
    let mut d = domain("Finance", &["name:c_invoice*"]);
    assert_eq!(d.state(), State::Proposed);
    d.confirmation = Some(Confirmation {
        by: "ann".into(),
        at: "2026-12-22T00:00:00Z".into(),
        digest: d.digest(),
    });
    assert_eq!(d.state(), State::Confirmed);
    d.rules.push(Rule::parse("name:c_payment*").unwrap());
    assert_eq!(
        d.state(),
        State::Stale,
        "a new rule needs a new confirmation"
    );
    // Rule order does not change the digest.
    let mut e = domain("Finance", &["name:b", "name:a"]);
    let f = domain("Finance", &["name:a", "name:b"]);
    e.description = "other words".into();
    assert_eq!(
        e.digest(),
        f.digest(),
        "the description is not what is confirmed"
    );
}

#[test]
fn a_domain_round_trips_through_the_ledger_and_the_newest_version_wins() {
    let mut d = domain("Finance", &["name:c_invoice*"]);
    let first = d.to_object();
    d.stewards.push("bob".into());
    let mut second = d.to_object();
    second.created_at = first.created_at + chrono::Duration::seconds(5);
    assert_eq!(first.id, second.id, "one id per domain name");
    let got = latest(&[second, first]);
    assert_eq!(got, vec![d]);
}

#[test]
fn suggestions_come_from_modules_and_name_prefixes() {
    let mut objects: Vec<KirObject> = [
        "llx_facture",
        "llx_facturedet",
        "llx_societe",
        "llx_product",
        "llx_product_price",
        "llx_productx",
        "llx_user",
        "\"shop\".\"llx_user\"",
    ]
    .iter()
    .map(|n| table(n, json!({ "dialect": "mysql" })))
    .collect();
    let mut model = KirObject::new("llx_facture", ObjectKind::Custom("ModelTable".into()));
    model.properties = [
        ("table_name".to_string(), json!("llx_facture")),
        (
            "source_path".to_string(),
            json!("compta/facture/class/facture.class.php"),
        ),
    ]
    .into_iter()
    .collect();
    objects.push(model);
    let idx = build(&objects, &[], None, &|_| None);
    let s = suggest(&idx, &objects);
    let compta = s
        .iter()
        .find(|x| x.name == "compta")
        .expect("a module proposal");
    assert_eq!(
        (compta.method, compta.rules.as_slice()),
        ("module", ["name:llx_facture".to_string()].as_slice())
    );
    // `llx_` covers every table: the second segment groups them.
    let product = s
        .iter()
        .find(|x| x.name == "product")
        .expect("a prefix proposal");
    assert_eq!((product.method, product.assets), ("name_prefix", 2));
    assert_eq!(
        product.rules,
        ["name:llx_product", "name:llx_product_*"],
        "the segment exactly: llx_productx is not product"
    );
    assert!(
        !s.iter()
            .any(|x| x.method == "name_prefix" && x.name == "facture"),
        "a table a module took is not proposed again by prefix"
    );
    assert_eq!(s.iter().filter(|x| x.name == "compta").count(), 1);
}
