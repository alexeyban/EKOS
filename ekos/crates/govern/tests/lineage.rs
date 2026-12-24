//! The reader's lineage (RFC 0317 §2): oriented as data moves, at table and column level, with overlays, bounded,
//! and never inventing a node for an object no asset stands for.

use ekos_govern::assets::build;
use ekos_govern::labels::{Edges, bronze_edges, lineage_edges};
use ekos_govern::lineage::{Direction, MAX_NODES, Overlays, columns, tables};
use ekos_govern::openlineage::Imported;
use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::json;

fn obj(name: &str, kind: ObjectKind, props: serde_json::Value) -> KirObject {
    let mut o = KirObject::new(name, kind);
    if let serde_json::Value::Object(m) = props {
        o.properties = m.into_iter().collect();
    }
    o
}

/// A live source table, its DDL script (which the PHP method writing it resolved to), a trigger on it, its bronze copy, a silver model and a gold mart; plus a file
/// the silver model depends on, which no asset stands for.
struct Estate {
    objects: Vec<KirObject>,
    rels: Vec<KirRelationship>,
}

fn estate() -> Estate {
    let source = obj(
        "customer",
        ObjectKind::Table,
        json!({ "origin": "live", "database": "crm_db", "owner": "app", "columns": ["id", "email"] }),
    );
    let writer = obj(
        "save",
        ObjectKind::Custom("PhpSymbol".into()),
        json!({ "qualified_name": "Customer::save", "language": "php" }),
    );
    let bronze = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "source", "dbt_source": "bronze_app" }),
    );
    let silver = obj(
        "app__customer",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/silver/app__customer.sql", "column_lineage": { "email": ["customer", "email"] } }),
    );
    let gold = obj(
        "gold__contacts",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/gold/gold__contacts.sql", "column_lineage": { "contact": ["app__customer", "email"] } }),
    );
    let file = obj("app__customer.sql", ObjectKind::File, json!({}));
    // The table's DDL script: the code's writes resolved to it, not to the live table.
    let script = obj(
        "customer",
        ObjectKind::Table,
        json!({ "dialect": "mysql", "columns": ["id", "email"] }),
    );
    let trigger = obj(
        "customer_modtime",
        ObjectKind::Custom("Trigger".into()),
        json!({ "dialect": "mysql", "table": "customer" }),
    );
    let rels = vec![
        KirRelationship::new(
            RelationshipKind::Custom("WritesTo".into()),
            writer.id,
            script.id,
        ),
        KirRelationship::new(RelationshipKind::DependsOn, trigger.id, source.id),
        KirRelationship::new(RelationshipKind::DependsOn, silver.id, bronze.id),
        KirRelationship::new(RelationshipKind::DependsOn, gold.id, silver.id),
        KirRelationship::new(RelationshipKind::DependsOn, silver.id, file.id),
    ];
    Estate {
        objects: vec![source, writer, bronze, silver, gold, file, script, trigger],
        rels,
    }
}

fn names(g: &ekos_govern::lineage::Graph) -> Vec<(String, i32)> {
    g.nodes.iter().map(|n| (n.name.clone(), n.step)).collect()
}

