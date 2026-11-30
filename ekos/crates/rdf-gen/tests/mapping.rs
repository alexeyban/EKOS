//! RFC 0270 §6: one test per rule of §3.2–§3.6, the abstract-syntax property, determinism and
//! the parser round trips. The parser is `oxttl`'s; CI's `rdf.yml` runs Apache Jena over real
//! exports as the independent check.

use std::collections::BTreeSet;

use chrono::{TimeZone, Utc};
use ekos_kir::{
    KirEvidence, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind, SourceLocation,
};
use ekos_rdf_gen::{Dataset, Format, Graph, Options, Term, build, iri, to_string};
use serde_json::json;

const TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const FACTS: &str = "urn:ekos:graph/facts";
const CLAIMS: &str = "urn:ekos:graph/claims";
const PROVENANCE: &str = "urn:ekos:graph/provenance";

fn everything() -> Options {
    Options {
        claims: true,
        ekos_version: "test".into(),
        ..Options::default()
    }
}

fn table(name: &str) -> KirObject {
    KirObject::new(name, ObjectKind::Table)
}

fn custom(kind: &str) -> RelationshipKind {
    RelationshipKind::Custom(kind.into())
}

fn export(
    objects: &[KirObject],
    relationships: &[KirRelationship],
    evidence: &[KirEvidence],
    opts: &Options,
) -> Dataset {
    build(objects, relationships, evidence, opts).expect("a valid export")
}

/// The quads of `d` as (graph, subject, predicate, object) text, read back from its N-Quads.
fn parsed(d: &Dataset) -> BTreeSet<(String, String, String, String)> {
    quads_of(&to_string(d, Format::NQuads), Format::NQuads)
}

fn quads_of(text: &str, format: Format) -> BTreeSet<(String, String, String, String)> {
    ekos_rdf_gen::read::rows(text, format).expect("a valid export")
}

#[test]
fn reading_back_refuses_what_ekos_does_not_write() {
    use ekos_rdf_gen::read::{ReadError, rows};
    assert!(matches!(
        rows("<a> <b> .", Format::NQuads),
        Err(ReadError::Syntax(_))
    ));
    let blank = "_:b <https://ekos.dev/ns#kind> \"x\" .\n";
    assert!(matches!(
        rows(blank, Format::NQuads),
        Err(ReadError::NotAnExport(_))
    ));
    let blank_graph = "<urn:a> <urn:b> <urn:c> _:g .\n";
    assert!(matches!(
        rows(blank_graph, Format::NQuads),
        Err(ReadError::NotAnExport(_))
    ));
    let one = rows("<urn:a> <urn:b> <urn:c> .\n", Format::Turtle).unwrap();
    assert_eq!(one.len(), 1);
    assert!(rows("<urn:a> <urn:b> .", Format::Turtle).is_err());
    assert!(rows("<urn:g> { <urn:a> <urn:b> }", Format::TriG).is_err());
    assert!(
        ReadError::Syntax("x".into())
            .to_string()
            .contains("not valid RDF")
    );
}

fn has(d: &Dataset, graph: &str, subject: &str, predicate: &str, object: &str) -> bool {
    parsed(d).contains(&(
        graph.into(),
        subject.into(),
        predicate.into(),
        object.into(),
    ))
}

fn urn(id: &KirId) -> String {
    format!("urn:uuid:{id}")
}

fn string(text: &str) -> String {
    format!("{text:?}^^http://www.w3.org/2001/XMLSchema#string")
}

// ── §3.2 IRIs ────────────────────────────────────────────────────────────────

#[test]
fn a_name_with_any_character_becomes_a_valid_iri() {
    for name in [
        "node_type",
        "with space",
        "a#b",
        "a/b",
        "100%",
        "колонка",
        "emoji 🙂",
        "",
        "tab\there",
        "<angle> \"quote\" {brace} |pipe| \\ ^ `",
        "\u{E000}private",
        "\u{FFFF}",
    ] {
        for made in [
            iri::property(name),
            iri::class(&ObjectKind::Custom(name.into())),
            iri::relationship(&custom(name)),
        ] {
            oxrdf::NamedNode::new(&made).unwrap_or_else(|e| panic!("{name:?} → {made}: {e}"));
        }
    }
    assert_eq!(iri::encode("with space"), "with%20space");
    assert_eq!(iri::encode("a#b/c"), "a%23b%2Fc");
    assert_eq!(iri::encode("колонка"), "колонка");
    assert_eq!(iri::encode("🙂"), "🙂");
    assert_eq!(iri::encode("100%"), "100%25");
}

#[test]
fn two_different_names_never_give_one_iri() {
    // A small alphabet rich in characters that are escaped, and in the escapes' own characters.
    let alphabet = ['a', '%', '2', '0', ' ', '#', '/', 'я', '_', 'F'];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut names = BTreeSet::new();
    for _ in 0..20_000 {
        let len = (next() % 6) as usize;
        let name: String = (0..len)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        names.insert(name);
    }
    let encoded: BTreeSet<String> = names.iter().map(|n| iri::encode(n)).collect();
    assert_eq!(names.len(), encoded.len());
}

#[test]
fn an_object_kind_is_a_class_in_the_namespace_its_registration_gives() {
    assert_eq!(iri::class(&ObjectKind::Table), "https://ekos.dev/ns#Table");
    assert_eq!(
        iri::class(&ObjectKind::Custom("TransformNode".into())),
        "https://ekos.dev/ns#TransformNode"
    );
    assert_eq!(
        iri::class(&ObjectKind::Custom("SomeonesOwnKind".into())),
        "https://ekos.dev/ns/custom#SomeonesOwnKind"
    );
    assert_eq!(
        iri::relationship(&RelationshipKind::ForeignKey),
        "https://ekos.dev/ns/rel#ForeignKey"
    );
    assert_eq!(
        iri::relationship(&custom("FeedsInto")),
        "https://ekos.dev/ns/rel#FeedsInto"
    );
    assert_eq!(
        iri::property("node_type"),
        "https://ekos.dev/ns/prop#node_type"
    );
}

