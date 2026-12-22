//! The asset index and an asset's page over a small, hand-made estate: a live table and its script twin, bronze,
//! silver and gold, a view, a routine, a mart, code that reads and code that does not, and a deleted table.

use ekos_govern::assets::{AssetType, Layer, asset_id, build};
use ekos_govern::facets::{PageInput, page};
use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

fn custom(k: &str) -> ObjectKind {
    ObjectKind::Custom(k.into())
}

struct Estate {
    objects: Vec<KirObject>,
    rels: Vec<KirRelationship>,
    current: HashSet<KirId>,
    gone: KirId,
}

fn estate() -> Estate {
    let cols = json!([{ "name": "id", "data_type": "INT" }, { "name": "email", "data_type": "VARCHAR", "comment": "Contact address" }]);
    let live = obj(
        "customer",
        ObjectKind::Table,
        json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": cols, "num_rows": 1200, "description": "People who buy" }),
    );
    let script = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dialect": "postgres", "columns": ["id", "email"] }),
    );
    let bronze = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "source", "dbt_source": "bronze_app", "dbt_project": "pipeline:dbt" }),
    );
    let silver = obj(
        "app__customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/silver/app/app__customer.sql", "dbt_project": "pipeline:dbt", "columns": ["id", "email"] }),
    );
    let gold = obj(
        "gold__sales",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/gold/gold__sales.sql", "dbt_project": "pipeline:dbt" }),
    );
    let view = obj(
        "v_active",
        custom("View"),
        json!({ "origin": "live", "database": "crm_db", "owner": "app" }),
    );
    let proc_ = obj(
        "close_month",
        custom("Procedure"),
        json!({ "dialect": "postgres" }),
    );
    let mart = obj("sales", custom("LakehouseMart"), json!({}));
    let catalog = obj(
        "crm_db/app",
        custom("PostgresCatalog"),
        json!({ "origin": "live", "database": "crm_db" }),
    );
    let reader = obj("CustomerService", custom("JavaType"), json!({}));
    let idle = obj("StringUtil", custom("JavaType"), json!({}));
    let deleted = obj(
        "old_table",
        ObjectKind::Table,
        json!({ "dialect": "postgres" }),
    );
    let rels = vec![
        KirRelationship::new(RelationshipKind::DependsOn, silver.id, bronze.id),
        KirRelationship::new(RelationshipKind::DependsOn, gold.id, silver.id),
        KirRelationship::new(
            RelationshipKind::Custom("ReadsFrom".into()),
            reader.id,
            live.id,
        ),
        KirRelationship::new(
            RelationshipKind::Custom("FeedsInto".into()),
            live.id,
            bronze.id,
        ),
    ];
    let mut current: HashSet<KirId> = [
        &live, &script, &bronze, &silver, &gold, &view, &proc_, &catalog, &reader, &idle,
    ]
    .iter()
    .map(|o| o.id)
    .collect();
    // A mart is a lakehouse fact, never in a compile: kept without being current.
    assert!(!current.contains(&mart.id));
    current.remove(&deleted.id);
    let gone = deleted.id;
    // An older version of the live table, with another name: the newest wins.
    let mut older = live.clone();
    older.name = "customer_old".into();
    older.created_at = live.created_at - chrono_like();
    Estate {
        objects: vec![
            older, live, script, bronze, silver, gold, view, proc_, mart, catalog, reader, idle,
            deleted,
        ],
        rels,
        current,
        gone,
    }
}

fn chrono_like() -> chrono::Duration {
    chrono::Duration::seconds(60)
}

