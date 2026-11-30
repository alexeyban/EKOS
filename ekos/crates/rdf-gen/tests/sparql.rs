//! RFC 0270 R2: SPARQL over an export. The engine is Oxigraph's; these tests hold what EKOS adds
//! around it — what a plain pattern may see, that nothing but a query is accepted, the limits,
//! and the result formats.
#![cfg(feature = "sparql")]

use std::time::Duration;

use ekos_kir::{
    KirEvidence, KirObject, KirRelationship, ObjectKind, RelationshipKind, SourceLocation,
};
use ekos_rdf_gen::sparql::{Answer, Engine, Limits, ResultFormat, SparqlError, write_answer};
use ekos_rdf_gen::{Options, build};
use serde_json::json;

/// `orders → customers` (accepted, with evidence), `orders → people` (pending review).
fn engine() -> Engine {
    let evidence = KirEvidence::new(
        SourceLocation::at("sql/schema.sql", 12),
        "REFERENCES customers(id)",
    );
    let orders =
        KirObject::new("orders", ObjectKind::Table).with_property("schema", json!("public"));
    let customers = KirObject::new("customers", ObjectKind::Table);
    let people = KirObject::new("people", ObjectKind::Table);
    let mut fk = KirRelationship::new(RelationshipKind::ForeignKey, orders.id, customers.id);
    fk.evidence.push(evidence.id);
    let mut guess = KirRelationship::new(
        RelationshipKind::Custom("SameAs".into()),
        customers.id,
        people.id,
    );
    guess
        .properties
        .insert("status".into(), json!("unconfirmed"));
    let opts = Options {
        claims: true,
        provenance: true,
        ekos_version: "test".into(),
        ..Options::default()
    };
    let dataset = build(
        &[orders, customers, people],
        &[fk, guess],
        &[evidence],
        &opts,
    )
    .unwrap();
    Engine::load(&dataset).unwrap()
}

fn select(engine: &Engine, query: &str) -> Vec<Vec<String>> {
    engine.query(query, Limits::default()).unwrap().cells()
}

#[test]
fn every_quad_of_the_export_is_loaded() {
    let e = engine();
    assert!(!e.is_empty());
    let count = |pattern: &str| -> usize {
        select(
            &e,
            &format!("SELECT (COUNT(*) AS ?n) WHERE {{ {pattern} }}"),
        )[0][0]
            .parse()
            .unwrap()
    };
    // A plain pattern reads the description and the facts; the facts are a named graph too.
    let plain = count("?s ?p ?o");
    let named = count("GRAPH ?g { ?s ?p ?o }");
    let facts = count("GRAPH <urn:ekos:graph/facts> { ?s ?p ?o }");
    assert!(facts > 0 && plain > facts);
    assert_eq!(plain - facts + named, e.len());
}

#[test]
fn a_plain_pattern_reads_accepted_facts_with_the_exports_prefixes() {
    let e = engine();
    let rows = select(
        &e,
        "SELECT ?from ?to WHERE { ?a ekosr:ForeignKey ?b . ?a rdfs:label ?from . ?b rdfs:label ?to }",
    );
    assert_eq!(rows, [["orders".to_string(), "customers".to_string()]]);
    let tables = select(
        &e,
        "SELECT ?n WHERE { ?t a ekos:Table ; rdfs:label ?n } ORDER BY ?n",
    );
    assert_eq!(tables, [["customers"], ["orders"], ["people"]]);
    assert_eq!(
        select(&e, "SELECT ?v WHERE { ?t ekosp:schema ?v }"),
        [["public"]]
    );
}

#[test]
fn what_is_pending_review_is_reached_only_by_naming_its_graph() {
    let e = engine();
    // No plain edge anywhere, in any graph.
    let edge = "ASK { { ?a ekosr:SameAs ?b } UNION { GRAPH ?g { ?a ekosr:SameAs ?b } } }";
    assert_eq!(
        e.query(edge, Limits::default()).unwrap(),
        Answer::Boolean(false)
    );
    // Not in the default graph of a query.
    let plain = "SELECT ?r WHERE { ?r ekos:relationshipKind ekosr:SameAs }";
    assert!(select(&e, plain).is_empty());
    // In `graph/claims`, as a node.
    let named = "SELECT ?r WHERE { GRAPH <urn:ekos:graph/claims> { ?r ekos:relationshipKind ekosr:SameAs } }";
    assert_eq!(select(&e, named).len(), 1);
}