#[test]
fn the_lists_of_built_in_kinds_are_the_enums_own() {
    for (name, _) in iri::BUILTIN_OBJECT_KINDS {
        let kind: ObjectKind = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(iri::builtin_object_kind(&kind), Some(name), "{name}");
    }
    for (name, _) in iri::BUILTIN_RELATIONSHIP_KINDS {
        let kind: RelationshipKind = name.parse().unwrap();
        assert_eq!(iri::builtin_relationship_kind(&kind), Some(name), "{name}");
    }
}

#[test]
fn things_are_named_under_a_base_iri_when_one_is_given() {
    let a = table("a");
    let b = table("b");
    let r = KirRelationship::new(RelationshipKind::ForeignKey, a.id, b.id);
    let opts = Options {
        base_iri: Some("https://kg.example.com/ekos/".into()),
        ..everything()
    };
    let d = export(
        &[a.clone(), b.clone()],
        std::slice::from_ref(&r),
        &[],
        &opts,
    );
    let g = "https://kg.example.com/ekos/graph/facts";
    let subject = format!("https://kg.example.com/ekos/object/{}", a.id);
    let object = format!("https://kg.example.com/ekos/object/{}", b.id);
    assert!(has(
        &d,
        g,
        &subject,
        "https://ekos.dev/ns/rel#ForeignKey",
        &object
    ));
    let node = format!("https://kg.example.com/ekos/relationship/{}", r.id);
    assert!(has(&d, g, &node, "https://ekos.dev/ns#from", &subject));
    assert!(has(
        &d,
        "",
        "https://kg.example.com/ekos/export",
        "https://ekos.dev/ns#graph",
        g
    ));
}

#[test]
fn a_base_iri_that_is_not_an_absolute_iri_ending_in_a_separator_is_refused() {
    for bad in [
        "kg/ekos/",
        "https://kg.example.com/ekos",
        "https://x/?q=1/",
        "https://x/a#b#",
    ] {
        let opts = Options {
            base_iri: Some(bad.into()),
            ..everything()
        };
        assert!(build(&[], &[], &[], &opts).is_err(), "{bad}");
    }
}

// ── §3.3 objects and property values ─────────────────────────────────────────

#[test]
fn an_object_is_its_class_label_kind_time_and_evidence() {
    let e = KirEvidence::new(
        SourceLocation::at("sql/schema.sql", 12),
        "CREATE TABLE orders",
    );
    let mut o = table("orders").with_evidence(e.id);
    o.created_at = Utc.with_ymd_and_hms(2026, 10, 3, 9, 12, 44).unwrap();
    let d = export(
        std::slice::from_ref(&o),
        &[],
        std::slice::from_ref(&e),
        &everything(),
    );
    let s = urn(&o.id);
    assert!(has(&d, FACTS, &s, TYPE, "https://ekos.dev/ns#Table"));
    assert!(has(
        &d,
        FACTS,
        &s,
        "http://www.w3.org/2000/01/rdf-schema#label",
        &string("orders")
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "https://ekos.dev/ns#kind",
        &string("Table")
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "https://ekos.dev/ns#firstSeen",
        "\"2026-10-03T09:12:44Z\"^^http://www.w3.org/2001/XMLSchema#dateTime"
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "http://www.w3.org/ns/prov#wasDerivedFrom",
        &urn(&e.id)
    ));
}

#[test]
fn each_json_value_type_has_its_datatype_and_null_gives_no_triple() {
    let o = table("t")
        .with_property("s", json!("public"))
        .with_property("b", json!(true))
        .with_property("i", json!(42))
        .with_property("big", json!(u64::MAX))
        .with_property("f", json!(0.5))
        .with_property("n", json!(null))
        .with_property("list", json!(["b", "a"]))
        .with_property("map", json!({"z": 1, "a": {"y": null, "x": [1.5, "t"]}}));
    let d = export(std::slice::from_ref(&o), &[], &[], &everything());
    let s = urn(&o.id);
    let p = |k: &str| format!("https://ekos.dev/ns/prop#{k}");
    let xsd = |t: &str| format!("http://www.w3.org/2001/XMLSchema#{t}");
    assert!(has(&d, FACTS, &s, &p("s"), &string("public")));
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("b"),
        &format!("\"true\"^^{}", xsd("boolean"))
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("i"),
        &format!("\"42\"^^{}", xsd("integer"))
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("big"),
        &format!("\"18446744073709551615\"^^{}", xsd("integer"))
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("f"),
        &format!("\"0.5\"^^{}", xsd("double"))
    ));
    let json_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#JSON";
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("list"),
        &format!("{:?}^^{json_type}", r#"["b","a"]"#)
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        &p("map"),
        &format!(
            "{:?}^^{json_type}",
            r#"{"a":{"x":[1.5,"t"],"y":null},"z":1}"#
        )
    ));
    assert!(!parsed(&d).iter().any(|q| q.2 == p("n")));
    assert_eq!(d.stats.property_values, 7);
    assert_eq!(d.stats.json_values, 2);
}

#[test]
fn a_string_is_written_as_stored() {
    // Decomposed "é" (e + combining acute): not NFC, and it stays that way.
    let text = "caf\u{65}\u{301} \"quoted\"\nsecond line\t\\";
    let o = table("t").with_property("note", json!(text));
    let d = export(std::slice::from_ref(&o), &[], &[], &everything());
    assert!(has(
        &d,
        FACTS,
        &urn(&o.id),
        "https://ekos.dev/ns/prop#note",
        &string(text)
    ));
    assert!(has(
        &d,
        "",
        "urn:ekos:export",
        "https://ekos.dev/ns#literalNormalization",
        &string("none")
    ));
}

