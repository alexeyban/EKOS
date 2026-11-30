//! RFC 0270 R1 end to end, through the real `ekos` binary, on `tests/fixtures/ossie-tpcds`
//! compiled with business semantics on (so the ledger holds hypotheses):
//!
//! - every format parses (`oxttl`, `oxjsonld`), TriG, JSON-LD and N-Quads are one dataset, and the counts the default
//!   graph states are the counts read back;
//! - an unchanged ledger exported twice — and again after an unchanged re-commit — is
//!   byte-identical;
//! - nothing pending review leaves by default, and with `--include claims` it is never a plain
//!   edge — checked on the ledger's own hypotheses and on a planted unconfirmed `SameAs`;
//! - `--as-of` reads the ledger of that time, with the totals `ekos graph export --as-of` gives.
//!
//! CI's `rdf.yml` runs Apache Jena over the same exports: a parser from another project.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::{ok, run};
use ekos_kir::{KirRelationship, RelationshipKind};
use ekos_rdf_gen::Format;
use ekos_rdf_gen::read::{Row, rows};

const TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const FACTS: &str = "urn:ekos:graph/facts";
const CLAIMS: &str = "urn:ekos:graph/claims";
const PROVENANCE: &str = "urn:ekos:graph/provenance";

/// The fixture's schema, compiled with `[semantics]` on.
fn workspace(dir: &Path) -> PathBuf {
    let ws = common::tpcds_workspace(dir);
    common::pipeline(&ws);
    ws
}

fn nquads(text: &str) -> BTreeSet<Row> {
    rows(text, Format::NQuads).expect("valid N-Quads")
}

/// The number the default graph states for `graph`.
fn stated(all: &BTreeSet<Row>, subject: &str, what: &str) -> usize {
    let predicate = format!("https://ekos.dev/ns#{what}");
    let object = &all
        .iter()
        .find(|q| q.0.is_empty() && q.1 == subject && q.2 == predicate)
        .unwrap_or_else(|| panic!("the default graph states no {what} for {subject}"))
        .3;
    object.split('"').nth(1).unwrap().parse().unwrap()
}

fn export(ws: &Path, extra: &[&str]) -> String {
    let mut args = vec!["export", "rdf"];
    args.extend_from_slice(extra);
    ok(ws, &args)
}

