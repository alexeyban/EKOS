//! Data products (RFC 0318 §4): drafted only from an approved specification, contents from the compiled gold model,
//! the approvals read from the lakehouse's facts, and publication bound to the product's digest.

use ekos_govern::assets::build;
use ekos_govern::products::{Product, Publication, Status, latest, proposals};
use ekos_kir::{KirObject, ObjectKind};
use serde_json::json;

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn custom(name: &str, kind: &str, props: serde_json::Value) -> KirObject {
    obj(name, ObjectKind::Custom(kind.into()), props)
}

const DIGEST: &str = "2de4c9f661e7e95f4eee99b2fb6de071c9590beb8db29ac5b5bd9700e1151828";

/// A gold mart as Dolibarr has it: the model, its specification document, the mart fact and both approvals.
fn estate(merged_from: &str) -> Vec<KirObject> {
    vec![
        obj(
            "gold__purchases_by_supplier_month",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/gold/gold__purchases_by_supplier_month.sql",
                    "columns": [{ "name": "month" }, { "name": "supplier" }, { "name": "spend" }, { "name": "invoices" }] }),
        ),
        obj(
            "dolibarr__llx_facture_fourn",
            ObjectKind::Table,
            json!({ "dbt_kind": "model", "source_path": "models/silver/dolibarr__llx_facture_fourn.sql" }),
        ),
        custom(
            "marts/purchases_by_supplier_month.md",
            "Document",
            json!({ "excerpt": "Purchase spend (net of tax) per month and supplier, from validated supplier invoices.",
                    "front_matter": { "mart": "purchases_by_supplier_month", "grain": ["month", "supplier"] } }),
        ),
        custom(
            "gold mart purchases_by_supplier_month",
            "LakehouseMart",
            json!({ "mart": "purchases_by_supplier_month", "status": "proposed" }),
        ),
        custom(
            "mart requirement purchases_by_supplier_month",
            "LakehouseApproval",
            json!({ "subject": "mart requirement", "mart": "purchases_by_supplier_month", "by": "ann", "at": "2026-12-18T01:49:00Z",
                    "digest": DIGEST, "needs": ["llx_facture_fourn", "dolibarr.llx_societe"] }),
        ),
        custom(
            "gold mart purchases_by_supplier_month merged",
            "LakehouseApproval",
            json!({ "subject": "gold mart", "mart": "purchases_by_supplier_month", "by": "bob", "at": "2026-12-18T01:53:46Z",
                    "requirement_digest": merged_from }),
        ),
    ]
}

fn draft(objects: &[KirObject]) -> Vec<Product> {
    let idx = build(objects, &[], None, &|_| None);
    let refs: Vec<&KirObject> = objects.iter().collect();
    proposals(&idx, &refs)
}

#[test]
fn a_draft_comes_from_the_approved_specification_and_the_compiled_model() {
    let p = draft(&estate(DIGEST)).pop().unwrap();
    assert_eq!(p.name, "purchases_by_supplier_month");
    assert_eq!(
        p.purpose,
        "Purchase spend (net of tax) per month and supplier, from validated supplier invoices."
    );
    assert_eq!(
        p.tables,
        ["lakehouse/gold/gold__purchases_by_supplier_month"]
    );
    let roles: Vec<(&str, &str)> = p
        .contents
        .iter()
        .map(|c| (c.asset.rsplit('.').next().unwrap(), c.role.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            ("month", "dimension"),
            ("supplier", "dimension"),
            ("invoices", "measure"),
            ("spend", "measure")
        ]
    );
    // A silver table the catalog knows is named by its asset (the approval writes the bare source name); one it does
    // not know stays as written.
    assert_eq!(
        p.reads,
        [
            "dolibarr.llx_societe",
            "lakehouse/silver/dolibarr__llx_facture_fourn"
        ]
    );
    let s = p.spec.as_ref().unwrap();
    assert_eq!(
        (
            s.approved_by.as_str(),
            s.merged_by.as_deref(),
            s.model_matches_spec
        ),
        ("ann", Some("bob"), true)
    );
    assert_eq!(s.path, "marts/purchases_by_supplier_month.md");
    // Nothing is invented: no owner, no access, no terms, never published by a draft.
    assert_eq!(
        (p.owner.as_deref(), p.access.as_str(), p.status()),
        (None, "", Status::Draft)
    );
    assert_eq!(
        p.missing_for_publication(),
        ["an owner", "how to get access"]
    );
}

#[test]
fn no_approved_specification_no_product() {
    let mut objects = estate(DIGEST);
    objects.retain(|o| {
        o.properties
            .get("subject")
            .and_then(serde_json::Value::as_str)
            != Some("mart requirement")
    });
    assert!(
        draft(&objects).is_empty(),
        "a mart that was never approved is no product"
    );
}

#[test]
fn a_model_merged_from_another_specification_blocks_publication() {
    let p = draft(&estate("0000")).pop().unwrap();
    assert!(!p.spec.as_ref().unwrap().model_matches_spec);
    assert!(
        p.missing_for_publication()
            .contains(&"a merged model built from the approved specification")
    );
    // No merge at all: the same.
    let mut objects = estate(DIGEST);
    objects.retain(|o| {
        o.properties
            .get("subject")
            .and_then(serde_json::Value::as_str)
            != Some("gold mart")
    });
    assert!(
        !draft(&objects)
            .pop()
            .unwrap()
            .spec
            .unwrap()
            .model_matches_spec
    );
}

#[test]
fn publication_is_bound_to_what_consumers_rely_on() {
    let mut p = draft(&estate(DIGEST)).pop().unwrap();
    p.owner = Some("ann".into());
    p.access = "Ask the finance data owner; read access to the gold schema.".into();
    assert!(p.missing_for_publication().is_empty());
    p.publication = Some(Publication {
        by: "ann".into(),
        at: "2026-12-22T10:00:00Z".into(),
        digest: p.digest(),
    });
    assert_eq!(p.status(), Status::Published);
    // Who wrote the version does not change what was published; what it says does.
    p.changed_by = "carol".into();
    assert_eq!(p.status(), Status::Published);
    for edit in [
        |p: &mut Product| p.purpose.push_str(" Net of credit notes."),
        |p: &mut Product| p.contents.pop().map(|_| ()).unwrap_or(()),
        |p: &mut Product| p.access = "Open to everyone.".into(),
        |p: &mut Product| p.owner = Some("dave".into()),
        |p: &mut Product| p.spec.as_mut().unwrap().digest = "other".into(),
    ] {
        let mut q = p.clone();
        edit(&mut q);
        assert_eq!(q.status(), Status::Changed);
    }
}

#[test]
fn a_product_round_trips_through_the_ledger_and_the_newest_version_wins() {
    let mut p = draft(&estate(DIGEST)).pop().unwrap();
    let first = p.to_object();
    assert_eq!(first.id, Product::id("purchases_by_supplier_month"));
    assert_eq!(Product::from_object(&first).unwrap(), p);
    p.owner = Some("ann".into());
    let mut second = p.to_object();
    second.created_at = first.created_at + chrono::Duration::seconds(1);
    let got = latest(&[second, first]);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].owner.as_deref(), Some("ann"));
}