// ── §3.4 relationships and evidence ──────────────────────────────────────────

#[test]
fn a_relationship_is_one_plain_edge_and_one_node() {
    let a = table("orders");
    let b = table("customers");
    let e = KirEvidence::new(
        SourceLocation::at("sql/schema.sql", 412),
        "REFERENCES customers(id)",
    );
    let mut r = KirRelationship::new(RelationshipKind::ForeignKey, a.id, b.id).with_validity(
        Some(Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap()),
        None,
    );
    r.evidence.push(e.id);
    r.properties.insert("fk_desc".into(), json!("customer_id"));
    let d = export(
        &[a.clone(), b.clone()],
        std::slice::from_ref(&r),
        std::slice::from_ref(&e),
        &everything(),
    );
    let fk = "https://ekos.dev/ns/rel#ForeignKey";
    let all = parsed(&d);
    let edges: Vec<_> = all.iter().filter(|q| q.2 == fk).collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(
        *edges[0],
        (FACTS.to_string(), urn(&a.id), fk.to_string(), urn(&b.id))
    );
    let node = urn(&r.id);
    assert!(has(
        &d,
        FACTS,
        &node,
        TYPE,
        "https://ekos.dev/ns#Relationship"
    ));
    assert!(has(
        &d,
        FACTS,
        &node,
        "https://ekos.dev/ns#from",
        &urn(&a.id)
    ));
    assert!(has(&d, FACTS, &node, "https://ekos.dev/ns#to", &urn(&b.id)));
    assert!(has(
        &d,
        FACTS,
        &node,
        "https://ekos.dev/ns#relationshipKind",
        fk
    ));
    assert!(has(
        &d,
        FACTS,
        &node,
        "https://ekos.dev/ns/prop#fk_desc",
        &string("customer_id")
    ));
    assert!(has(
        &d,
        FACTS,
        &node,
        "https://ekos.dev/ns#validFrom",
        "\"2020-01-01T00:00:00Z\"^^http://www.w3.org/2001/XMLSchema#dateTime"
    ));
    assert!(!all.iter().any(|q| q.2 == "https://ekos.dev/ns#validUntil"));
    assert!(has(
        &d,
        FACTS,
        &node,
        "http://www.w3.org/ns/prov#wasDerivedFrom",
        &urn(&e.id)
    ));
    assert_eq!(all.iter().filter(|q| q.1 == node && q.2 == TYPE).count(), 1);
    assert_eq!(
        (d.stats.fact_relationships, d.stats.claim_relationships),
        (1, 0)
    );
}

#[test]
fn evidence_is_a_node_in_the_provenance_graph() {
    let mut location = SourceLocation::at("sql/Pg-database.sql", 412);
    location.column = Some(7);
    let e = KirEvidence::new(location, "REFERENCES entity(id)").with_confidence(0.95);
    let unused = KirEvidence::new(SourceLocation::file("other.sql"), "nothing refers to this");
    let lost = KirId::new();
    let o = table("t").with_evidence(e.id).with_evidence(lost);
    let d = export(&[o], &[], &[e.clone(), unused.clone()], &everything());
    let s = urn(&e.id);
    let ns = |t: &str| format!("https://ekos.dev/ns#{t}");
    let xsd = |t: &str| format!("http://www.w3.org/2001/XMLSchema#{t}");
    assert!(has(&d, PROVENANCE, &s, TYPE, &ns("Evidence")));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        TYPE,
        "http://www.w3.org/ns/prov#Entity"
    ));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        &ns("sourcePath"),
        &string("sql/Pg-database.sql")
    ));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        &ns("line"),
        &format!("\"412\"^^{}", xsd("integer"))
    ));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        &ns("column"),
        &format!("\"7\"^^{}", xsd("integer"))
    ));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        &ns("fragment"),
        &string("REFERENCES entity(id)")
    ));
    assert!(has(
        &d,
        PROVENANCE,
        &s,
        &ns("confidence"),
        &format!("\"0.95\"^^{}", xsd("double"))
    ));
    assert!(!parsed(&d).iter().any(|q| q.1 == urn(&unused.id)));
    assert_eq!((d.stats.evidence, d.stats.evidence_missing), (1, 1));
}

#[test]
fn without_provenance_no_evidence_record_is_written() {
    let e = KirEvidence::new(SourceLocation::file("a.sql"), "x");
    let o = table("t").with_evidence(e.id);
    let opts = Options {
        provenance: false,
        ..everything()
    };
    let d = export(
        std::slice::from_ref(&o),
        &[],
        std::slice::from_ref(&e),
        &opts,
    );
    assert!(
        !parsed(&d)
            .iter()
            .any(|q| q.0 == PROVENANCE || q.1 == PROVENANCE)
    );
    // The link stays: an IRI does not have to resolve.
    assert!(has(
        &d,
        FACTS,
        &urn(&o.id),
        "http://www.w3.org/ns/prov#wasDerivedFrom",
        &urn(&e.id)
    ));
    assert!(ekos_rdf_gen::evidence_needed(&[o], &[], &opts).contains(&e.id));
}

// ── §3.5 named graphs ────────────────────────────────────────────────────────