#[test]
fn every_format_parses_and_the_stated_counts_are_the_counts_read_back() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = workspace(tmp.path());
    let text = export(&ws, &["--include", "claims,provenance"]);
    let all = nquads(&text);
    assert_eq!(
        all.len(),
        text.lines().count(),
        "a duplicate or unread line"
    );
    for graph in [FACTS, PROVENANCE, CLAIMS] {
        assert_eq!(
            stated(&all, graph, "quadCount"),
            all.iter().filter(|q| q.0 == graph).count(),
            "{graph}"
        );
    }
    let typed = |graph: &str, class: &str| {
        all.iter()
            .filter(|q| {
                q.0 == graph && q.2 == TYPE && q.3 == format!("https://ekos.dev/ns#{class}")
            })
            .count()
    };
    assert_eq!(
        stated(&all, FACTS, "relationshipCount"),
        typed(FACTS, "Relationship")
    );
    assert_eq!(
        stated(&all, PROVENANCE, "evidenceCount"),
        typed(PROVENANCE, "Evidence")
    );
    assert!(typed(FACTS, "Table") >= 5, "the fixture's five tables");
    assert!(typed(PROVENANCE, "Evidence") > 0);
    assert!(
        stated(&all, CLAIMS, "objectCount") > 0,
        "business semantics is on: the ledger holds hypotheses"
    );
    assert!(
        all.iter()
            .any(|q| q.0 == FACTS && q.2 == "https://ekos.dev/ns/rel#ForeignKey")
    );

    // The join `docs/rdf.md`'s first query makes: a table that refers to `date_dim`, the
    // relationship node of that edge, and an evidence record of it with a source path.
    let label = "http://www.w3.org/2000/01/rdf-schema#label";
    let date_dim = &all
        .iter()
        .find(|q| q.0 == FACTS && q.2 == label && q.3.starts_with("\"date_dim\""))
        .expect("the table date_dim")
        .1;
    let edge = all
        .iter()
        .find(|q| q.2 == "https://ekos.dev/ns/rel#ForeignKey" && &q.3 == date_dim)
        .expect("a foreign key to date_dim");
    let node = &all
        .iter()
        .find(|q| {
            q.2 == "https://ekos.dev/ns#to"
                && &q.3 == date_dim
                && all.contains(&(
                    FACTS.into(),
                    q.1.clone(),
                    "https://ekos.dev/ns#from".into(),
                    edge.1.clone(),
                ))
        })
        .expect("the relationship node of that edge")
        .1;
    let evidence: Vec<&String> = all
        .iter()
        .filter(|q| &q.1 == node && q.2 == "http://www.w3.org/ns/prov#wasDerivedFrom")
        .map(|q| &q.3)
        .collect();
    assert!(!evidence.is_empty(), "the foreign key has no evidence");
    assert!(evidence.iter().all(|e| {
        all.iter()
            .any(|q| q.0 == PROVENANCE && &q.1 == *e && q.2 == "https://ekos.dev/ns#sourcePath")
    }));

    // TriG: the same dataset.
    let trig = export(&ws, &["--include", "claims,provenance", "--format", "trig"]);
    let from_trig = rows(&trig, Format::TriG).expect("valid TriG");
    assert_eq!(from_trig, all);

    // JSON-LD: the same dataset, from the extension of --out.
    let file = ws.join("all.jsonld");
    ok(
        &ws,
        &[
            "export",
            "rdf",
            "--include",
            "claims,provenance",
            "--out",
            file.to_str().unwrap(),
        ],
    );
    let json_ld = std::fs::read_to_string(&file).unwrap();
    assert!(json_ld.starts_with("{\"@context\""));
    assert_eq!(rows(&json_ld, Format::JsonLd).expect("valid JSON-LD"), all);

    // Turtle: the facts alone, and the format is taken from the file name.
    let out = ws.join("facts.ttl");
    let summary = export(
        &ws,
        &[
            "--include",
            "claims,provenance",
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert!(summary.contains("quad(s)"), "{summary}");
    let turtle = std::fs::read_to_string(&out).unwrap();
    assert!(turtle.starts_with("# EKOS RDF export"));
    let triples = rows(&turtle, Format::Turtle).expect("valid Turtle");
    assert_eq!(triples.len(), stated(&all, FACTS, "quadCount"));

    // The vocabulary needs no ledger and is Turtle too.
    let vocabulary = ok(tmp.path(), &["export", "rdf", "--vocabulary"]);
    assert!(rows(&vocabulary, Format::Turtle).is_ok());
    assert!(vocabulary.contains("ekos:Table a rdfs:Class"));

    let refused = run(&ws, &["export", "rdf", "--base-iri", "not-an-iri"]);
    assert!(!refused.status.success());
    let refused = run(&ws, &["export", "rdf", "--include", "everything"]);
    assert!(!refused.status.success());
}

#[test]
fn an_unchanged_ledger_gives_the_same_bytes_and_a_base_iri_renames_everything() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = workspace(tmp.path());
    let args = ["--include", "claims,provenance"];
    let first = export(&ws, &args);
    assert_eq!(first, export(&ws, &args));
    common::pipeline(&ws);
    assert_eq!(
        first,
        export(&ws, &args),
        "an unchanged re-commit changed the export"
    );

    std::fs::write(
        ws.join("ekos.toml"),
        std::fs::read_to_string(ws.join("ekos.toml")).unwrap()
            + "\n[rdf]\nbase-iri = \"https://kg.example.com/tpcds/\"\ninclude = [\"claims\"]\n",
    )
    .unwrap();
    let based = export(&ws, &[]);
    assert!(!based.contains("urn:uuid:") && !based.contains("urn:ekos:"));
    let all = nquads(&based);
    assert!(
        all.iter()
            .any(|q| q.0 == "https://kg.example.com/tpcds/graph/claims")
    );
    assert!(
        !all.iter().any(|q| q.0.ends_with("graph/provenance")),
        "`[rdf] include` without provenance"
    );
    // The command line wins over the file.
    let overridden = export(
        &ws,
        &[
            "--base-iri",
            "https://other.example/x#",
            "--include",
            "none",
        ],
    );
    assert!(overridden.contains("<https://other.example/x#object/"));
    assert!(!overridden.contains("graph/claims"));
}