#[test]
fn table_lineage_runs_from_the_writer_through_every_layer_to_the_mart() {
    let e = estate();
    let idx = build(&e.objects, &e.rels, None, &|_| None);
    let rels_of = |id: &KirId| -> Vec<KirRelationship> {
        e.rels
            .iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let labels = |n: &str| {
        if n.contains("email") || n.ends_with("crm_db/app.customer") {
            vec!["email".to_string()]
        } else {
            vec![]
        }
    };
    let quality = |n: &str| (n == "lakehouse/silver/app__customer").then(|| "warning".to_string());
    let ov = Overlays {
        labels: &labels,
        quality: &quality,
    };
    let silver = idx
        .by_qualified_name("lakehouse/silver/app__customer")
        .expect("silver asset");
    let g = tables(
        &idx,
        silver,
        Direction::Both,
        5,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    let n = names(&g);
    let step = |name: &str| n.iter().find(|(x, _)| x == name).map(|(_, s)| *s);
    assert_eq!(step("lakehouse/silver/app__customer"), Some(0));
    assert_eq!(step("lakehouse/bronze/bronze_app.customer"), Some(-1));
    assert_eq!(
        step("crm_db/app.customer"),
        Some(-2),
        "bronze loads the source table as it is"
    );
    assert_eq!(
        step("code/php/Customer::save"),
        Some(-3),
        "the code writing the source hangs off its end"
    );
    assert_eq!(step("lakehouse/gold/gold__contacts"), Some(1));
    // Every edge points the way data moves.
    let edge = |from: &str, to: &str| {
        g.edges
            .iter()
            .find(|x| x.from == from && x.to == to)
            .map(|x| x.via)
    };
    assert_eq!(
        edge("code/php/Customer::save", "crm_db/app.customer"),
        Some("writes")
    );
    assert_eq!(
        edge(
            "crm_db/app.customer",
            "lakehouse/bronze/bronze_app.customer"
        ),
        Some("same_table")
    );
    assert_eq!(
        edge(
            "lakehouse/silver/app__customer",
            "lakehouse/gold/gold__contacts"
        ),
        Some("depends_on")
    );
    assert_eq!(g.outside, 1, "the file is counted, never drawn");
    assert!(
        !g.nodes.iter().any(|n| n.name.contains("customer_modtime")),
        "a trigger on the table is an attachment, not lineage"
    );
    // Matching a table across layers by name is said as such; everything else is compiled from code.
    for x in &g.edges {
        let expected = if x.via == "same_table" {
            "name"
        } else {
            "compiled"
        };
        assert_eq!(x.origin, expected, "{x:?}");
    }
    // Overlays.
    let node = |name: &str| g.nodes.iter().find(|x| x.name == name).unwrap();
    assert_eq!(
        node("lakehouse/silver/app__customer").quality.as_deref(),
        Some("warning")
    );
    assert_eq!(node("crm_db/app.customer").labels, ["email"]);
    assert!(
        !g.not_yet.is_empty(),
        "charts and open ends are named as not built"
    );

    // From the live table: the code that writes its script twin is upstream, the trigger on it is nowhere.
    let live = idx.by_qualified_name("crm_db/app.customer").unwrap();
    let from_live = tables(
        &idx,
        live,
        Direction::Both,
        2,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    let n = names(&from_live);
    assert!(
        n.contains(&("code/php/Customer::save".to_string(), -1)),
        "{n:?}"
    );
    assert!(
        n.contains(&("lakehouse/bronze/bronze_app.customer".to_string(), 1)),
        "{n:?}"
    );
    assert!(
        !n.iter().any(|(x, _)| x.contains("customer_modtime")),
        "{n:?}"
    );

    // One direction, one step.
    let up = tables(
        &idx,
        silver,
        Direction::Up,
        1,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    assert_eq!(
        names(&up),
        [
            ("lakehouse/bronze/bronze_app.customer".to_string(), -1),
            ("lakehouse/silver/app__customer".to_string(), 0)
        ]
    );
}

#[test]
fn column_lineage_follows_bronze_copies_and_dbt_column_lineage() {
    let e = estate();
    let idx = build(&e.objects, &e.rels, None, &|_| None);
    let mut edges: Edges = bronze_edges(&idx);
    let refs: Vec<&KirObject> = e.objects.iter().collect();
    for (k, v) in lineage_edges(&idx, &refs) {
        edges.entry(k).or_default().extend(v);
    }
    let none = |_: &str| vec![];
    // The silver table is rated; one gold column has its own rule.
    let unrated = |n: &str| match n {
        "lakehouse/silver/app__customer" => Some("good".to_string()),
        "lakehouse/gold/gold__contacts.contact" => Some("failing".to_string()),
        _ => None,
    };
    let ov = Overlays {
        labels: &none,
        quality: &unrated,
    };
    let email = idx
        .by_qualified_name("crm_db/app.customer.email")
        .expect("column asset");
    let g = columns(
        &idx,
        email,
        Direction::Down,
        5,
        &edges,
        &ov,
        &Imported::default(),
    );
    assert_eq!(
        names(&g),
        [
            ("crm_db/app.customer.email".to_string(), 0),
            ("lakehouse/bronze/bronze_app.customer.email".to_string(), 1),
            ("lakehouse/silver/app__customer.email".to_string(), 2),
            ("lakehouse/gold/gold__contacts.contact".to_string(), 3),
        ]
    );
    let q = |name: &str| {
        g.nodes
            .iter()
            .find(|n| n.name == name)
            .and_then(|n| n.quality.clone())
    };
    assert_eq!(
        q("lakehouse/silver/app__customer.email"),
        None,
        "a column never wears its table's band"
    );
    assert_eq!(
        q("lakehouse/gold/gold__contacts.contact").as_deref(),
        Some("failing")
    );
    let vias: Vec<&str> = g.edges.iter().map(|x| x.via).collect();
    assert!(vias.contains(&"copied") && vias.contains(&"column_lineage"));
    // From the mart back to the source: the same path, reversed steps.
    let contact = "lakehouse/gold/gold__contacts.contact";
    let gold = idx
        .by_qualified_name("lakehouse/gold/gold__contacts")
        .unwrap();
    let back = columns(
        &idx,
        gold,
        Direction::Up,
        5,
        &edges,
        &ov,
        &Imported::default(),
    );
    assert!(
        back.nodes
            .iter()
            .any(|n| n.name == "crm_db/app.customer.email" && n.step == -3)
    );
    assert!(back.nodes.iter().any(|n| n.name == contact && n.step == 0));
}

#[test]
fn a_wide_estate_stops_at_the_cap_and_says_so() {
    let hub = obj("hub", ObjectKind::Table, json!({ "dialect": "postgres" }));
    let mut objects = vec![hub.clone()];
    let mut rels = vec![];
    for i in 0..(MAX_NODES + 20) {
        let v = obj(
            &format!("v{i:04}"),
            ObjectKind::Custom("View".into()),
            json!({ "dialect": "postgres" }),
        );
        rels.push(KirRelationship::new(
            RelationshipKind::DependsOn,
            v.id,
            hub.id,
        ));
        objects.push(v);
    }
    let idx = build(&objects, &rels, None, &|_| None);
    let rels_of = |id: &KirId| -> Vec<KirRelationship> {
        rels.iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let none = |_: &str| vec![];
    let unrated = |_: &str| None;
    let ov = Overlays {
        labels: &none,
        quality: &unrated,
    };
    let g = tables(
        &idx,
        idx.by_qualified_name("script/postgres/hub").unwrap(),
        Direction::Down,
        2,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    assert!(g.truncated);
    assert_eq!(g.nodes.len(), MAX_NODES);
    assert!(
        g.edges
            .iter()
            .all(|e| g.nodes.iter().any(|n| n.name == e.to)),
        "no edge to a node left out"
    );
}

#[test]
fn a_routines_statement_counts_as_its_routine() {
    let t = obj(
        "invoice",
        ObjectKind::Table,
        json!({ "dialect": "postgres" }),
    );
    let routine = obj(
        "post_invoice",
        ObjectKind::Custom("Procedure".into()),
        json!({ "dialect": "postgres" }),
    );
    let stmt = obj(
        "post_invoice#3",
        ObjectKind::Custom("ProcedureStatement".into()),
        json!({}),
    );
    let rels = vec![
        KirRelationship::new(RelationshipKind::Contains, routine.id, stmt.id),
        KirRelationship::new(RelationshipKind::Custom("ReadsFrom".into()), stmt.id, t.id),
    ];
    let idx = build(&[t, routine, stmt], &rels, None, &|_| None);
    let rels_of = |id: &KirId| -> Vec<KirRelationship> {
        rels.iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let none = |_: &str| vec![];
    let unrated = |_: &str| None;
    let ov = Overlays {
        labels: &none,
        quality: &unrated,
    };
    let g = tables(
        &idx,
        idx.by_qualified_name("script/postgres/invoice").unwrap(),
        Direction::Down,
        2,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    assert_eq!(
        names(&g),
        [
            ("script/postgres/invoice".to_string(), 0),
            ("script/postgres/post_invoice".to_string(), 1)
        ]
    );
    assert_eq!(g.edges[0].via, "reads");
    assert_eq!(
        g.outside, 0,
        "the statement is its routine, not an object outside"
    );
}

/// RFC 0319 P7.10: a BI chart reads a gold table and feeds a dashboard, whoever published it. Both are assets in the
/// BI layer, keyed by the tool's id, downstream of the table; a removed chart is no longer an asset.
#[test]
fn charts_and_dashboards_are_downstream_of_the_tables_they_read() {
    let gold = obj(
        "gold__contacts",
        ObjectKind::Table,
        json!({ "dbt_kind": "model", "source_path": "models/gold/gold__contacts.sql" }),
    );
    let chart = obj(
        "Contacts per month",
        ObjectKind::Custom("LakehouseChart".into()),
        json!({ "tool": "superset", "bi_id": 7 }),
    );
    let dash = obj(
        "Sales overview",
        ObjectKind::Custom("LakehouseDashboard".into()),
        json!({ "tool": "superset", "bi_id": 3 }),
    );
    let gone = obj(
        "Old chart",
        ObjectKind::Custom("LakehouseChart".into()),
        json!({ "tool": "superset", "bi_id": 8, "removed": true }),
    );
    let rels = vec![
        KirRelationship::new(
            RelationshipKind::Custom("ReadsFrom".into()),
            chart.id,
            gold.id,
        ),
        KirRelationship::new(
            RelationshipKind::Custom("FeedsInto".into()),
            chart.id,
            dash.id,
        ),
        KirRelationship::new(
            RelationshipKind::Custom("ReadsFrom".into()),
            gone.id,
            gold.id,
        ),
    ];
    let objects = vec![gold, chart, dash, gone];
    // Outside the current compile, as the lakehouse writes them: still assets.
    let current = std::collections::HashSet::from([objects[0].id]);
    let idx = build(&objects, &rels, Some(&current), &|_| None);
    let c = idx
        .by_qualified_name("bi/superset/chart/7")
        .expect("chart asset");
    assert_eq!(c.name, "Contacts per month");
    assert_eq!(c.layer, ekos_govern::assets::Layer::Bi);
    assert!(idx.by_qualified_name("bi/superset/dashboard/3").is_some());
    assert!(
        idx.by_qualified_name("bi/superset/chart/8").is_none(),
        "a removed chart is no asset"
    );
    let rels_of = |id: &KirId| -> Vec<KirRelationship> {
        rels.iter()
            .filter(|r| r.from == *id || r.to == *id)
            .cloned()
            .collect()
    };
    let none = |_: &str| vec![];
    let noq = |_: &str| None;
    let ov = Overlays {
        labels: &none,
        quality: &noq,
    };
    let gold = idx
        .by_qualified_name("lakehouse/gold/gold__contacts")
        .unwrap();
    let g = tables(
        &idx,
        gold,
        Direction::Down,
        3,
        &rels_of,
        &ov,
        &Imported::default(),
    );
    let n = names(&g);
    assert!(n.contains(&("bi/superset/chart/7".to_string(), 1)), "{n:?}");
    assert!(
        n.contains(&("bi/superset/dashboard/3".to_string(), 2)),
        "{n:?}"
    );
    assert!(!n.iter().any(|(x, _)| x.ends_with("/8")));
    assert_eq!(g.outside, 1, "the removed chart is counted, never drawn");

    // RFC 0320 §4.2 (P7.16): the product page's dashboards, from the same edges.
    let d = ekos_govern::lineage::dashboards_reading(
        &idx,
        &[
            "lakehouse/gold/gold__contacts".to_string(),
            "not/a/table".to_string(),
        ],
        &rels_of,
    );
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].qualified_name, "bi/superset/dashboard/3");
    assert_eq!(d[0].bi_id, Some(3));
    assert_eq!(
        d[0].charts,
        ["Contacts per month"],
        "the removed chart is not one"
    );
}