#[test]
fn the_default_graph_states_what_each_graph_holds() {
    let a = table("a");
    let b = table("b");
    let e = KirEvidence::new(SourceLocation::file("a.sql"), "x");
    let mut r = KirRelationship::new(RelationshipKind::ForeignKey, a.id, b.id);
    r.evidence.push(e.id);
    let d = export(&[a, b], &[r], &[e], &everything());
    let all = parsed(&d);
    let count = |graph: &str, what: &str| -> usize {
        let object = all
            .iter()
            .find(|q| {
                q.0.is_empty() && q.1 == graph && q.2 == format!("https://ekos.dev/ns#{what}")
            })
            .unwrap_or_else(|| panic!("no {what} for {graph}"))
            .3
            .clone();
        object.split('"').nth(1).unwrap().parse().unwrap()
    };
    for graph in [FACTS, PROVENANCE, CLAIMS] {
        assert_eq!(
            count(graph, "quadCount"),
            all.iter().filter(|q| q.0 == graph).count(),
            "{graph}"
        );
    }
    assert_eq!(count(FACTS, "objectCount"), 2);
    assert_eq!(count(FACTS, "relationshipCount"), 1);
    assert_eq!(count(PROVENANCE, "evidenceCount"), 1);
    // Asked for and empty: described with zeroes, not left to an empty graph.
    assert_eq!(count(CLAIMS, "quadCount"), 0);
    assert_eq!(count(CLAIMS, "objectCount"), 0);
    assert_eq!(d.stats.total_quads(), all.len());
}

#[test]
fn a_graph_that_was_not_asked_for_is_not_described() {
    let d = export(&[table("a")], &[], &[], &Options::default());
    assert!(
        !parsed(&d)
            .iter()
            .any(|q| q.0 == CLAIMS || q.1 == CLAIMS || q.3 == CLAIMS)
    );
}

#[test]
fn turtle_holds_the_facts_alone_and_says_so() {
    let a = table("a");
    let e = KirEvidence::new(SourceLocation::file("a.sql"), "x");
    let pending = KirObject::new("Customer", ObjectKind::BusinessConcept)
        .with_property("status", json!("hypothesis"));
    let d = export(&[a.with_evidence(e.id), pending], &[], &[e], &everything());
    let text = to_string(&d, Format::Turtle);
    assert!(text.starts_with(ekos_rdf_gen::TURTLE_HEADER));
    let triples = quads_of(&text, Format::Turtle);
    let facts: BTreeSet<_> = parsed(&d)
        .into_iter()
        .filter(|q| q.0 == FACTS)
        .map(|q| (String::new(), q.1, q.2, q.3))
        .collect();
    assert_eq!(triples, facts);
    assert!(!text.contains("hypothesis"));
}

#[test]
fn trig_and_nquads_of_one_export_are_the_same_dataset() {
    let d = sample(7, 40);
    assert_eq!(
        quads_of(&to_string(&d, Format::TriG), Format::TriG),
        quads_of(&to_string(&d, Format::NQuads), Format::NQuads)
    );
}

// ── §3.6 hypotheses stay hypotheses ──────────────────────────────────────────

fn same_as(a: &KirObject, b: &KirObject, status: &str) -> KirRelationship {
    let mut r = KirRelationship::new(custom("SameAs"), a.id, b.id);
    r.properties.insert("status".into(), json!(status));
    r.properties.insert("confidence".into(), json!(0.83));
    r
}

#[test]
fn an_unconfirmed_relationship_is_a_node_in_claims_and_never_a_plain_edge() {
    let a = table("cust_mstr");
    let b = table("customers");
    let r = same_as(&a, &b, "unconfirmed");
    let d = export(
        &[a.clone(), b.clone()],
        std::slice::from_ref(&r),
        &[],
        &everything(),
    );
    let all = parsed(&d);
    let node = urn(&r.id);
    assert!(all.contains(&(
        CLAIMS.into(),
        node.clone(),
        TYPE.into(),
        "https://ekos.dev/ns#Relationship".into()
    )));
    assert!(has(
        &d,
        CLAIMS,
        &node,
        "https://ekos.dev/ns#status",
        &string("unconfirmed")
    ));
    assert!(has(
        &d,
        CLAIMS,
        &node,
        "https://ekos.dev/ns/prop#confidence",
        "\"0.83\"^^http://www.w3.org/2001/XMLSchema#double"
    ));
    // The kind appears only as the value of `relationshipKind`, never as a predicate.
    assert!(!all.iter().any(|q| q.2 == "https://ekos.dev/ns/rel#SameAs"));
    assert!(!all.iter().any(|q| q.0 == FACTS && q.1 == node));

    let without = export(&[a, b], &[r], &[], &Options::default());
    assert!(
        !parsed(&without)
            .iter()
            .any(|q| q.1 == node || q.3.contains("SameAs"))
    );
    assert_eq!(without.stats.claims_omitted, 1);
}

#[test]
fn a_rejected_relationship_or_object_is_not_exported() {
    let a = table("a");
    let b = table("b");
    let r = same_as(&a, &b, "rejected");
    let gone = KirObject::new("Wrong", ObjectKind::BusinessConcept)
        .with_property("status", json!("rejected"));
    let to_gone = KirRelationship::new(custom("Describes"), gone.id, a.id);
    let d = export(
        &[a, b, gone.clone()],
        &[r.clone(), to_gone.clone()],
        &[],
        &everything(),
    );
    let text = to_string(&d, Format::NQuads);
    for id in [r.id, gone.id, to_gone.id] {
        assert!(!text.contains(&id.to_string()));
    }
    assert_eq!(d.stats.rejected, 3);
}

#[test]
fn a_confirmed_same_as_is_an_ekos_edge_and_never_owl_same_as() {
    let a = table("cust_mstr");
    let b = table("customers");
    let d = export(
        &[a.clone(), b.clone()],
        &[same_as(&a, &b, "confirmed"), same_as(&b, &a, "unconfirmed")],
        &[],
        &everything(),
    );
    assert!(has(
        &d,
        FACTS,
        &urn(&a.id),
        "https://ekos.dev/ns/rel#SameAs",
        &urn(&b.id)
    ));
    for format in [Format::NQuads, Format::TriG, Format::Turtle] {
        let text = to_string(&d, format).to_lowercase();
        assert!(!text.contains("owl#sameas") && !text.contains("owl:sameas"));
        assert!(!text.contains("www.w3.org/2002/07/owl"));
    }
}

