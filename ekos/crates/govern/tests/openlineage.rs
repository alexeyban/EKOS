//! OpenLineage in (RFC 0317 §5): only names and counts arrive (a planted value is dropped and named), datasets match
//! the asset they name or become external assets, a run's events merge onto one record, and an imported edge is a
//! proposal on the lineage page — one that runs against a compiled edge is reported, never applied.

use ekos_govern::assets::{Index, Layer, build};
use ekos_govern::lineage::{Direction, Overlays, columns, tables};
use ekos_govern::openlineage::{Imported, Run, import, latest, match_dataset, parse};
use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::{Value, json};

fn obj(name: &str, kind: ObjectKind, props: Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

/// A live table, its bronze copy and a silver model reading it (compiled: silver depends on bronze).
fn estate() -> (Vec<KirObject>, Vec<KirRelationship>) {
    let source = obj(
        "customer",
        ObjectKind::Table,
        json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": ["id", "email"] }),
    );
    let bronze = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "source", "dbt_source": "bronze_app" }),
    );
    let silver = obj(
        "app__customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/silver/app__customer.sql" }),
    );
    let rels = vec![KirRelationship::new(
        RelationshipKind::DependsOn,
        silver.id,
        bronze.id,
    )];
    (vec![source, bronze, silver], rels)
}

/// A Spark job's COMPLETE event: reads the source table, writes the silver model, with every kind of facet —
/// including a planted sample of rows and a quality facet's minimum and maximum, which carry values.
fn event(event_type: &str, time: &str) -> Value {
    json!({
        "eventType": event_type,
        "eventTime": time,
        "producer": "https://github.com/OpenLineage/OpenLineage/tree/1.20.0/integration/spark",
        "schemaURL": "https://openlineage.io/spec/2-0-2/OpenLineage.json#/$defs/RunEvent",
        "run": { "runId": "0193f1c2-aaaa-7bbb-8ccc-000000000001", "facets": { "spark_properties": { "x": "y" } } },
        "job": { "namespace": "spark", "name": "load_customers", "facets": { "sql": { "query": "SELECT * FROM t WHERE email = 'SECRET-ROW-42'" } } },
        "inputs": [{
            "namespace": "postgres://db.internal:5432",
            "name": "crm.app.customer",
            "facets": { "schema": { "fields": [ { "name": "id", "type": "int" }, { "name": "email", "type": "text" } ] } },
            "inputFacets": { "dataQualityMetrics": {
                "rowCount": 1200, "bytes": 51200,
                "columnMetrics": { "email": { "nullCount": 3, "distinctCount": 1190, "min": "a@b", "max": "SECRET-ROW-42", "quantiles": { "0.5": 7 } } }
            } }
        }, {
            "namespace": "kafka://broker:9092",
            "name": "orders",
            "facets": { "sampleRows": { "rows": [ { "email": "SECRET-ROW-42" } ] } }
        }],
        "outputs": [{
            "namespace": "iceberg://lake/warehouse",
            "name": "lake.silver.app__customer",
            "facets": { "columnLineage": { "fields": { "email": { "inputFields": [
                { "namespace": "postgres://db.internal:5432", "name": "crm.app.customer", "field": "email" }
            ], "transformationDescription": "lower(email) where email <> 'SECRET-ROW-42'" } } } },
            "outputFacets": { "outputStatistics": { "rowCount": 1197, "size": 40000 } }
        }]
    })
}

fn index() -> (Index, Vec<KirRelationship>) {
    let (objects, rels) = estate();
    (build(&objects, &rels, None, &|_| None), rels)
}

#[test]
fn only_names_and_counts_arrive_and_each_dropped_facet_is_named() {
    let e = parse(&event("COMPLETE", "2026-12-23T10:00:00Z")).unwrap();
    let text = serde_json::to_string(&Run::default().with(e.clone())).unwrap();
    assert!(
        !text.contains("SECRET-ROW-42"),
        "a value reached the record: {text}"
    );
    let input = &e.inputs[0];
    assert_eq!(input.counts["rowCount"], 1200);
    assert_eq!(input.counts["email.nullCount"], 3);
    assert_eq!(input.counts["email.distinctCount"], 1190);
    assert!(!input.counts.contains_key("email.max"));
    assert_eq!(input.fields.len(), 2);
    assert_eq!(e.outputs[0].counts["rowCount"], 1197);
    assert_eq!(e.outputs[0].column_lineage["email"][0].field, "email");
    for dropped in [
        "job.sql",
        "run.spark_properties",
        "inputs.postgres://db.internal:5432/crm.app.customer.inputFacets.dataQualityMetrics.email.max",
        "inputs.postgres://db.internal:5432/crm.app.customer.inputFacets.dataQualityMetrics.email.min",
        "inputs.postgres://db.internal:5432/crm.app.customer.inputFacets.dataQualityMetrics.email.quantiles",
        "inputs.kafka://broker:9092/orders.facets.sampleRows",
        "outputs.iceberg://lake/warehouse/lake.silver.app__customer.columnLineage.email.transformations",
    ] {
        assert!(
            e.dropped.contains(dropped),
            "{dropped} not in {:?}",
            e.dropped
        );
    }
    // A dataset event, or one without the fields a run event needs, is refused.
    assert!(parse(&json!({ "eventTime": "t", "producer": "p", "dataset": {} })).is_err());
    let mut no_job = event("START", "t");
    no_job["job"] = json!({});
    assert!(parse(&no_job).is_err());
}