#[test]
fn nothing_pending_review_is_a_fact_in_the_export() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = workspace(tmp.path());

    // Plant an identity candidate between two real tables, as `ekos identity scan` writes them.
    let planted = {
        let ledger = ekos_ledger::FactLedger::open(&ws.join(".ekos/ledger/facts")).unwrap();
        let tables: Vec<_> = ledger
            .all_objects()
            .unwrap()
            .into_iter()
            .filter(|o| o.kind == ekos_kir::ObjectKind::Table)
            .collect();
        let mut r = KirRelationship::deterministic(
            RelationshipKind::Custom("SameAs".into()),
            tables[0].id,
            tables[1].id,
            "planted",
        );
        r.properties.insert("status".into(), "unconfirmed".into());
        r.properties.insert("confidence".into(), 0.91.into());
        assert!(ledger.append_relationship(&r).unwrap());
        (r.id, tables[0].id, tables[1].id)
    };
    let node = format!("urn:uuid:{}", planted.0);

    // By default: neither the candidate nor any hypothesis is in the file at all.
    let default = export(&ws, &[]);
    assert!(!default.contains(&planted.0.to_string()));
    assert!(!default.contains("SameAs") && !default.contains("graph/claims"));
    let facts_only = nquads(&default);
    assert!(!facts_only.iter().any(|q| q.3.contains("\"hypothesis\"")));
    assert!(stated(&facts_only, "urn:ekos:export", "claimsOmitted") > 0);

    // With claims: a node in `graph/claims`, and no edge between the two tables anywhere.
    let with_claims = export(&ws, &["--include", "claims,provenance"]);
    let all = nquads(&with_claims);
    assert!(all.contains(&(
        CLAIMS.into(),
        node.clone(),
        TYPE.into(),
        "https://ekos.dev/ns#Relationship".into()
    )));
    assert!(!all.iter().any(|q| q.0 != CLAIMS && q.1 == node));
    assert!(!all.iter().any(|q| q.2 == "https://ekos.dev/ns/rel#SameAs"));
    let (a, b) = (
        format!("urn:uuid:{}", planted.1),
        format!("urn:uuid:{}", planted.2),
    );
    assert!(
        !all.iter()
            .any(|q| q.1 == a && q.3 == b && q.2.contains("SameAs"))
    );
    assert!(!with_claims.to_lowercase().contains("owl#sameas"));

    // No subject of `graph/claims` is the subject or object of a plain edge.
    let claimed: BTreeSet<&String> = all.iter().filter(|q| q.0 == CLAIMS).map(|q| &q.1).collect();
    for q in all
        .iter()
        .filter(|q| q.2.starts_with("https://ekos.dev/ns/rel#"))
    {
        assert_eq!(q.0, FACTS, "{q:?}");
        assert!(!claimed.contains(&q.1) && !claimed.contains(&q.3), "{q:?}");
    }
    // And the facts of the two exports are the same facts.
    let facts = |set: &BTreeSet<Row>| -> BTreeSet<Row> {
        set.iter().filter(|q| q.0 == FACTS).cloned().collect()
    };
    assert_eq!(facts(&facts_only), facts(&all));
}

#[test]
fn as_of_reads_the_ledger_of_that_time() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = workspace(tmp.path());
    let before = export(
        &ws,
        &[
            "--as-of",
            "2000-01-01T00:00:00Z",
            "--include",
            "claims,provenance",
        ],
    );
    let all = nquads(&before);
    assert_eq!(stated(&all, FACTS, "objectCount"), 0);
    assert_eq!(stated(&all, FACTS, "quadCount"), 0);
    assert!(
        all.iter()
            .any(|q| q.2 == "https://ekos.dev/ns#asOf"
                && q.3.starts_with("\"2000-01-01T00:00:00Z\""))
    );

    let at = "2100-01-01T00:00:00Z";
    let then = nquads(&export(
        &ws,
        &["--as-of", at, "--include", "claims,provenance"],
    ));
    let graph: serde_json::Value =
        serde_json::from_str(&ok(&ws, &["graph", "export", "--as-of", at])).unwrap();
    let export_node = "urn:ekos:export";
    let objects = stated(&then, FACTS, "objectCount") + stated(&then, CLAIMS, "objectCount");
    let relationships = stated(&then, FACTS, "relationshipCount")
        + stated(&then, CLAIMS, "relationshipCount")
        + stated(&then, export_node, "relationshipsWithoutAnEnd");
    assert_eq!(stated(&then, export_node, "rejectedOmitted"), 0);
    assert_eq!(
        graph["counts"]["total_objects"].as_u64(),
        Some(objects as u64),
        "{}",
        graph["counts"]
    );
    assert_eq!(
        graph["counts"]["total_relationships"].as_u64(),
        Some(relationships as u64),
        "{}",
        graph["counts"]
    );
    assert!(
        !run(&ws, &["export", "rdf", "--as-of", "yesterday"])
            .status
            .success()
    );
}