#[test]
fn an_unreviewed_meaning_is_a_claim_and_a_confirmed_one_a_fact() {
    let t = table("orders");
    let guess = KirObject::new("Order", ObjectKind::BusinessConcept)
        .with_property("status", json!("hypothesis"));
    let reviewed = KirObject::new("Customer", ObjectKind::BusinessConcept)
        .with_property("status", json!("confirmed"));
    let about_guess = KirRelationship::new(custom("Describes"), guess.id, t.id);
    let about_reviewed = KirRelationship::new(custom("Describes"), reviewed.id, t.id);
    let d = export(
        &[t.clone(), guess.clone(), reviewed.clone()],
        &[about_guess.clone(), about_reviewed.clone()],
        &[],
        &everything(),
    );
    let all = parsed(&d);
    let graph_of = |subject: &str| -> BTreeSet<String> {
        all.iter()
            .filter(|q| q.1 == subject)
            .map(|q| q.0.clone())
            .collect()
    };
    assert_eq!(
        graph_of(&urn(&guess.id)),
        BTreeSet::from([CLAIMS.to_string()])
    );
    assert_eq!(
        graph_of(&urn(&reviewed.id)),
        BTreeSet::from([FACTS.to_string()])
    );
    // An edge that ends at a claim is itself a claim: a node, no plain edge.
    assert_eq!(
        graph_of(&urn(&about_guess.id)),
        BTreeSet::from([CLAIMS.to_string()])
    );
    let describes = "https://ekos.dev/ns/rel#Describes";
    let plain: Vec<_> = all.iter().filter(|q| q.2 == describes).collect();
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].1, urn(&reviewed.id));

    let default = export(
        &[t, guess.clone(), reviewed],
        &[about_guess, about_reviewed],
        &[],
        &Options::default(),
    );
    assert!(!to_string(&default, Format::NQuads).contains(&guess.id.to_string()));
    assert_eq!(default.stats.claims_omitted, 2);
}

#[test]
fn a_conflict_is_an_observed_fact_with_its_disputes_edge() {
    let t = table("orders");
    let conflict = KirObject::new(
        "orders.status type",
        ObjectKind::Custom("ConflictingEvidence".into()),
    )
    .with_property(
        "claims",
        json!([{"source": "ddl", "value": "int"}, {"source": "orm", "value": "text"}]),
    );
    let disputes = KirRelationship::new(custom("Disputes"), conflict.id, t.id);
    let d = export(
        &[t.clone(), conflict.clone()],
        &[disputes],
        &[],
        &Options::default(),
    );
    let s = urn(&conflict.id);
    assert!(has(
        &d,
        FACTS,
        &s,
        TYPE,
        "https://ekos.dev/ns#ConflictingEvidence"
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "https://ekos.dev/ns/rel#Disputes",
        &urn(&t.id)
    ));
    assert!(
        parsed(&d).iter().any(|q| q.1 == s
            && q.2 == "https://ekos.dev/ns/prop#claims"
            && q.3.ends_with("#JSON"))
    );
}

#[test]
fn a_mapping_suggestion_is_a_claim_and_never_a_mapping() {
    let concept = KirObject::new("Customer", ObjectKind::BusinessConcept)
        .with_property("status", json!("confirmed"))
        .with_property(
            ekos_rdf_gen::MAPPING_SUGGESTIONS,
            json!([{"id": "schema:Customer", "match_type": "exact"}]),
        );
    let d = export(std::slice::from_ref(&concept), &[], &[], &everything());
    let s = urn(&concept.id);
    assert!(has(
        &d,
        CLAIMS,
        &s,
        "https://ekos.dev/ns#suggestedMapping",
        &string("schema:Customer")
    ));
    let all = parsed(&d);
    assert!(
        !all.iter()
            .any(|q| q.0 == FACTS && q.3.contains("schema:Customer"))
    );
    let text = to_string(&d, Format::TriG);
    for forbidden in ["exactMatch", "equivalentClass", "skos"] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
    let without = export(&[concept], &[], &[], &Options::default());
    assert!(!to_string(&without, Format::NQuads).contains("schema:Customer"));
}

#[test]
fn an_unmapped_transform_node_is_exported_like_any_object() {
    let node = KirObject::new("step 3", ObjectKind::Custom("TransformNode".into()))
        .with_property("node_type", json!("Unmapped"))
        .with_property("raw", json!("<step type=\"Mystery\"/>"))
        .with_property("reason", json!("no rule for step type Mystery"));
    let d = export(std::slice::from_ref(&node), &[], &[], &Options::default());
    let s = urn(&node.id);
    assert!(has(
        &d,
        FACTS,
        &s,
        TYPE,
        "https://ekos.dev/ns#TransformNode"
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "https://ekos.dev/ns/prop#node_type",
        &string("Unmapped")
    ));
    assert!(has(
        &d,
        FACTS,
        &s,
        "https://ekos.dev/ns/prop#reason",
        &string("no rule for step type Mystery")
    ));
}

#[test]
fn session_memory_is_never_exported() {
    let t = table("orders");
    let session = KirObject::new("session-1", ObjectKind::Custom("Session".into()));
    let claim = KirObject::new("note", ObjectKind::Custom("SessionClaim".into()));
    let anchored = KirRelationship::new(custom("AnchoredTo"), claim.id, t.id);
    let observed = KirRelationship::new(custom("ObservedIn"), claim.id, session.id);
    let d = export(
        &[t, session.clone(), claim.clone()],
        &[anchored.clone(), observed.clone()],
        &[],
        &everything(),
    );
    let text = to_string(&d, Format::NQuads);
    for id in [session.id, claim.id, anchored.id, observed.id] {
        assert!(!text.contains(&id.to_string()));
    }
    assert!(!text.contains("AnchoredTo") && !text.contains("Session"));
}

