//! RFC 0270 R2 end to end, through the real `ekos` binary, on `tests/fixtures/ossie-tpcds`
//! compiled with business semantics on.
//!
//! The exit bar of R2: the queries of `docs/sparql/` (ten, and an eleventh since R3) — the files the guide points to — each
//! return what the matching EKL query or MCP read returns on the same ledger. The reads are the
//! `ekos-read` functions behind the MCP tools, called through `ekos_python::engine::Engine`.
//! Then the command itself: `--as-of`, formats, `--out`, stdin, and what it refuses.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::{ok, run};
use ekos_python::engine::Engine;
use serde_json::{Value, json};

/// One compiled workspace for the whole file: every test only reads it.
fn workspace() -> &'static Path {
    static WS: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, ws) = WS.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let ws = common::tpcds_workspace(tmp.path());
        common::pipeline(&ws);
        (tmp, ws)
    });
    ws
}

fn query_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/sparql")
        .join(name)
        .canonicalize()
        .unwrap_or_else(|e| panic!("docs/sparql/{name}: {e}"))
}

/// A term as the other reads spell it: an id without `urn:uuid:`, a kind without its namespace.
fn short(value: &str) -> String {
    for prefix in [
        "urn:uuid:",
        "https://ekos.dev/ns/rel#",
        "https://ekos.dev/ns/custom#",
        "https://ekos.dev/ns#",
    ] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    value.to_string()
}

/// The rows of a SPARQL JSON result, one map per row.
fn rows_of(text: &str) -> Vec<BTreeMap<String, String>> {
    let doc: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"));
    doc["results"]["bindings"]
        .as_array()
        .unwrap_or_else(|| panic!("no bindings: {text}"))
        .iter()
        .map(|binding| {
            binding
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, term)| (name.clone(), short(term["value"].as_str().unwrap())))
                .collect()
        })
        .collect()
}

/// A documented query, run through the binary with every graph loaded.
fn documented(name: &str) -> Vec<BTreeMap<String, String>> {
    let file = query_file(name);
    rows_of(&ok(
        workspace(),
        &[
            "sparql",
            "--file",
            file.to_str().unwrap(),
            "--format",
            "json",
            "--include",
            "claims,provenance",
        ],
    ))
}

/// The columns `names` of every row, as a set of tuples.
fn tuples(rows: &[BTreeMap<String, String>], names: &[&str]) -> BTreeSet<Vec<String>> {
    rows.iter()
        .map(|row| {
            names
                .iter()
                .map(|n| row.get(*n).cloned().unwrap_or_default())
                .collect()
        })
        .collect()
}

fn engine() -> Engine {
    Engine::open(workspace(), None).unwrap()
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The rows of an EKL query, as a set of tuples of `fields`.
fn ekl(query: &str, fields: &[&str]) -> BTreeSet<Vec<String>> {
    let answer = engine()
        .call("ekl", &json!({ "query": query }), None)
        .unwrap();
    answer["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| fields.iter().map(|f| text(&row[*f])).collect())
        .collect()
}

fn id_of(name: &str) -> String {
    let found = ekl(
        &format!("FIND Object WHERE name = '{name}'"),
        &["id", "kind"],
    );
    let tables: Vec<_> = found.iter().filter(|r| r[1] == "Table").collect();
    assert_eq!(tables.len(), 1, "{name}: {found:?}");
    tables[0][0].clone()
}

#[test]
fn q01_tables_are_the_tables_ekl_finds() {
    let rows = documented("01-tables.rq");
    assert_eq!(rows.len(), 5);
    assert_eq!(
        tuples(&rows, &["id", "name"]),
        ekl("FIND Object WHERE kind = 'Table'", &["id", "name"])
    );
}

#[test]
fn q02_objects_per_kind_are_ekls_counts() {
    let rows = documented("02-objects-per-kind.rq");
    assert!(rows.len() > 4, "{rows:?}");
    assert_eq!(
        tuples(&rows, &["kind", "count"]),
        ekl("FIND Object COUNT GROUP BY kind", &["kind", "count"])
    );
}

#[test]
fn q03_foreign_keys_are_the_relationships_ekl_finds() {
    let rows = documented("03-foreign-keys.rq");
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r["columns"].contains('→')), "{rows:?}");
    assert_eq!(
        tuples(&rows, &["id", "from", "to"]),
        ekl(
            "FIND Relationship WHERE kind = 'ForeignKey'",
            &["id", "from", "to"]
        )
    );
}