#[test]
fn every_kind_of_asset_gets_its_qualified_name() {
    let e = estate();
    let idx = build(&e.objects, &e.rels, Some(&e.current), &|_| None);
    let names: BTreeMap<&str, (AssetType, &Layer)> = idx
        .assets
        .iter()
        .map(|a| (a.qualified_name.as_str(), (a.asset_type, &a.layer)))
        .collect();
    for (qn, t) in [
        ("crm_db/app.customer", AssetType::Table),
        ("crm_db/app.customer.email", AssetType::Column),
        ("script/postgres/customer", AssetType::Table),
        ("lakehouse/bronze/bronze_app.customer", AssetType::Table),
        ("lakehouse/silver/app__customer", AssetType::Table),
        ("lakehouse/gold/gold__sales", AssetType::Table),
        ("crm_db/app.v_active", AssetType::View),
        ("script/postgres/close_month", AssetType::Routine),
        ("mart/sales", AssetType::Mart),
        ("code/java/CustomerService", AssetType::Code),
        ("crm_db", AssetType::System),
        ("lakehouse", AssetType::System),
    ] {
        assert_eq!(
            names.get(qn).map(|x| x.0),
            Some(t),
            "{qn} in {:?}",
            names.keys().collect::<Vec<_>>()
        );
    }
    assert_eq!(names["crm_db/app.customer"].1, &Layer::Source);
    assert!(
        !names.contains_key("code/java/StringUtil"),
        "code that touches no data is no asset"
    );
    assert!(
        !names.keys().any(|k| k.contains("old_table")),
        "a deleted table is history, not an asset"
    );
    assert!(
        !names.keys().any(|k| k.contains("customer_old")),
        "the newest version of an object is used"
    );
    let _ = e.gone;
}