#[test]
fn a_relationship_whose_end_is_not_exported_is_left_out_and_counted() {
    let a = table("a");
    let file = KirObject::new("a.sql", ObjectKind::File);
    let nowhere = KirRelationship::new(RelationshipKind::OwnedBy, a.id, KirId::new());
    let contains = KirRelationship::new(RelationshipKind::Contains, file.id, a.id);
    let d = export(
        &[a.clone(), file.clone()],
        &[nowhere.clone(), contains.clone()],
        &[],
        &everything(),
    );
    assert!(!to_string(&d, Format::NQuads).contains(&nowhere.id.to_string()));
    assert_eq!(d.stats.relationships_without_an_end, 1);
    assert_eq!(d.stats.without_an_end_by_kind.get("OwnedBy"), Some(&1));

    // A kind filter leaves out the other kinds and the edges that reach them, without a count.
    let only_tables = Options {
        kinds: vec![ObjectKind::Table],
        ..everything()
    };
    let d = export(
        &[a.clone(), file.clone()],
        std::slice::from_ref(&contains),
        &[],
        &only_tables,
    );
    let text = to_string(&d, Format::NQuads);
    assert!(text.contains(&a.id.to_string()) && !text.contains(&file.id.to_string()));
    assert!(!text.contains(&contains.id.to_string()));
    assert_eq!(d.stats.relationships_without_an_end, 0);

    let only_owned = Options {
        rel_kinds: vec![RelationshipKind::OwnedBy],
        ..everything()
    };
    let d = export(
        &[a, file],
        std::slice::from_ref(&contains),
        &[],
        &only_owned,
    );
    assert!(!to_string(&d, Format::NQuads).contains(&contains.id.to_string()));
}

// ── §2 abstract syntax, §3.1 determinism ─────────────────────────────────────

/// A generated ledger: `n` objects of mixed kinds, names, statuses and properties, and edges
/// between them. The same seed gives the same content, with fresh ids.
fn generated(seed: u64, n: usize) -> (Vec<KirObject>, Vec<KirRelationship>, Vec<KirEvidence>) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let names = [
        "orders",
        "a b",
        "x#y/z",
        "таблица",
        "🙂",
        "",
        "q\"uote\\",
        "line\nbreak",
        "100%",
    ];
    let kinds = [
        ObjectKind::Table,
        ObjectKind::File,
        ObjectKind::BusinessConcept,
        ObjectKind::Custom("TransformNode".into()),
        ObjectKind::Custom("some kind / of mine".into()),
        ObjectKind::Custom("ConflictingEvidence".into()),
    ];
    let statuses = [
        None,
        None,
        Some("confirmed"),
        Some("hypothesis"),
        Some("unconfirmed"),
        Some("rejected"),
    ];
    let rel_kinds = [
        RelationshipKind::ForeignKey,
        RelationshipKind::Contains,
        custom("SameAs"),
        custom("Feeds Into?"),
    ];
    let values = [
        json!("text"),
        json!(1),
        json!(-2.5),
        json!(true),
        json!(null),
        json!([1, "two", null]),
        json!({"b": 1, "a": [{"d": 1, "c": 2}]}),
        json!("\u{FFFF}\u{0}\u{7F}"),
    ];
    let mut evidence = Vec::new();
    let mut objects = Vec::new();
    for i in 0..n {
        let mut o = KirObject::new(names[next(names.len())], kinds[next(kinds.len())].clone());
        for _ in 0..next(5) {
            o.properties.insert(
                names[next(names.len())].to_string(),
                values[next(values.len())].clone(),
            );
        }
        if let Some(status) = statuses[next(statuses.len())] {
            o.properties.insert("status".into(), json!(status));
        }
        if next(2) == 0 {
            let e = KirEvidence::new(
                SourceLocation::at(format!("src/{i}.sql"), i as u32),
                names[next(names.len())],
            );
            o.evidence.push(e.id);
            evidence.push(e);
        }
        objects.push(o);
    }
    let mut relationships = Vec::new();
    for _ in 0..n * 2 {
        let from = objects[next(n)].id;
        let to = objects[next(n)].id;
        let mut r = KirRelationship::new(rel_kinds[next(rel_kinds.len())].clone(), from, to);
        if let Some(status) = statuses[next(statuses.len())] {
            r.properties.insert("status".into(), json!(status));
        }
        relationships.push(r);
    }
    (objects, relationships, evidence)
}

fn sample(seed: u64, n: usize) -> Dataset {
    let (objects, relationships, evidence) = generated(seed, n);
    export(&objects, &relationships, &evidence, &everything())
}

#[test]
fn every_quad_is_absolute_iris_and_typed_literals_with_no_blank_node() {
    for seed in 1..=20 {
        let d = sample(seed, 60);
        let graphs: BTreeSet<Option<&str>> = d.quads.iter().map(|q| q.graph.name()).collect();
        assert!(graphs.contains(&None) && graphs.contains(&Some("facts")));
        for q in &d.quads {
            for text in [&*q.subject, &*q.predicate] {
                oxrdf::NamedNode::new(text).unwrap_or_else(|e| panic!("{text}: {e}"));
                assert!(!text.starts_with("_:"));
            }
            match &q.object {
                Term::Iri(text) => {
                    oxrdf::NamedNode::new(&**text).unwrap_or_else(|e| panic!("{text}: {e}"));
                }
                Term::Literal { datatype, .. } => {
                    oxrdf::NamedNode::new(datatype.iri()).unwrap();
                }
            }
            if let Some(name) = q.graph.name() {
                oxrdf::NamedNode::new(d.iris.graph(name)).unwrap();
            }
        }
        // And an independent read of each syntax agrees on how many there are.
        assert_eq!(parsed(&d).len(), d.quads.len(), "seed {seed}");
        assert_eq!(
            quads_of(&to_string(&d, Format::TriG), Format::TriG).len(),
            d.quads.len()
        );
        let text = to_string(&d, Format::NQuads);
        assert!(!text.contains("_:"), "seed {seed}");
        assert!(d.quads.iter().all(|q| q.graph != Graph::Claims
            || q.predicate.as_ref() != "https://ekos.dev/ns/rel#SameAs"));
    }
}

