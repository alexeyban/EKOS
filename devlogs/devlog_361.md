# Devlog 361 — RDF export: the ledger as an RDF 1.1 dataset (RFC 0270, R0 + R1)

**Date:** 2026-11-29
**PRs:** none (local branch merged to `main`)
**Branch:** rfc-0270-rdf-export → main (merged)

---

## Summary

`ekos export rdf` writes a compiled ledger as an RDF 1.1 dataset — objects, relationships and
the evidence each was derived from — as N-Quads, TriG or Turtle, so a team that already runs a
triple store can load an EKOS ledger and query it in SPARQL. It is a rendering target: a new pure
crate, `ekos-rdf-gen`, over KIR; the ledger, the indexes and `commit` are untouched. RFC 0270 was
written against the RFC texts, so this session first checked its nine open assumptions against
the code (R0), measured the mapping on two real ledgers, changed the mapping in five places, and
then built R1. SPARQL (R2), JSON-LD / MCP / Python (R3) and reading SKOS vocabularies (R4) are
not built.

---

## RFC 0270 R0 — the spike

### Problem / motivation

The RFC's §8 lists nine things "to verify before R1, not assumed here": the current fields of
the KIR types, how many ids are still random, whether table columns are objects, which function
gates reads, whether the serializer crates are acceptable, and the size of a real export.

### What was measured

`ekos export rdf --include claims,provenance`, release build:

| Ledger | Objects | Relationships | Evidence | Quads | N-Quads | Time | Peak memory |
|---|---|---|---|---|---|---|---|
| LedgerSMB | 22,931 | 20,419 + 85 pending | 11,623 | 422,572 | 70.4 MB | 10.0 s | 338 MB |
| EKOS (this repository) | 16,670 | 32,893 + 15 pending | 13,421 | 493,762 | 92.3 MB | 11.7 s | 458 MB |

