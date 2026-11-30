# Devlog 363 — RDF reach and SKOS input (RFC 0270, R3 + R4)

**Date:** 2026-11-30
**PRs:** none (pushed to `main`)
**Branch:** main

---

## Summary

The last two phases of RFC 0270. R3 takes the RDF export to the places people and agents already
are: JSON-LD as a fourth format, an MCP tool (`ekos_rdf_export`) and the same read in the Python
package, a download on the console's graph page, and a table's columns written as nodes so a
SPARQL query can reach them. R4 is the one inbound path: `[semantics] ontology` reads a SKOS
vocabulary written in Turtle, and only its labels. With this the RFC's phases are all built;
what is left is the owner's (serving `ekos.ttl`, the article) and the follow-ups in its §14.

---

## R3 — reach

### What was built

| Component | What it is |
|---|---|
| `Format::JsonLd` | `ekos export rdf --format jsonld` / `.jsonld`: `oxjsonld`'s expanded form, the prefixes as `@context` |
| Column nodes | `map.rs::columns`: each named entry of a `columns` property is also a node (`ekos:hasColumn`, `ekos:columnOf`, `ekos:ordinal`, `ekos:dataType`, `ekos:notNull`, `ekos:primaryKey`, `ekos:unique`, `rdfs:comment`) |
| `ekos_read::rdf` | `dataset` (the whole export; the CLI export and `ekos sparql` call it) and `export` (narrowed and capped) |
| MCP `ekos_rdf_export` | `format`, `include`, `kinds`, `rel_kinds`, `names`, `match`, `as_of`, `max_objects`; in `SCOPED_TOOLS` and `mcp_policy` |
| Python | `Knowledge.rdf(...) -> RdfExport`, `KnowledgeAt.rdf`, `ekos.aio`; `READS` row `rdf_export` |
| Console | `GET /api/workspaces/<id>/rdf` (a file response) and the **RDF** link in the graph toolbar |
| `docs/sparql/11-columns.rq` | A table's columns in order, held equal to `ekos_state` |

### Implementation details worth remembering

- **JSON-LD is the same quads.** The test reads the file back with `oxjsonld`'s parser and
  compares with the N-Quads rows; `rdf-validate.sh` has Jena read it and count the graphs. The
  file is expanded JSON-LD (full IRIs, typed literals); a consumer compacts it with the context.
- **An `rdf:JSON` value is a typed string in JSON-LD, not `@json`.** A JSON-LD processor turns a
  native `@json` value into RDF by re-serialising it with RFC 8785 (JCS), which prints every
  number as an IEEE double: `18446744073709551615` would come back as `18446744073709552000`.
  The typed string converts to exactly the literal of the N-Quads file.
- **Column node ids.** UUID version 5 over `ekos-rdf:column:<owner id>:<name>`, so the node is
  the same in every export and no blank node is needed. Under a base IRI it is
  `<base>column/<id>`. A column node states no `ekos:kind` and is not in `ekos:objectCount`
  (a query counting `?o ekos:kind ?k` is unaffected); the description has `ekos:columnNodes`.
- **The cap of `ekos_rdf_export` is on what is written.** The first version cut the candidates
  by name before the mapping decided what to leave out, so with `max_objects = 2` a hidden
  hypothesis named `OpenOrders` took one of the two slots. `ekos_rdf_gen::is_written` is the
  mapping's own decision, exposed; what is left out is still handed to `build`, so
  `pending_review_omitted` stays true.
- **The console's file route is a plain link**, not a fetch: the browser streams the response to
  disk and the session cookie goes with it. The UI's `api()` helper reads JSON into memory,
  which is wrong for a 70 MB file.

### Decisions

- **One promotion, not a table of them.** The RFC asked for "a short reviewed table". `columns`
  is the one property every schema analyzer writes with the same keys (`name`, `data_type`,
  `not_null`, `primary_key`, `unique`, `description`). A second one needs the same check.
- **The literal stays beside the nodes.** The nodes carry six fields; the literal is the whole
  value. Dropping it would lose whatever else an analyzer puts in an entry.
- **The MCP tool is capped at 500 objects and narrowed by name or kind; the console route is the
  whole export.** An agent wants the part of the graph it is working on; a person downloading
  wants the file for a triple store.

---

## R4 — a SKOS vocabulary as input

### What was built

`Vocabulary::from_turtle` (`semantic/src/ontology.rs`) and the loader's choice by extension
(`commands/semantics.rs::load_vocabulary`): `.ttl`, `.turtle`, `.nt` are Turtle, anything else
YAML or JSON as before.

### Implementation details worth remembering

- A term is an IRI with a `skos:prefLabel`, else an `rdfs:label`. The label shown is the
  untagged one, else English, else the first by language tag — sorted, so statement order in the
  file does not change the result (a test reverses the file).
- The id is the IRI shortened with the longest prefix the file declares, when what remains is a
  plain local name; only prefixes in use are kept. That is what makes the SKOS file and the YAML
  list of the same terms equal as values, not only in the suggestions they give.
- Schemes, collections and blank nodes are not terms.
- **Nothing but labels is read.** A vocabulary's `skos:exactMatch` is its author's claim about
  two vocabularies; taking it would put a mapping in the ledger that no source of the project
  states.