#[test]
fn nothing_pending_or_rejected_is_ever_a_plain_edge() {
    for seed in 1..=20 {
        let (objects, relationships, evidence) = generated(seed, 60);
        let d = export(&objects, &relationships, &evidence, &everything());
        let weak: BTreeSet<KirId2> = objects
            .iter()
            .filter(|o| KirObject::is_unconfirmed_claim(o))
            .map(|o| KirId2(o.id.to_string()))
            .collect();
        let all = parsed(&d);
        for r in &relationships {
            let pending = r.is_pending_review()
                || weak.contains(&KirId2(r.from.to_string()))
                || weak.contains(&KirId2(r.to.to_string()));
            if !pending {
                continue;
            }
            let node = urn(&r.id);
            assert!(
                !all.iter().any(|q| q.0 == FACTS && q.1 == node),
                "seed {seed}"
            );
        }
        // Every plain edge in the dataset is backed by a relationship node in `facts`.
        let backed: BTreeSet<(String, String, String)> = relationships
            .iter()
            .filter(|r| {
                all.contains(&(
                    FACTS.into(),
                    urn(&r.id),
                    TYPE.into(),
                    "https://ekos.dev/ns#Relationship".into(),
                ))
            })
            .map(|r| (urn(&r.from), iri::relationship(&r.kind), urn(&r.to)))
            .collect();
        for q in all.iter().filter(|q| q.2.starts_with(iri::NS_REL)) {
            assert_eq!(q.0, FACTS);
            assert!(
                backed.contains(&(q.1.clone(), q.2.clone(), q.3.clone())),
                "seed {seed}: {q:?}"
            );
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct KirId2(String);

#[test]
fn the_same_ledger_in_any_order_gives_the_same_bytes() {
    let (mut objects, mut relationships, mut evidence) = generated(3, 80);
    let first = export(&objects, &relationships, &evidence, &everything());
    objects.reverse();
    relationships.reverse();
    evidence.reverse();
    // A property map read again has another iteration order.
    for o in &mut objects {
        let rebuilt: std::collections::HashMap<String, serde_json::Value> =
            std::mem::take(&mut o.properties).into_iter().collect();
        o.properties = rebuilt;
    }
    let second = export(&objects, &relationships, &evidence, &everything());
    for format in [Format::NQuads, Format::TriG, Format::Turtle] {
        assert_eq!(to_string(&first, format), to_string(&second, format));
    }
    let text = to_string(&first, Format::NQuads);
    assert_eq!(text.lines().count(), first.quads.len());
}

// ── §3.7 the vocabulary ──────────────────────────────────────────────────────

#[test]
fn the_checked_in_vocabulary_is_the_generated_one() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ekos.ttl");
    let generated = ekos_rdf_gen::vocab::turtle();
    if std::env::var_os("EKOS_RDF_UPDATE_VOCABULARY").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        checked_in == generated,
        "crates/rdf-gen/ekos.ttl is out of date: run \
         `EKOS_RDF_UPDATE_VOCABULARY=1 cargo test -p ekos-rdf-gen the_checked_in_vocabulary` \
         and commit the file"
    );
}

#[test]
fn the_vocabulary_is_rdfs_only_and_names_each_term_once() {
    let text = ekos_rdf_gen::vocab::turtle();
    let triples = quads_of(&text, Format::Turtle);
    let terms = ekos_rdf_gen::vocab::terms();
    let iris: BTreeSet<&String> = terms.iter().map(|t| &t.0).collect();
    assert_eq!(iris.len(), terms.len(), "two terms share an IRI");
    assert_eq!(triples.len(), terms.len() * 3);
    for (term, _, _, comment) in &terms {
        oxrdf::NamedNode::new(term).unwrap();
        assert!(!comment.trim().is_empty(), "{term} has no comment");
    }
    for forbidden in ["owl", "skos", "rdfs:domain", "rdfs:range", "schema.org"] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
    // Every fixed term the mapping writes is described.
    for (name, _, _) in ekos_rdf_gen::FIXED_TERMS {
        assert!(iris.contains(&iri::term(name)), "{name}");
    }
    assert!(iris.contains(&"https://ekos.dev/ns#TransformNode".to_string()));
    assert!(iris.contains(&"https://ekos.dev/ns/rel#ForeignKey".to_string()));
}

#[test]
fn json_ld_is_the_same_dataset_as_n_quads() {
    let e = KirEvidence::new(
        SourceLocation::at("sql/schema.sql", 12),
        "CREATE TABLE \"orders\"\n(…)",
    );
    let orders = table("orders")
        .with_evidence(e.id)
        .with_property("s", json!("public"))
        .with_property("b", json!(true))
        .with_property("i", json!(42))
        .with_property("big", json!(u64::MAX))
        .with_property("f", json!(0.5))
        .with_property("odd key/with space", json!("x"))
        .with_property("list", json!(["b", "a"]))
        .with_property(
            "map",
            json!({"z": 1, "a": {"y": null, "x": [1.5, 1e21, "t"]}}),
        );
    let customers = table("customers");
    let fk = KirRelationship::new(RelationshipKind::ForeignKey, orders.id, customers.id);
    let guess = same_as(&orders, &customers, "unconfirmed");
    let d = export(&[orders, customers], &[fk, guess], &[e], &everything());
    let text = to_string(&d, Format::JsonLd);
    let doc: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(doc["@context"]["ekos"], "https://ekos.dev/ns#");
    assert_eq!(quads_of(&text, Format::JsonLd), parsed(&d));
    assert_eq!(to_string(&d, Format::JsonLd), text, "deterministic");
    assert_eq!(Format::from_name("jsonld"), Some(Format::JsonLd));
    assert_eq!(Format::from_extension("jsonld"), Some(Format::JsonLd));
    // The pending-review edge is a node in the claims graph here too, never a plain edge.
    assert!(!text.contains("rel#SameAs\":[{\"@id\":\"urn:uuid:"));
}

#[test]
fn a_tables_columns_are_also_nodes_a_query_can_reach() {
    let orders = table("orders").with_property(
        "columns",
        json!([
            {"name": "id", "data_type": "INTEGER", "not_null": true, "primary_key": true},
            {"name": "note", "data_type": "TEXT", "description": "free text", "unique": false,
             "extra": {"kept": "in the literal only"}},
            {"name": "id", "data_type": "BIGINT"},
            {"data_type": "no name"},
            "not a map",
            {"name": ""}
        ]),
    );
    let subject = format!("urn:uuid:{}", orders.id);
    let d = export(std::slice::from_ref(&orders), &[], &[], &everything());
    assert_eq!(d.stats.column_nodes, 2);
    let quads = parsed(&d);
    // The whole value is still there, as one literal.
    assert!(quads.iter().any(|q| {
        q.1 == subject
            && q.2 == "https://ekos.dev/ns/prop#columns"
            && q.3
                .ends_with("^^http://www.w3.org/1999/02/22-rdf-syntax-ns#JSON")
    }));
    let columns: Vec<&String> = quads
        .iter()
        .filter(|q| q.1 == subject && q.2 == "https://ekos.dev/ns#hasColumn")
        .map(|q| &q.3)
        .collect();
    assert_eq!(columns.len(), 2);
    let of = |column: &str, predicate: &str| -> Vec<String> {
        quads
            .iter()
            .filter(|q| q.0 == FACTS && q.1 == column && q.2 == predicate)
            .map(|q| q.3.clone())
            .collect()
    };
    let named = |name: &str| -> String {
        let label = format!("{name:?}^^http://www.w3.org/2001/XMLSchema#string");
        columns
            .iter()
            .find(|c| of(c, "http://www.w3.org/2000/01/rdf-schema#label") == [label.clone()])
            .unwrap_or_else(|| panic!("no column {name}"))
            .to_string()
    };
    let id = named("id");
    assert_eq!(of(&id, TYPE), ["https://ekos.dev/ns#Column"]);
    assert_eq!(
        of(&id, "https://ekos.dev/ns#columnOf"),
        std::slice::from_ref(&subject)
    );
    assert_eq!(
        of(&id, "https://ekos.dev/ns#ordinal"),
        ["\"1\"^^http://www.w3.org/2001/XMLSchema#integer"]
    );
    // The first entry of a name wins; the second stays in the literal.
    assert_eq!(
        of(&id, "https://ekos.dev/ns#dataType"),
        ["\"INTEGER\"^^http://www.w3.org/2001/XMLSchema#string"]
    );
    for flag in ["notNull", "primaryKey"] {
        assert_eq!(
            of(&id, &format!("https://ekos.dev/ns#{flag}")),
            ["\"true\"^^http://www.w3.org/2001/XMLSchema#boolean"]
        );
    }
    assert!(of(&id, "https://ekos.dev/ns#unique").is_empty());
    let note = named("note");
    assert_eq!(
        of(&note, "https://ekos.dev/ns#ordinal"),
        ["\"2\"^^http://www.w3.org/2001/XMLSchema#integer"]
    );
    assert_eq!(
        of(&note, "https://ekos.dev/ns#unique"),
        ["\"false\"^^http://www.w3.org/2001/XMLSchema#boolean"]
    );
    assert_eq!(
        of(&note, "http://www.w3.org/2000/01/rdf-schema#comment"),
        ["\"free text\"^^http://www.w3.org/2001/XMLSchema#string"]
    );
    // A column node is not a ledger object: it states no kind and is not counted as one.
    assert!(of(&id, "https://ekos.dev/ns#kind").is_empty());
    assert_eq!(d.stats.fact_objects, 1);
    assert!(
        quads
            .iter()
            .any(|q| q.2 == "https://ekos.dev/ns#columnNodes" && q.3.starts_with("\"2\""))
    );
    // The id depends on the owner and the name only: the same in the next export, and under
    // a base IRI it is a path of its own.
    assert_eq!(
        parsed(&export(
            std::slice::from_ref(&orders),
            &[],
            &[],
            &everything()
        )),
        quads
    );
    let based = Options {
        base_iri: Some("https://kg.example.org/".into()),
        ..everything()
    };
    let under_base = parsed(&export(&[orders], &[], &[], &based));
    assert!(under_base.iter().any(|q| {
        q.2 == "https://ekos.dev/ns#hasColumn" && q.3.starts_with("https://kg.example.org/column/")
    }));
}

#[test]
fn the_columns_of_a_hypothesis_stay_in_the_claims_graph() {
    let guess = table("maybe")
        .with_property("status", json!("hypothesis"))
        .with_property("columns", json!([{"name": "x", "data_type": "INT"}]));
    let with = parsed(&export(
        std::slice::from_ref(&guess),
        &[],
        &[],
        &everything(),
    ));
    let column_quads: Vec<_> = with
        .iter()
        .filter(|q| q.2.ends_with("#hasColumn") || q.2.ends_with("#columnOf"))
        .collect();
    assert_eq!(column_quads.len(), 2);
    assert!(column_quads.iter().all(|q| q.0 == CLAIMS));
    let without = parsed(&export(&[guess], &[], &[], &Options::default()));
    assert!(!without.iter().any(|q| q.2.ends_with("#hasColumn")));
}