#[test]
fn a_dataset_is_the_one_asset_it_names_or_an_external_one() {
    let (idx, _) = index();
    let qn = |ns: &str, name: &str| match_dataset(&idx, ns, name).map(|a| a.qualified_name.clone());
    assert_eq!(
        qn("postgres://db:5432", "crm.app.customer").as_deref(),
        Some("crm_db/app.customer")
    );
    assert_eq!(
        qn("iceberg://lake/wh", "bronze_app.customer").as_deref(),
        Some("lakehouse/bronze/bronze_app.customer")
    );
    assert_eq!(
        qn("trino://host:8080", "iceberg.silver.APP__CUSTOMER").as_deref(),
        Some("lakehouse/silver/app__customer")
    );
    assert_eq!(
        qn("postgres://db:5432", "customer"),
        None,
        "a database dataset needs its schema"
    );
    assert_eq!(qn("kafka://broker", "orders"), None);
    assert_eq!(
        qn("mysql://db:3306", "app.customer").as_deref(),
        Some("crm_db/app.customer"),
        "the schema decides, not the engine"
    );

    let runs =
        vec![Run::default().with(parse(&event("COMPLETE", "2026-12-23T10:00:00Z")).unwrap())];
    let imp = import(&idx, &runs);
    assert_eq!(imp.externals.len(), 1);
    assert_eq!(
        imp.externals[0].qualified_name,
        "openlineage/kafka://broker:9092/orders"
    );
    assert_eq!(imp.externals[0].layer, Layer::External);
    assert!(imp.tables.contains_key(&(
        "crm_db/app.customer".into(),
        "lakehouse/silver/app__customer".into()
    )));
    assert!(imp.columns.contains_key(&(
        "crm_db/app.customer.email".into(),
        "lakehouse/silver/app__customer.email".into()
    )));
}

#[test]
fn a_runs_events_merge_onto_one_record_and_a_repeated_post_changes_nothing() {
    let start = parse(&event("START", "2026-12-23T09:59:00Z")).unwrap();
    let complete = parse(&event("COMPLETE", "2026-12-23T10:00:00Z")).unwrap();
    let run = Run::default().with(start.clone()).with(complete.clone());
    assert_eq!(run.state(), "COMPLETE");
    assert_eq!(run.events.len(), 2);
    assert_eq!(
        run.clone().with(complete),
        run,
        "the same event twice is one event"
    );
    // Out of order: the newest by time decides the state.
    let late = Run::default()
        .with(parse(&event("COMPLETE", "2026-12-23T10:00:00Z")).unwrap())
        .with(start);
    assert_eq!(late.state(), "COMPLETE");
    let o = run.to_object();
    assert_eq!(o.id, Run::id("spark", "load_customers", &run.run_id));
    assert_eq!(latest(&[o]), vec![run]);
}

#[test]
fn imported_edges_are_proposals_and_one_against_a_compiled_edge_is_reported() {
    let (idx, rels) = index();
    let rels_of = |id: &KirId| -> Vec<KirRelationship> {
        rels.iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let none = |_: &str| Vec::new();
    let unrated = |_: &str| None;
    let ov = Overlays {
        labels: &none,
        quality: &unrated,
    };
    let mut imp: Imported = import(
        &idx,
        &[Run::default().with(parse(&event("COMPLETE", "2026-12-23T10:00:00Z")).unwrap())],
    );
    // Another tool also says silver feeds bronze: the reverse of what EKOS compiled.
    imp.tables
        .entry((
            "lakehouse/silver/app__customer".into(),
            "lakehouse/bronze/bronze_app.customer".into(),
        ))
        .or_default()
        .insert("other run".into());
    let mut idx2 = idx.assets.clone();
    idx2.extend(imp.externals.clone());
    let idx = Index::from_parts(idx2, Default::default());
    let silver = idx
        .by_qualified_name("lakehouse/silver/app__customer")
        .unwrap();
    let g = tables(&idx, silver, Direction::Up, 2, &rels_of, &ov, &imp);
    let edge = |from: &str| {
        g.edges
            .iter()
            .find(|e| e.from == from && e.to == "lakehouse/silver/app__customer")
            .cloned()
    };
    let compiled = edge("lakehouse/bronze/bronze_app.customer").expect("the compiled edge stays");
    assert_eq!(compiled.origin, "compiled");
    let imported = edge("crm_db/app.customer").expect("the imported edge is shown");
    assert_eq!((imported.via, imported.origin), ("openlineage", "imported"));
    assert!(imported.evidence[0].contains("load_customers"));
    assert!(
        g.nodes
            .iter()
            .any(|n| n.name == "openlineage/kafka://broker:9092/orders"),
        "an external dataset is a node"
    );

    let down = tables(
        &idx,
        idx.by_qualified_name("lakehouse/bronze/bronze_app.customer")
            .unwrap(),
        Direction::Both,
        1,
        &rels_of,
        &ov,
        &imp,
    );
    assert_eq!(down.contradictions.len(), 1);
    assert_eq!(
        down.contradictions[0].from,
        "lakehouse/silver/app__customer"
    );
    assert!(
        down.edges
            .iter()
            .any(|e| e.origin == "compiled" && e.to == "lakehouse/silver/app__customer"),
        "never an overwrite"
    );

    let cols = columns(
        &idx,
        silver,
        Direction::Up,
        2,
        &Default::default(),
        &ov,
        &imp,
    );
    assert!(
        cols.edges
            .iter()
            .any(|e| e.from == "crm_db/app.customer.email" && e.origin == "imported")
    );
}

#[test]
fn two_candidates_are_no_match() {
    let (mut objects, rels) = estate();
    objects.push(obj(
        "customer",
        ObjectKind::Table,
        json!({ "origin": "live", "database": "erp_db", "owner": "app", "columns": ["id"] }),
    ));
    let idx = build(&objects, &rels, None, &|_| None);
    assert!(
        match_dataset(&idx, "postgres://db:5432", "app.customer").is_none(),
        "two databases hold app.customer: never a guess"
    );
}