- **Random ids:** 8.5% (LedgerSMB) and 19.9% (EKOS) of exported ids — every one an evidence
  record written before evidence ids became content-derived (issue #10). No object or
  relationship id is random.
- **`rdf:JSON` share of property values:** 2.5% and 7.7%. A table's `columns` is one of them:
  columns are a property, not objects.
- **Relationships with a missing end:** 566 and 740 (`OwnedBy`, `CoupledWith`) point at objects
  the ledger no longer returns. They are left out and counted.
- Two exports of one ledger were byte-identical.
- TriG of LedgerSMB (facts + provenance): 27.6 MB against 70.2 MB of N-Quads.

### Decisions

Go, with five changes to the RFC's §3, recorded in the RFC's new §10:

1. Relationship kinds have no registry in the code (`custom_kinds::REGISTRY` is object kinds
   only), so every relationship kind is its own name under `ekosr:` — one namespace, not two.
2. `KirEvidence` has no extractor name and no source artifact id (they are in the audit trail,
   per write). `ekos:extractor` / `ekos:sourceArtifact` are not written; `ekos:column` is.
3. A relationship with an end that is pending review is itself a claim (a node in
   `graph/claims`, no plain edge). The RFC's rule covered only the relationship's own status,
   which would have put "hypothesis → table" edges into `graph/facts`.
4. The export's description names no ledger path.
5. `--include` is the whole set of optional graphs (`claims,provenance`, `claims`, `none`), not
   an addition to a default.

---

## RFC 0270 R1 — the export

### What was built

| Component | What it does |
|---|---|
| `crates/rdf-gen` (`ekos-rdf-gen`) | Pure. `iri.rs` (namespaces, percent-encoding, `Iris` for the base IRI), `term.rs` (`Quad`, `Term`, the six datatypes, canonical JSON), `map.rs` (which graph a thing goes to, what is said about it, `Stats`), `write.rs` (N-Quads / TriG / Turtle through `oxttl`), `read.rs` (an export read back as rows, for checks), `vocab.rs` (the vocabulary) |
| `crates/rdf-gen/ekos.ttl` | The generated vocabulary, checked in; a test fails when it is stale |
| `commands/export_rdf.rs` | `ekos export rdf`: reads objects, relationships and the evidence the export needs through the store the CLI opened, writes the file, prints what was written and left out |
| `[rdf]` in `ekos.toml` | `base-iri`, `include` |
| `scripts/rdf-validate.sh`, `.github/workflows/rdf.yml` | Apache Jena: `riot --validate` on every format and the vocabulary, a TDB2 load, per-graph counts and one of the documented queries in SPARQL; TPC-DS fixture and LedgerSMB |
| `docs/rdf.md` | The mapping tables, the promises, example queries |

Tests: 31 in `crates/rdf-gen/tests/mapping.rs` (one per mapping rule, the abstract-syntax
property over generated ledgers, determinism under reordered input, reading back), four in
`crates/cli/tests/rdf_e2e.rs` through the binary (formats, stated counts, byte-identical after
an unchanged re-commit, a planted unconfirmed `SameAs`, `--as-of` against `graph export`), and
one in `crates/cli/tests/read_scope.rs` (a restricted reader's export).

### Implementation details worth remembering

- **Two passes over the selection.** `evidence_needed` runs the same classification as `build`
  and returns the evidence ids of what will be exported; the CLI reads exactly those. The reader
  trait has no "all evidence" call, and under a read scope `get_evidence` answers only for
  evidence a visible object lists.
- **The description is built last and written first.** It states each graph's quad count, so it
  is made after the body is sorted and deduplicated, then placed in front (the default graph).
- **Sorting is by (graph, subject, `rdf:type` first, `rdfs:label` second, predicate, object)**,
  which makes TriG group naturally and N-Quads diff well. No canonicalisation algorithm is
  needed because there are no blank nodes.
- **`--read-scope` is accepted** for `export rdf` (it was `mcp serve`, `ekl` and `query` only):
  the command reads nothing but the store.
- **Without `--out` the dataset is on stdout**, so the command is in `emits_machine_output`
  and its logs go to stderr.
- Memory: subjects and predicates are `Arc<str>`; fixed predicates and property-key IRIs are
  made once per export.

### Decisions (alternatives considered, why this choice)

- **`oxrdf` + `oxttl` for writing**, not a hand-written N-Quads writer: MIT/Apache-2.0, MSRV
  1.87, four crates. The tests parse with the same project's parser, which proves less than a
  second implementation — hence Jena in CI.
- **A claims-graph object's suggestions**: `mapping_suggestions` is written to `graph/claims`
  whatever the standing of the object carrying it, as `ekos:suggestedMapping` literals (the ids
  are CURIEs of other vocabularies; making IRIs of them would be inventing).
- **Evidence links without the provenance graph**: kept. An IRI need not resolve, and the link
  costs one quad.

---

## Knowledge Captured

- **`KirEvidence` is `id`, `location`, `fragment`, `confidence`, `created_at`.** The extractor
  and the source artifact of a write are in `KnowledgeReader::audit_trail`, per object, not on
  the evidence.
- **There is no registry of relationship kinds.** Most are built from constants, so a source
  scan for `RelationshipKind::Custom("…")` literals finds 24 of them and misses the rest.
- **The ledger returns relationships whose end it no longer returns** (hundreds on both real
  ledgers). `graph export` drops them silently by its "both ends survived" filter; the RDF
  export counts them.
- **`oxttl` 0.2 API:** `NQuadsSerializer::new().for_writer(w)` / `serialize_quad` / `finish()`
  returns the writer (no `Result`); `TriGSerializer` and `TurtleSerializer` take
  `.with_prefix(name, iri)?` and `finish()` returns `io::Result`. Parsers:
  `NQuadsParser::new().for_slice(text)`.
- **A percent-encoding is injective only if `%` itself is always encoded.** The test's alphabet
  holds `%`, `2`, `0`, ` ` and `F` so that an escape and a literal that looks like one collide if
  the rule is wrong.
- **RFC 3987 does not allow private-use characters or noncharacters in a fragment**; `oxiri`
  rejects them. `is_ucschar` in `iri.rs` is the allowed set.
- **Running Apache Jena on the development machine was refused by the session's permission
  rules** (a downloaded binary). The Jena checks were written but first run in CI.
- **Jena's `riot --validate` warns on U+FFFD inside a string and then exits non-zero.** Two
  LedgerSMB evidence fragments hold it (a source file that is not valid UTF-8, read lossily).
  The literal is legal RDF; `rdf-validate.sh` counts that one warning and fails on any other.
  The first CI run passed TPC-DS (three formats, TDB2 load, 444 quads counted in SPARQL as
  stated) and stopped on this.
- **`[rdf] include`** without `provenance` drops the evidence records but not the links to them.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0270-rdf-export.md` | The RFC, accepted; §10 with the §8 findings, the R0 numbers and the five differences |
| `ekos/crates/rdf-gen/**` | New crate: mapping, serialisation, vocabulary, `ekos.ttl`, tests |
| `ekos/Cargo.toml`, `ekos/Cargo.lock` | Workspace member and dependency; `oxrdf`, `oxttl`, `oxiri`, `oxilangtag` |
| `ekos/crates/cli/src/commands/export_rdf.rs` | `ekos export rdf` |
| `ekos/crates/cli/src/app.rs` | The subcommand, its dispatch, `--read-scope` allowed, stdout kept for the dataset |
| `ekos/crates/cli/src/commands/catalogue.rs`, `mod.rs` | Catalogue row (`read`), module |
| `ekos/crates/cli/Cargo.toml` | `ekos-rdf-gen`; `oxrdf` / `oxttl` for the tests |
| `ekos/crates/compiler-core/src/config.rs` | `RdfConfig` (`[rdf]`) |
| `ekos/crates/cli/tests/rdf_e2e.rs`, `read_scope.rs` | End-to-end and scope tests |
| `ekos/crates/cli/tests/common/mod.rs`, `ossie_e2e.rs` | The TPC-DS workspace helpers both end-to-end suites use, moved out of `ossie_e2e.rs` |
| `tests/integration/Cargo.lock` | Refreshed for the new crates |
| `scripts/rdf-validate.sh`, `.github/workflows/rdf.yml` | Apache Jena validation |
| `scripts/publish-crates.sh` | `ekos-rdf-gen` in the publish order |
| `docs/rdf.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | Guide, reference section, capabilities page |
| `CLAUDE.md`, `TODO.md` | Crate map row, highest RFC and devlog numbers; roadmap |