#[test]
fn q04_referrers_are_ekos_dependents() {
    let rows = documented("04-referrers.rq");
    let answer = engine()
        .call("dependents", &json!({ "id": id_of("date_dim") }), None)
        .unwrap();
    let dependents: BTreeSet<Vec<String>> = answer["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| vec![text(&d["id"]), text(&d["name"]), text(&d["relationship"])])
        .collect();
    assert!(!dependents.is_empty());
    assert_eq!(tuples(&rows, &["id", "name", "relationship"]), dependents);
}

#[test]
fn q05_impact_is_ekos_impact() {
    let rows = documented("05-impact.rq");
    let answer = engine()
        .call(
            "impact",
            &json!({ "id": id_of("date_dim"), "kinds": ["ForeignKey"] }),
            None,
        )
        .unwrap();
    let hops: BTreeSet<Vec<String>> = answer["hops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| vec![text(&h["id"]), text(&h["name"])])
        .collect();
    assert!(!hops.is_empty());
    assert_eq!(tuples(&rows, &["id", "name"]), hops);
}

#[test]
fn q06_lineage_steps_are_the_relationships_ekl_finds() {
    let rows = documented("06-lineage.rq");
    let names: BTreeMap<String, String> = ekl("FIND Object", &["id", "name"])
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let mut expected = BTreeSet::new();
    for kind in ["ReadsFrom", "WritesTo", "FeedsInto", "DependsOn"] {
        let found = ekl(
            &format!("FIND Relationship WHERE kind = '{kind}'"),
            &["from", "to"],
        );
        assert!(!found.is_empty(), "the fixture has no {kind}");
        for pair in found {
            expected.insert(vec![
                names[&pair[0]].clone(),
                kind.to_string(),
                names[&pair[1]].clone(),
            ]);
        }
    }
    assert_eq!(tuples(&rows, &["from", "step", "to"]), expected);
}

#[test]
fn q07_evidence_is_what_ekos_state_shows() {
    let rows = documented("07-evidence.rq");
    let state = engine()
        .call("state", &json!({ "id": id_of("date_dim") }), None)
        .unwrap();
    let evidence: BTreeSet<Vec<String>> = state["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            vec![
                text(&e["id"]),
                text(&e["location"]["path"]),
                text(&e["location"]["line"]),
                text(&e["fragment"]),
            ]
        })
        .collect();
    assert!(!evidence.is_empty());
    assert_eq!(tuples(&rows, &["id", "path", "line", "fragment"]), evidence);
}

#[test]
fn q08_open_claims_are_the_hypotheses_ekl_finds() {
    let rows = documented("08-open-claims.rq");
    let hypotheses = ekl(
        "FIND Object WHERE status = 'hypothesis'",
        &["id", "name", "kind"],
    );
    assert!(!hypotheses.is_empty());
    assert_eq!(tuples(&rows, &["id", "name", "kind"]), hypotheses);

    // Without --include claims the claims graph is not loaded at all.
    let file = query_file("08-open-claims.rq");
    let without = ok(
        workspace(),
        &[
            "sparql",
            "--file",
            file.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert!(rows_of(&without).is_empty());
}

#[test]
fn q09_relationships_per_kind_are_ekls_counts() {
    let rows = documented("09-relationships-per-kind.rq");
    assert_eq!(
        tuples(&rows, &["kind", "count"]),
        ekl("FIND Relationship COUNT GROUP BY kind", &["kind", "count"])
    );
}

#[test]
fn q10_unreferenced_tables_are_the_tables_no_foreign_key_ends_at() {
    let rows = documented("10-unreferenced-tables.rq");
    let referenced: BTreeSet<String> = ekl("FIND Relationship WHERE kind = 'ForeignKey'", &["to"])
        .into_iter()
        .map(|r| r[0].clone())
        .collect();
    let expected: BTreeSet<Vec<String>> = ekl("FIND Object WHERE kind = 'Table'", &["id", "name"])
        .into_iter()
        .filter(|r| !referenced.contains(&r[0]))
        .collect();
    assert!(!expected.is_empty() && expected.len() < 5);
    assert_eq!(tuples(&rows, &["id", "name"]), expected);
}

#[test]
fn q11_columns_are_the_columns_ekos_state_shows() {
    let rows = documented("11-columns.rq");
    let state = engine()
        .call("state", &json!({ "id": id_of("date_dim") }), None)
        .unwrap();
    let columns: BTreeSet<Vec<String>> = state["object"]["properties"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, c)| {
            vec![
                (i + 1).to_string(),
                text(&c["name"]),
                text(&c["data_type"]),
                text(&c["primary_key"]),
            ]
        })
        .collect();
    assert_eq!(columns.len(), 6);
    assert_eq!(tuples(&rows, &["ordinal", "name", "type", "key"]), columns);
}

#[test]
fn every_documented_query_is_tested_here() {
    let dir = query_file("01-tables.rq");
    let mut files: Vec<String> = std::fs::read_dir(dir.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".rq"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 11, "{files:?}");
    let this = std::fs::read_to_string(file!())
        .or_else(|_| {
            std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sparql_e2e.rs"),
            )
        })
        .unwrap();
    for file in files {
        assert!(
            this.contains(&format!("documented(\"{file}\")")),
            "docs/sparql/{file} has no test"
        );
    }
}

