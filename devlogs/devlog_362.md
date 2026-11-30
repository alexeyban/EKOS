# Devlog 362 — SPARQL over the ledger: `ekos sparql` (RFC 0270, R2)

**Date:** 2026-11-30
**PRs:** none (pushed to `main`)
**Branch:** main

---

## Summary

`ekos sparql` answers a SPARQL 1.1 query over a compiled ledger without a triple store. Each run
builds the RDF export of R1 in memory and hands the query to the Oxigraph project's engine, so
the rules of the export — what is pending review is never a plain edge, a rejected item is not
there, a read scope limits what is seen — hold for a query without a second mapping. The web
console serves the same at `/api/workspaces/<id>/sparql`. R2's exit bar was ten documented
queries that return what the matching EKL query or MCP read returns; they are files in
`docs/sparql/`, tested against those reads, and CI runs each in Apache Jena and in `ekos sparql`
and compares the rows. R3 (JSON-LD, MCP, Python, promotions) and R4 (SKOS input) are not built.

---

## RFC 0270 R2 — SPARQL

### Problem / motivation

R1 gave a file for a team that runs a triple store. Someone who knows SPARQL and has no store
still could not ask the ledger a question in it (the RFC's problem P2).

### What was built

| Component | What it is |
|---|---|
| `ekos-rdf-gen::sparql` (feature `sparql`) | `Engine::load(&Dataset)`, `Engine::query(text, Limits) -> Answer`, `write_answer` (table, W3C JSON / CSV / TSV / XML, Turtle, N-Triples) |
| `ekos sparql` | `commands/sparql.rs`; query as an argument, `--file` or `-`; `--format`, `--out`, `--as-of`, `--include`, `--base-iri`, `--timeout`, `--max-rows`; class `read`; accepts `--read-scope` |
| Console endpoint | `routes/sparql.py`: `GET` / `POST /api/workspaces/<id>/sparql`, format by `Accept`, action `read` |
| `docs/sparql/01…10.rq` | The ten documented queries, portable: own prefixes, named graphs |
| `crates/cli/tests/sparql_e2e.rs` | Each query against EKL, `ekos_dependents`, `ekos_impact` or `ekos_state` on the TPC-DS fixture; `--as-of`, formats, refusals |
| `scripts/rdf-validate.sh` | Each query in Jena TDB2 and in `ekos sparql`: the rows must be equal |

### Implementation details worth remembering

- **The store holds the export's quads and nothing else.** `Engine::load` iterates
  `Dataset::quads` through the same `oxrdf` conversion the writers use (`write::Refs`).
- **The default graph of a query is the description plus `graph/facts`.** SPARQL has no name for
  a store's default graph, and in an EKOS export that graph holds only the description. Left
  alone, `?t a ekos:Table` would match nothing; with Oxigraph's "union of all graphs" it would
  also match objects in `graph/claims`. `QueryDatasetSpecification::set_default_graph` takes a
  list of graphs, and it is set only when `is_default_dataset()` — a query with its own `FROM`
  keeps the dataset it names.
- **The documented queries name their graphs anyway.** A file that relies on EKOS's default graph
  gives another answer in Jena or GraphDB. The shorthand is for typing a query at a terminal.
- **Read-only without a check of our own.** `SparqlEvaluator::parse_query` is the query grammar;
  `INSERT DATA`, `DELETE WHERE`, `CLEAR`, `LOAD`, `DROP` are syntax errors. `SERVICE` fails at
  evaluation because the `http-client` feature is off.
- **The console passes the query after `--`.** `readproc._check_sparql` accepts fixed flags in a
  fixed order, then `--`, then one argument. A body of `--read-scope /etc/passwd` reaches the
  CLI as a query and is a syntax error.

### Decisions

- **In the core, on by default** (the RFC's decision 9.4 was "core, feature-gated, if the
  footprint is acceptable"). Oxigraph without default features is pure Rust; the release binary
  grows from 81.3 MB to 84.1 MB. A command that exists in some builds and not in others would
  need the catalogue, the console form and the Python package to know about builds, so the
  command is always there and a build without the feature says it has no engine.
- **No store between queries.** A cache on disk would be a second copy of the ledger with its own
  staleness, and a server process is the console's business. Each query pays for the export
  (12.4 s on EKOS's own ledger with evidence, 4.6 s with `--include none`); the guide says to
  load a store for many queries.
- **The engine lives in `ekos-rdf-gen` behind a feature, not in a new crate.** It needs the
  crate-private quad conversion, and a crate of one module would be published and versioned
  for nothing.

---

## Knowledge Captured

- **Oxigraph's cancellation token does not bound a query.** The token is checked when the
  evaluator reads a quad from the store. A cross product of pattern results that are already in
  memory reads nothing: a six-way product over 63 quads kept running for a minute after
  `cancel()`. A time limit that must hold needs the query on its own thread and a
  `recv_timeout`; the thread is abandoned (it ends at its next read, or with the process).
  `Store` is a cheap clone and the prepared query is `Send`, so this is a dozen lines.
- **`sha1` / `sha2` / `md-5` must agree on `digest`.** `spareval` asks for each as
  `>=0.10, <0.12`. With `sha1 0.10` already in the lock file (the marketing crate) and `sha2
  0.11` too (lopdf, postgres-protocol), Cargo gave `spareval` the old `sha1` and the new `sha2`,
  and it failed to compile with "the trait `HashMarker` is not implemented". `cargo update -p
  sha1 --precise 0.11.0` refuses while a workspace crate wants `^0.10`. The fix was to move the
  workspace's `sha1` to 0.11 and `hmac` to 0.13 (`KeyInit` must now be imported for
  `new_from_slice`), then `cargo update -p sha1@0.10.7 --precise 0.11.0`.
- **Oxigraph 0.5 brings `quick-xml` 0.37 and two RustSec advisories with it**
  (RUSTSEC-2026-0194 / -0195, XML reading). `sparesults` is a hard dependency of `spareval`, so
  no choice of features or of a lower-level crate avoids it, and a lock file lists optional
  dependencies, so gating the feature off does not clear the audit either. Upstream main is on
  0.42, unreleased. The owner chose a narrow exception: `scripts/audit.sh` ignores the two ids
  only while the old `quick-xml` is 0.37, is used by `sparesults` and `oxrdfxml` alone, and
  Oxigraph is 0.5.x — the guard was tested against three altered lock files. EKOS calls only
  the XML writer.
- **`cargo tree -i <pkg>` shows default features only.** It said `sha1 0.10.7` had no other
  dependent while `spareval` (behind a feature) was still locked to it.
- **`Store::extend` takes `Into<Quad>`, not `QuadRef`**: `QuadRef::into_owned()` per quad. For
  500,000 quads the copy is not what costs — reading the ledger is.
- **SPARQL CSV is the one result format two engines write identically** (plain values, CRLF);
  JSON and TSV differ in whitespace and typed-literal spelling. The Jena comparison sorts CSV.
- **A background command that stashes the work tree makes every tracked file read-only for its
  duration.** The size measurement (`git stash`, build, `git stash pop`, build) ran for six
  minutes; edits to tracked files in that window would have collided with the pop.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/rdf-gen/src/sparql.rs` | New: `Engine`, `Limits`, `Answer`, `ResultFormat`, `write_answer`, `SparqlError` |
| `ekos/crates/rdf-gen/src/write.rs`, `lib.rs`, `Cargo.toml` | `Refs` shared with the engine; module and optional `oxigraph` behind `sparql` |
| `ekos/crates/rdf-gen/tests/sparql.rs` | 12 tests: default graph, claims by graph only, updates refused, `SERVICE`, time limit, `max_rows`, every format |
| `ekos/crates/cli/src/commands/sparql.rs` | New: `ekos sparql` |
| `ekos/crates/cli/src/app.rs`, `commands/catalogue.rs`, `commands/mod.rs`, `Cargo.toml` | The command, its catalogue row (`read`), `--read-scope` accepted, feature `sparql` in the defaults |
| `ekos/crates/cli/tests/sparql_e2e.rs` | 14 tests: the ten queries against EKL / MCP reads, `--as-of`, formats, refusals |
| `ekos/crates/cli/tests/read_scope.rs` | A query for every statement in every graph leaks nothing a scope hides |
| `ekos/Cargo.toml`, `Cargo.lock`, `crates/marketing/src/oauth1.rs` | `hmac` 0.13, `sha1` 0.11; Oxigraph's crates |
| `docs/sparql/*.rq` | The ten documented queries |
| `web/api/app/routes/sparql.py`, `readproc.py`, `main.py`, `tests/test_sparql.py` | The console endpoint, its argv check, its tests |
| `scripts/rdf-validate.sh`, `.github/workflows/rdf.yml` | The ten queries in Jena against `ekos sparql` |
| `scripts/audit.sh` | The self-expiring exception for `quick-xml` 0.37 under Oxigraph 0.5 |
| `docs/rdf.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | SPARQL section, the query table, the console endpoint |
| `ekos/docs/rfcs/0270-rdf-export.md`, `TODO.md`, `CLAUDE.md` | §11 (R2 as built), R2 ticked, crate-map and commands |