#[test]
fn evidence_is_in_its_own_graph_and_the_description_in_the_default_one() {
    let e = engine();
    let fragment = "SELECT ?text WHERE { ?r ekos:relationshipKind ekosr:ForeignKey ; prov:wasDerivedFrom ?ev . \
                    GRAPH <urn:ekos:graph/provenance> { ?ev ekos:fragment ?text } }";
    assert_eq!(select(&e, fragment), [["REFERENCES customers(id)"]]);
    let stated = select(
        &e,
        "SELECT ?n WHERE { <urn:ekos:graph/facts> ekos:quadCount ?n }",
    );
    let counted = select(
        &e,
        "SELECT (COUNT(*) AS ?n) WHERE { GRAPH <urn:ekos:graph/facts> { ?s ?p ?o } }",
    );
    assert_eq!(stated, counted);
}

#[test]
fn a_query_that_names_its_dataset_gets_that_dataset() {
    let e = engine();
    let from_claims =
        "SELECT ?r FROM <urn:ekos:graph/claims> WHERE { ?r ekos:relationshipKind ekosr:SameAs }";
    assert_eq!(select(&e, from_claims).len(), 1);
}

#[test]
fn only_a_query_is_accepted_and_nothing_reaches_the_network() {
    let e = engine();
    let before = e.len();
    for update in [
        "INSERT DATA { <urn:a> <urn:b> <urn:c> }",
        "DELETE WHERE { ?s ?p ?o }",
        "CLEAR ALL",
        "LOAD <http://example.com/x.ttl>",
        "DROP GRAPH <urn:ekos:graph/facts>",
    ] {
        let refused = e.query(update, Limits::default());
        assert!(matches!(refused, Err(SparqlError::Syntax(_))), "{update}");
    }
    assert_eq!(e.len(), before);
    let service = "SELECT * WHERE { SERVICE <http://127.0.0.1:9/sparql> { ?s ?p ?o } }";
    let refused = e.query(service, Limits::default());
    assert!(
        matches!(refused, Err(SparqlError::Evaluation(_))),
        "{refused:?}"
    );
    assert!(matches!(
        e.query("SELECT nothing", Limits::default()),
        Err(SparqlError::Syntax(_))
    ));
}

#[test]
fn a_query_over_its_time_limit_is_stopped() {
    let e = engine();
    // Every quad joined with every quad five times over: far more than a millisecond of work.
    let heavy = "SELECT (COUNT(*) AS ?n) WHERE { \
                 GRAPH ?g1 { ?a ?b ?c } GRAPH ?g2 { ?d ?e ?f } GRAPH ?g3 { ?g ?h ?i } \
                 GRAPH ?g4 { ?j ?k ?l } GRAPH ?g5 { ?m ?n2 ?o } GRAPH ?g6 { ?p ?q ?r } }";
    let limit = Duration::from_millis(1);
    let started = std::time::Instant::now();
    let stopped = e.query(
        heavy,
        Limits {
            timeout: Some(limit),
            max_rows: None,
        },
    );
    match stopped {
        Err(SparqlError::Timeout(after)) => assert_eq!(after, limit),
        other => panic!("not stopped: {other:?}"),
    }
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the limit did not hold"
    );
    // The same engine still answers.
    assert_eq!(
        select(&e, "SELECT ?n WHERE { ?t ekosp:schema ?n }").len(),
        1
    );
}

#[test]
fn max_rows_cuts_the_answer_and_says_so() {
    let e = engine();
    let limits = Limits {
        timeout: None,
        max_rows: Some(2),
    };
    let cut = e
        .query("SELECT ?t WHERE { ?t a ekos:Table }", limits)
        .unwrap();
    assert_eq!(cut.cells().len(), 2);
    assert!(cut.truncated());
    let whole = e
        .query("SELECT ?t WHERE { ?t a ekos:Table } LIMIT 2", limits)
        .unwrap();
    assert!(!whole.truncated());
    let graph = e
        .query(
            "CONSTRUCT { ?t a ekos:Table } WHERE { ?t a ekos:Table }",
            limits,
        )
        .unwrap();
    assert!(graph.truncated());
    assert!(graph.cells().is_empty());
}