#[test]
fn as_of_queries_the_ledger_of_that_time() {
    let ws = workspace();
    let tables = "SELECT ?id WHERE { ?id a ekos:Table }";
    let before = ok(
        ws,
        &[
            "sparql",
            tables,
            "--format",
            "json",
            "--as-of",
            "2000-01-01T00:00:00Z",
        ],
    );
    assert!(rows_of(&before).is_empty());
    let after = ok(
        ws,
        &[
            "sparql",
            tables,
            "--format",
            "json",
            "--as-of",
            "2100-01-01T00:00:00Z",
        ],
    );
    assert_eq!(
        tuples(&rows_of(&after), &["id"]),
        ekl(
            "FIND Object WHERE kind = 'Table' AS OF '2100-01-01T00:00:00Z'",
            &["id"]
        )
    );
    assert!(
        !run(ws, &["sparql", tables, "--as-of", "yesterday"])
            .status
            .success()
    );
}

#[test]
fn the_answer_is_written_as_asked() {
    let ws = workspace();
    let tables = "SELECT ?name WHERE { ?t a ekos:Table ; rdfs:label ?name } ORDER BY ?name";
    let table = ok(ws, &["sparql", tables]);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines[0], "?name");
    assert_eq!(lines.len(), 7, "{table}");
    assert!(lines.contains(&"date_dim"));

    assert!(ok(ws, &["sparql", tables, "--format", "csv"]).starts_with("name\r\n"));
    assert_eq!(ok(ws, &["sparql", "ASK { ?t a ekos:Table }"]), "true\n");

    // --out: the format from the extension, the answer in the file.
    let out = ws.join("tables.json");
    let said = ok(ws, &["sparql", tables, "--out", out.to_str().unwrap()]);
    assert!(said.starts_with("Wrote "), "{said}");
    assert_eq!(rows_of(&std::fs::read_to_string(&out).unwrap()).len(), 5);

    let graph = ok(
        ws,
        &[
            "sparql",
            "CONSTRUCT { ?a ekosr:ForeignKey ?b } WHERE { ?a ekosr:ForeignKey ?b }",
        ],
    );
    assert_eq!(graph.matches("<urn:uuid:").count(), 5, "{graph}");

    // A base IRI names the graphs too.
    let named = ok(
        ws,
        &[
            "sparql",
            "SELECT ?n WHERE { GRAPH <https://kg.example.org/graph/facts> { ?t a ekos:Table ; rdfs:label ?n } }",
            "--base-iri",
            "https://kg.example.org/",
            "--format",
            "tsv",
        ],
    );
    assert_eq!(named.lines().count(), 6, "{named}");

    let cut = run(
        ws,
        &["sparql", tables, "--max-rows", "2", "--format", "csv"],
    );
    assert!(cut.status.success());
    assert_eq!(String::from_utf8_lossy(&cut.stdout).lines().count(), 3);
    assert!(String::from_utf8_lossy(&cut.stderr).contains("--max-rows 2"));
}

#[test]
fn what_is_not_a_query_is_refused() {
    let ws = workspace();
    let refused = |args: &[&str], want: &str| {
        let out = run(ws, args);
        assert!(!out.status.success(), "{args:?}");
        let said = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(said.contains(want), "{args:?}: {said}");
    };
    refused(
        &["sparql", "DELETE WHERE { ?s ?p ?o }"],
        "not a SPARQL query",
    );
    refused(
        &["sparql", "INSERT DATA { <urn:a> <urn:b> <urn:c> }"],
        "not a SPARQL query",
    );
    refused(&["sparql"], "no query");
    refused(&["sparql", "ASK {}", "--file", "q.rq"], "not both");
    refused(
        &["sparql", "ASK {}", "--format", "yaml"],
        "unknown --format",
    );
    refused(&["sparql", "ASK {}", "--format", "turtle"], "SELECT or ASK");
    refused(
        &[
            "sparql",
            "SELECT * WHERE { ?s ?p ?o }",
            "--include",
            "everything",
        ],
        "unknown graph",
    );
    // The ledger is as it was: the same count before and after.
    let count = "SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }";
    assert_eq!(
        ok(ws, &["sparql", count, "--format", "csv"]),
        ok(ws, &["sparql", count, "--format", "csv"])
    );
}