- **RDF/XML is refused by extension before the file is opened.** The audit exception of R2
  rests on EKOS never reading XML as RDF; an `.rdf` thesaurus is the likeliest way someone
  would ask it to.

---

## Knowledge Captured

- **`oxjsonld::JsonLdSerializer::with_prefix` writes the context and still emits full IRIs.**
  The output is valid and exact, and a line of it is long. It is what the Oxigraph project's
  own tools write; compaction is the consumer's step.
- **JCS makes `@json` lossy for 64-bit integers.** Anything that must convert between JSON-LD
  and N-Quads without change keeps JSON as a typed string.
- **`oxttl::TurtleParser::prefixes()` is only complete after the parse**: it is read from the
  parser once the iterator is exhausted, which is why the loop is `for triple in
  parser.by_ref()` and not a `for` that consumes the parser.
- **Every workspace with its own lock file needs the `sha1` fix of devlog_362.**
  `tests/integration` kept `sha1 0.10.7` in its lock after the workspace manifest moved to
  0.11, so Oxigraph's `spareval` failed to compile there with the same `HashMarker` error —
  found by `cargo check --tests --locked` in that directory, not by `cargo test --workspace` in
  `ekos/`. `cargo update -p sha1@0.10.7 --precise 0.11.0` in the directory fixes it. The
  out-of-tree repositories that build EKOS crates by `rev` (ekos-lakehouse, ekos-binary) will
  need the same when they move their pin. `scripts/audit.sh` only checks that a lock is not
  stale; it does not compile.
- **CI's "Build & Test" job ran out of disk on this push** ("No space left on device", and
  then no log at all — the annotation on the check run is the only place it says so:
  `gh api repos/<owner>/<repo>/check-runs/<job id>/annotations`). The cached `ekos/target` was
  restored under the fallback key after each `Cargo.lock` change and grew with every change;
  two lock changes in a day (Oxigraph, then `oxjsonld`) filled the runner. The job now builds
  with `line-tables-only` debug information, removes the runner's unused toolchains first,
  starts a new line of cache keys (`-v2-`), and prints the disk left at the end. SonarCloud's
  coverage job, which runs the same tests, passed on the same commit.
- **A per-crate test count hides a failure when the summary is summed with `awk`**: the line
  `test result: FAILED. 9 passed; 1 failed` has its numbers one field later than the `ok` line.
  Grep for `^test result: FAILED` and `^test .* FAILED`.
- **`gh run list --commit` needs the full SHA.** With the short one it returns nothing, and a
  loop waiting for "no run in progress" then ends at once or never.
- Two guards fired as designed: `the_python_engine_answers_as_the_mcp_tools_do` (the count of
  compared reads) and `every_read_in_the_table_answers_on_a_real_ledger` (a new `READS` row
  needs a line there).

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/rdf-gen/src/write.rs`, `read.rs`, `Cargo.toml` | `Format::JsonLd` through `oxjsonld`; `rows` reads JSON-LD |
| `ekos/crates/rdf-gen/src/map.rs`, `iri.rs`, `lib.rs`, `ekos.ttl` | Column nodes, eight fixed terms, `is_written`, `Iris::column`; vocabulary regenerated |
| `ekos/crates/rdf-gen/tests/mapping.rs` | JSON-LD round trip; column nodes; a hypothesis's columns stay in claims |
| `ekos/crates/read/src/rdf.rs` | New: `dataset`, `export`, `includes` |
| `ekos/crates/cli/src/commands/export_rdf.rs`, `mcp.rs`, `app.rs` | The export reads through `ekos-read`; tool `ekos_rdf_export`; `--format jsonld` |
| `ekos/crates/python/src/engine.rs`, `python/ekos/*`, `python/tests/test_embedded.py`, `docs/python-api.md` | `rdf_export` read, `Knowledge.rdf`, `RdfExport` |
| `ekos/crates/semantic/src/ontology.rs`, `Cargo.toml` | `Vocabulary::from_turtle` and its tests |
| `ekos/crates/cli/src/commands/semantics.rs`, `compiler-core/src/config.rs` | The loader by extension, RDF/XML refused; the option's description |
| `ekos/crates/cli/tests/rdf_e2e.rs`, `sparql_e2e.rs`, `docs/sparql/11-columns.rq` | JSON-LD end to end; the eleventh query |
| `web/api/app/routes/sparql.py`, `readproc.py`, `mcp_policy.py`, `tests/test_sparql.py` | `GET …/rdf`; allowlist row; policy row |
| `web/ui/src/pages/Graph.tsx`, `graph-export.ts`, `graph-export.test.ts` | The RDF link and its URL helper |
| `scripts/rdf-validate.sh` | JSON-LD validated and counted in Jena; eleven queries |
| `.github/workflows/ci.yml` | Build & Test: smaller debug information, disk freed first, new cache keys |
| `tests/integration/Cargo.lock`, `benchmark/Cargo.lock` | Refreshed; `sha1` unified in the integration workspace |
| `docs/rdf.md`, `docs/REFERENCE.md`, `docs/python.md`, `docs/generated/ekos-self-documentation.html`, `CHANGELOG.md` | JSON-LD, columns, agents and Python, the SKOS input |
| `ekos/docs/rfcs/0270-rdf-export.md`, `TODO.md`, `CLAUDE.md` | §12–§14, R3 and R4 ticked |