fn written(answer: &Answer, format: ResultFormat) -> String {
    let mut out = Vec::new();
    write_answer(answer, format, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn a_select_answer_is_written_in_every_result_format() {
    let e = engine();
    let answer = e
        .query(
            "SELECT ?t ?name ?missing WHERE { ?t a ekos:Table ; rdfs:label ?name . ?t ekosp:schema ?s }",
            Limits::default(),
        )
        .unwrap();
    let table = written(&answer, ResultFormat::Table);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 3, "{table}");
    assert!(lines[0].starts_with("?t"), "{table}");
    assert!(lines[0].contains("?name") && lines[0].contains("?missing"));
    assert!(lines[2].starts_with("<urn:uuid:") && lines[2].contains("orders"));

    let json: serde_json::Value =
        serde_json::from_str(&written(&answer, ResultFormat::Json)).unwrap();
    assert_eq!(json["head"]["vars"], json!(["t", "name", "missing"]));
    let binding = &json["results"]["bindings"][0];
    assert_eq!(binding["name"]["value"], "orders");
    assert_eq!(binding["t"]["type"], "uri");
    assert!(binding.get("missing").is_none());

    assert!(written(&answer, ResultFormat::Csv).starts_with("t,name,missing\r\nurn:uuid:"));
    assert!(written(&answer, ResultFormat::Tsv).starts_with("?t\t?name\t?missing\n<urn:uuid:"));
    assert!(written(&answer, ResultFormat::Xml).contains("<literal>orders</literal>"));
    for graph_only in [ResultFormat::Turtle, ResultFormat::NTriples] {
        let refused = write_answer(&answer, graph_only, Vec::new());
        assert!(matches!(refused, Err(SparqlError::Format(_))));
    }
}

#[test]
fn the_table_shortens_known_iris_and_keeps_a_row_on_one_line() {
    let e = engine();
    let kinds = e
        .query("SELECT DISTINCT ?c WHERE { ?t a ?c }", Limits::default())
        .unwrap();
    assert!(written(&kinds, ResultFormat::Table).contains("ekos:Table"));
    let two_lines = e
        .query("SELECT (\"a\\nb\" AS ?x) WHERE {}", Limits::default())
        .unwrap();
    assert_eq!(written(&two_lines, ResultFormat::Table).lines().count(), 3);
    assert!(written(&two_lines, ResultFormat::Table).contains("a\\nb"));
}

#[test]
fn ask_and_construct_answers_are_written() {
    let e = engine();
    let yes = e
        .query("ASK { ?t a ekos:Table }", Limits::default())
        .unwrap();
    assert_eq!(written(&yes, ResultFormat::Table), "true\n");
    assert!(written(&yes, ResultFormat::Json).contains("\"boolean\":true"));
    assert!(write_answer(&yes, ResultFormat::Turtle, Vec::new()).is_err());

    let graph = e
        .query(
            "CONSTRUCT { ?a ekosr:ForeignKey ?b } WHERE { ?a ekosr:ForeignKey ?b }",
            Limits::default(),
        )
        .unwrap();
    assert!(!graph.truncated());
    let turtle = written(&graph, ResultFormat::Turtle);
    assert!(
        turtle.contains("@prefix ekosr:") && turtle.contains("ekosr:ForeignKey"),
        "{turtle}"
    );
    assert_eq!(written(&graph, ResultFormat::Table), turtle);
    let ntriples = written(&graph, ResultFormat::NTriples);
    assert_eq!(ntriples.lines().count(), 1);
    assert!(ntriples.contains("<https://ekos.dev/ns/rel#ForeignKey>"));
    let refused = write_answer(&graph, ResultFormat::Json, Vec::new());
    assert!(matches!(refused, Err(SparqlError::Format(_))));
}

#[test]
fn format_names_and_error_messages() {
    for (name, format) in [
        ("table", ResultFormat::Table),
        ("json", ResultFormat::Json),
        ("csv", ResultFormat::Csv),
        ("tsv", ResultFormat::Tsv),
        ("xml", ResultFormat::Xml),
        ("nt", ResultFormat::NTriples),
        ("ttl", ResultFormat::Turtle),
    ] {
        assert_eq!(ResultFormat::from_name(name), Some(format));
    }
    assert_eq!(ResultFormat::from_name("yaml"), None);
    let timeout = SparqlError::Timeout(Duration::from_secs(2)).to_string();
    assert!(timeout.contains("2 s"), "{timeout}");
    for e in [
        SparqlError::Syntax("x".into()),
        SparqlError::Evaluation("x".into()),
        SparqlError::Store("x".into()),
        SparqlError::Format("x".into()),
    ] {
        assert!(e.to_string().contains('x'));
    }
}