#[test]
fn ids_depend_on_the_qualified_name_only() {
    let e = estate();
    let a = build(&e.objects, &e.rels, Some(&e.current), &|_| None);
    // A recompile gives every object a new version; the assets keep their ids.
    let again: Vec<KirObject> = e
        .objects
        .iter()
        .cloned()
        .map(|mut o| {
            o.created_at += chrono_like();
            o
        })
        .collect();
    let b = build(&again, &e.rels, Some(&e.current), &|_| None);
    let ids = |i: &ekos_govern::Index| {
        i.assets
            .iter()
            .map(|x| (x.qualified_name.clone(), x.id))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(ids(&a), ids(&b));
    let t = a.by_qualified_name("crm_db/app.customer").unwrap();
    assert_eq!(t.id, asset_id(AssetType::Table, "crm_db/app.customer"));
    assert_ne!(
        t.id,
        asset_id(AssetType::View, "crm_db/app.customer"),
        "the type is part of the id"
    );
    assert_eq!(a.get(&t.id).unwrap().qualified_name, "crm_db/app.customer");
}

#[test]
fn a_page_has_lineage_review_and_says_what_is_not_built_yet() {
    let e = estate();
    let idx = build(&e.objects, &e.rels, Some(&e.current), &|_| None);
    let latest: HashMap<KirId, &KirObject> = e
        .objects
        .iter()
        .filter(|o| o.name != "customer_old")
        .map(|o| (o.id, o))
        .collect();
    let name_of = |id: &KirId| latest.get(id).map(|o| (o.name.clone(), o.kind.to_string()));
    let rels_of = |a: &ekos_govern::Asset| -> Vec<KirRelationship> {
        e.rels
            .iter()
            .filter(|r| {
                r.from == a.object
                    || r.to == a.object
                    || a.also.contains(&r.from)
                    || a.also.contains(&r.to)
            })
            .cloned()
            .collect()
    };
    let review = json!({
        "statuses": [{ "subject": "pii", "items": 2, "decided": 1, "signoff": { "state": "stale", "signed_by": "Ann", "signed_at": "2026-12-01T00:00:00Z" } },
                     { "subject": "scope", "items": 9, "decided": 0, "signoff": { "state": "none" } }],
        "items": { "pii": [{ "id": "column:customer.email", "facts": { "class": "email", "basis": "column_name" }, "proposed": null, "decision": "confirmed" }],
                   "scope": [{ "id": "table:customer", "facts": { "class": "business" }, "proposed": "in", "decision": null }] }
    });

    let live = idx.by_qualified_name("crm_db/app.customer").unwrap();
    let p = page(
        &idx,
        live,
        PageInput {
            object: latest.get(&live.object).copied(),
            rels: &rels_of(live),
            name_of: &name_of,
            review: Some(&review),
            elsewhere: vec![],
            domain: None,
            terms: vec![],
            labels: vec![],
            quality: None,
        },
    );
    assert_eq!(p.description[0].source, "source comment");
    assert_eq!(p.about["num_rows"], json!(1200));
    assert_eq!(p.columns.len(), 2);
    assert_eq!(p.columns[1].description.as_deref(), Some("Contact address"));
    assert_eq!(p.columns[1].review[0].subject, "pii");
    assert_eq!(p.review[0].subject, "scope");
    let subjects: Vec<&str> = p.approvals.iter().map(|s| s.subject.as_str()).collect();
    assert_eq!(subjects, ["pii", "scope"]);
    assert_eq!(p.approvals[0].state, "stale");
    assert_eq!(
        p.lineage
            .downstream
            .iter()
            .map(|n| (n.name.as_str(), n.via))
            .collect::<Vec<_>>(),
        [
            ("code/java/CustomerService", "read_by"),
            ("lakehouse/bronze/bronze_app.customer", "feeds_into"),
        ]
    );
    assert!(p.not_yet.iter().any(|n| n.starts_with("policies")));
    assert!(p.domain.is_none());
    let same: Vec<String> = ekos_govern::facets::same_name(&idx, live)
        .into_iter()
        .map(|n| n.name)
        .collect();
    assert_eq!(
        same,
        [
            "lakehouse/bronze/bronze_app.customer",
            "script/postgres/customer"
        ]
    );

    // The review describes the source model: a lakehouse copy of the table does not carry it.
    let silver = idx
        .by_qualified_name("lakehouse/silver/app__customer")
        .unwrap();
    let s = page(
        &idx,
        silver,
        PageInput {
            object: latest.get(&silver.object).copied(),
            rels: &rels_of(silver),
            name_of: &name_of,
            review: Some(&review),
            elsewhere: vec![],
            domain: None,
            terms: vec![],
            labels: vec![],
            quality: None,
        },
    );
    assert!(s.review.is_empty() && s.approvals.is_empty());
    assert_eq!(
        s.lineage.upstream[0].name,
        "lakehouse/bronze/bronze_app.customer"
    );
    assert_eq!(s.lineage.downstream[0].name, "lakehouse/gold/gold__sales");

    // A column's page.
    let c = idx.by_qualified_name("crm_db/app.customer.email").unwrap();
    let cp = page(
        &idx,
        c,
        PageInput {
            object: latest.get(&c.object).copied(),
            rels: &rels_of(c),
            name_of: &name_of,
            review: Some(&review),
            elsewhere: vec![],
            domain: None,
            terms: vec![],
            labels: vec![],
            quality: None,
        },
    );
    assert_eq!(cp.description[0].text, "Contact address");
    assert_eq!(cp.review[0].facts["class"], "email");
}

#[test]
fn the_kinds_ekos_govern_writes_are_registered_and_keyed() {
    for k in ekos_govern::KINDS {
        let row = ekos_kir::custom_kinds::REGISTRY
            .iter()
            .find(|r| r.name == *k);
        assert!(
            row.is_some_and(|r| r.structurally_keyed),
            "{k}: a keyed registry row"
        );
    }
}

#[test]
fn a_shared_name_keeps_every_object_and_triggers_belong_to_their_table() {
    let a = obj(
        "t",
        ObjectKind::Table,
        json!({ "dialect": "mysql", "columns": ["id"] }),
    );
    let b = obj(
        "t",
        ObjectKind::Table,
        json!({ "dialect": "mysql", "columns": ["id"] }),
    );
    let t1 = obj(
        "touch_modtime",
        custom("Trigger"),
        json!({ "language": "mysql", "table": "orders" }),
    );
    let t2 = obj(
        "touch_modtime",
        custom("Trigger"),
        json!({ "language": "mysql", "table": "lines" }),
    );
    let m1 = obj(
        "__construct",
        custom("PhpSymbol"),
        json!({ "owner": "Invoice" }),
    );
    let m2 = obj(
        "__construct",
        custom("PhpSymbol"),
        json!({ "owner": "Order" }),
    );
    let rels = vec![
        KirRelationship::new(RelationshipKind::Custom("ReadsFrom".into()), m1.id, a.id),
        KirRelationship::new(RelationshipKind::Custom("WritesTo".into()), m2.id, a.id),
    ];
    let in_a_pdf = obj(
        "Guide.pdf: table 1",
        ObjectKind::Table,
        json!({ "page": null, "rows": [["a"]] }),
    );
    let idx = build(
        &[a.clone(), b.clone(), t1, t2, m1, m2, in_a_pdf],
        &rels,
        None,
        &|_| None,
    );
    assert!(
        !idx.assets.iter().any(|x| x.name.contains("Guide.pdf")),
        "a table inside a document is no data asset"
    );
    assert!(
        idx.by_qualified_name("code/php/Invoice::__construct")
            .is_some(),
        "a method is named with its class"
    );
    assert!(
        idx.by_qualified_name("code/php/Order::__construct")
            .is_some()
    );
    let t = idx.by_qualified_name("script/mysql/t").unwrap();
    assert_eq!(
        t.also.len(),
        1,
        "the second declaration is kept on the asset"
    );
    assert_eq!(idx.main_of(&b.id).unwrap().qualified_name, "script/mysql/t");
    assert_eq!(idx.duplicates["Table"], 1);
    assert!(
        idx.by_qualified_name("script/mysql/orders.touch_modtime")
            .is_some()
    );
    assert!(
        idx.by_qualified_name("script/mysql/lines.touch_modtime")
            .is_some()
    );
    // Read back from a cache: the lookups are rebuilt.
    let again = ekos_govern::Index::from_parts(
        serde_json::from_value(serde_json::to_value(&idx.assets).unwrap()).unwrap(),
        idx.duplicates.clone(),
    );
    assert_eq!(again.main_of(&b.id).unwrap().id, t.id);
}

/// Found on Dolibarr (P6.8): gold-duckdb declares the silver models as a dbt source (`silver_doli_dolibarr`). Those
/// are the silver tables, not 440 more bronze ones.
#[test]
fn a_source_that_names_a_model_is_that_model() {
    let mut model = KirObject::new("dolibarr__llx_societe", ObjectKind::Table);
    model.properties.insert("dbt_kind".into(), json!("model"));
    model.properties.insert(
        "source_path".into(),
        json!("models/silver/dolibarr__llx_societe.sql"),
    );
    let mut read_by_gold = KirObject::new("dolibarr__llx_societe", ObjectKind::Table);
    read_by_gold
        .properties
        .insert("dbt_kind".into(), json!("source"));
    read_by_gold
        .properties
        .insert("dbt_source".into(), json!("silver_doli_dolibarr"));
    read_by_gold
        .properties
        .insert("dbt_project".into(), json!("pipeline:gold-duckdb"));
    let mut bronze = KirObject::new("llx_societe", ObjectKind::Table);
    bronze.properties.insert("dbt_kind".into(), json!("source"));
    bronze
        .properties
        .insert("dbt_source".into(), json!("doli_dolibarr"));
    // Whatever order they are read in, the model is the asset's object and the gold project's source only `also`
    // (found on Dolibarr: a silver page showed gold-duckdb's declaration, without columns).
    for order in [
        vec![model.clone(), read_by_gold.clone(), bronze.clone()],
        vec![read_by_gold.clone(), bronze.clone(), model.clone()],
    ] {
        let idx = build(&order, &[], None, &|_| None);
        let silver = idx
            .by_qualified_name("lakehouse/silver/dolibarr__llx_societe")
            .unwrap();
        assert_eq!(silver.object, model.id);
        assert_eq!(silver.also, [read_by_gold.id]);
    }
    let objects = vec![model.clone(), read_by_gold.clone(), bronze];
    let idx = build(&objects, &[], None, &|_| None);
    let tables: Vec<&str> = idx
        .assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Table)
        .map(|a| a.qualified_name.as_str())
        .collect();
    assert_eq!(tables.len(), 2, "{tables:?}");
    let silver = idx
        .by_qualified_name("lakehouse/silver/dolibarr__llx_societe")
        .unwrap();
    assert_eq!(silver.layer, Layer::Silver);
    assert!(
        silver.object == read_by_gold.id || silver.also.contains(&read_by_gold.id),
        "the gold project's source is kept on the model's asset"
    );
    assert!(
        idx.by_qualified_name("lakehouse/bronze/silver_doli_dolibarr.dolibarr__llx_societe")
            .is_none()
    );
}
