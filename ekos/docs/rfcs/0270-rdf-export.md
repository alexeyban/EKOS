# RFC 0270 — RDF export: the ledger as an RDF 1.1 dataset

**Status:** Accepted (2026-11-29); R0 and R1 done (devlog_361), R2 done (2026-11-30, devlog_362), R3 and R4 done (2026-11-30, devlog_363), follow-ups of §14 done (devlog_364) · **Target:** R1 in the release after 1.7.0
**Depends on:** RFC 0003 (KIR), RFC 0029 (identity candidates), RFC 0047 (claims, validity), RFC 0134
(`as_of`), RFC 0136 (id determinism), RFC 0137 (evidence provenance), RFC 0170 (business semantics,
LinkML), RFC 0172 (ConflictingEvidence), RFC 0186 (command catalogue), RFC 0245 (Ossie — the export
precedent), RFC 0269 (Python package)
**Written against:** the RFC texts and devlogs up to devlog_359 (latest release v1.6.1), **not** against
the code at a commit. Every statement about a type's current fields is listed in §8 to be checked before
R1 starts. The number assumes nothing has taken 0270 since RFC 0269.
**Checked against the code on 2026-11-29:** §10 holds the result of every §8 item, the R0 numbers and
the five places where R1 differs from the text below. Where §3 and §10 disagree, §10 is what was built.
**Spec:** W3C RDF 1.1 Concepts and Abstract Syntax (https://www.w3.org/TR/rdf11-concepts/), N-Quads,
TriG, Turtle, PROV-O.

## 1. Problem

EKOS exports its knowledge as LinkML (RFC 0170), Apache Ossie (RFC 0245), dbt and dbt-semantic, and a
JSON graph (RFC 0127). None of them is RDF, so:

| # | What is missing | Where it shows |
|---|---|---|
| P1 | A team that already runs a triple store (GraphDB, Stardog, Neptune, Jena, Oxigraph) cannot load an EKOS ledger into it | Enterprise knowledge-graph teams; the "Enterprise AI Teams" offer |
| P2 | No standard query language over the ledger. EKL and the MCP tools are EKOS's own | Anyone who knows SPARQL and nothing about EKOS |
| P3 | LinkML can generate RDF/OWL/SHACL, but only for the **schema** of business semantics, and only for reviewed items. The compiled graph itself (objects, relationships, evidence) has no RDF form | `ekos export linkml` |
| P4 | Object and relationship ids are not addressable outside EKOS | Cross-references from other graphs, catalogues, wikis |

What EKOS already has that makes this cheap: an entity–attribute–value fact model, deterministic
content-scoped ids, one evidence model, an `as_of` read, and three export crates built as pure renderers
over KIR.

## 2. What "RDF-compliant" means here

RDF 1.1 Concepts states that implementations cannot conform to it directly; they conform to
specifications that reference it. This RFC therefore defines conformance as three checkable properties:

1. **Syntax.** Every file `ekos export rdf` writes is accepted by an independent parser as N-Quads 1.1,
   TriG 1.1 or Turtle 1.1 (§6).
2. **Abstract syntax.** Every subject is an IRI, every predicate an IRI, every object an IRI or a
   literal with a datatype IRI; every IRI is absolute. No blank nodes are produced.
3. **No change of meaning.** A hypothesis in the ledger is not a fact in the export (§3.6).

SPARQL (R2) is a separate, later claim. OWL reasoning is not claimed at all (§7).

## 3. Design

### 3.1 Shape

```
ekos export rdf [--format nquads|trig|turtle] [--out FILE] [--as-of RFC3339]
                [--include claims,provenance] [--kinds …] [--rel-kinds …] [--base-iri IRI]
        │
        ▼
open_store (read-only)  ──►  objects / relationships / evidence, as of T
        │
        ▼
ekos-rdf-gen  (crates/rdf-gen/, pure rendering over &KirObject / &KirRelationship / &KirEvidence,
        │      zero I/O — the shape of ekos-docs-gen and ekos-dbt-gen)
        ▼
quads, sorted  ──►  serializer
```

Three rules:

1. **A rendering target, not a storage change.** The ledger, KIR and the indexes are untouched. No RDF
   store becomes a dependency of `commit`.
2. **Same read gates as every other read.** The export goes through the read path that applies role
   restrictions, the licence gate and masking today. It must not become a way around them (§8.6).
3. **Deterministic.** Quads are sorted before writing. An unchanged ledger exported twice with the same
   options gives byte-identical N-Quads. Since there are no blank nodes, no RDF canonicalisation
   algorithm is needed.

### 3.2 IRIs

| Thing | IRI | Note |
|---|---|---|
| Object, relationship, evidence | `urn:uuid:<KirId>` by default | Globally unique, claims no host. With `--base-iri https://kg.example.com/ekos/` or `[rdf] base-iri`: `<base>object/<id>`, `<base>relationship/<id>`, `<base>evidence/<id>` |
| Vocabulary | `https://ekos.dev/ns#` (prefix `ekos:`) | Classes and fixed properties (§3.7) |
| Object kind, built in or registered | `ekos:<Kind>` | `ObjectKind::Table` → `ekos:Table`; `Custom("TransformNode")` registered in `custom_kinds` → `ekos:TransformNode` |
| Object kind, not registered | `https://ekos.dev/ns/custom#<pct-encoded name>` | An extension's or a project's own kind; never silently merged into `ekos:` |
| Relationship kind | `https://ekos.dev/ns/rel#<Kind>` (prefix `ekosr:`) | `ForeignKey`, `FeedsInto`, `Calls`, `Disputes`, … same registered / unregistered rule |
| Property key | `https://ekos.dev/ns/prop#<pct-encoded key>` (prefix `ekosp:`) | `properties["node_type"]` → `ekosp:node_type` |
| Named graphs | `<base or urn:ekos:>graph/<name>` | §3.5 |

Names are percent-encoded per RFC 3987 where a character is not allowed in an IRI. The mapping is
injective: two different keys never give one IRI.

Ids are stable only as far as RFC 0136 made them deterministic. An id that is still a v4 UUID changes
on re-compile, and so does its IRI. R0 measures how many such ids a real ledger has (§8.2).

### 3.3 Objects

```
<obj>  a                    ekos:Table ;
       rdfs:label           "orders" ;
       ekos:kind            "Table" ;
       ekosp:schema         "public" ;
       ekos:firstSeen       "2026-10-03T09:12:44Z"^^xsd:dateTime ;
       prov:wasDerivedFrom  <evidence-1> , <evidence-2> .
```

Property values (`serde_json::Value`):

| JSON | RDF |
|---|---|
| string | `xsd:string` literal. No language tag: EKOS does not know the language |
| boolean | `xsd:boolean` |
| integer | `xsd:integer` |
| other number | `xsd:double` |
| null | no triple |
| array or object | one literal with datatype `rdf:JSON`, the value in canonical JSON (sorted keys — `compute_content_id`'s canonicalisation) |

Arrays are not turned into repeated triples (order would be lost) or `rdf:List` (blank nodes). The cost
is stated plainly: a nested value is opaque to SPARQL. Properties worth querying get a real mapping in
R3 ("promotions", a short reviewed table: e.g. a table's columns as nodes), not a guess now.

Literal text is written as it is stored. Evidence fragments are source text and are **not** normalised
to NFC, although RDF 1.1 says lexical forms SHOULD be: fidelity to the source wins, and the choice is
documented in the export's metadata.

### 3.4 Relationships and evidence

An RDF triple has no identity, and a `KirRelationship` has an id, properties, evidence, a status and a
validity window. Each relationship is therefore written twice:

```
# 1. the plain edge — what a SPARQL traversal wants
<from>  ekosr:ForeignKey  <to> .

# 2. the relationship as a node — everything the edge cannot carry
<rel>   a                    ekos:Relationship ;
        ekos:from            <from> ;
        ekos:to              <to> ;
        ekos:relationshipKind ekosr:ForeignKey ;
        ekos:validFrom       "…"^^xsd:dateTime ;      # RFC 0047, when set
        ekosp:…              … ;
        prov:wasDerivedFrom  <evidence-7> .
```

Evidence, one node per `KirEvidence`:

```
<evidence-7>  a                ekos:Evidence , prov:Entity ;
              ekos:sourcePath  "sql/Pg-database.sql" ;
              ekos:line        412 ;
              ekos:fragment    "REFERENCES entity(id)" ;
              ekos:confidence  "0.95"^^xsd:double ;
              ekos:extractor   "SqlAnalyzer" ;
              ekos:sourceArtifact "<artifact id>" .
```

`ekos:sourcePath` is a string, not a `file:` IRI: paths are relative to a source root and name no host.

Provenance is exported at the granularity the ledger has: per object and per relationship, not per
property. The export does not claim finer provenance than EKOS records.

Classic RDF reification (`rdf:Statement`) is rejected: four triples per statement, poor tool support,
and nothing it gives that the relationship node does not.

### 3.5 Named graphs

A dataset of fixed graphs, chosen by status rather than by source:

| Graph | Contains | Written |
|---|---|---|
| default graph | The export's own description: ledger path id, `as_of`, EKOS version, options, counts per graph, the statement about NFC | always |
| `graph/facts` | Objects, plain edges and relationship nodes that are not pending review | always |
| `graph/provenance` | Evidence nodes | `--include provenance` (default on) |
| `graph/claims` | Relationship nodes and objects with `status: unconfirmed`. **No plain edge** | `--include claims` (default off) |

Alternatives, and why not:

| Option | Verdict |
|---|---|
| One graph per evidence | Evidence is many-to-many with objects (`evidence: Vec<KirId>`): a fact with three evidences would be asserted in three graphs, and counting triples would stop meaning anything |
| One graph per source file or artifact | Same many-to-many problem for merged objects; useful as a **filter** (`--kinds`, path prefix), not as graph structure |
| One graph per commit | The ledger is append-only and the graph monotonic; per-commit graphs repeat almost everything or need deltas, which RDF 1.1 does not define. `--as-of` gives any snapshot instead, and `ekos:firstSeen` carries the time |
| No named graphs (Turtle only) | Hypotheses and facts would share one graph. Allowed only as the explicit `--format turtle`, which writes `graph/facts` alone and says so in a comment header |

RDF 1.1 does not say that a graph name denotes its graph, and some stores do not keep empty named
graphs. The export never relies on either: the default graph describes each graph by IRI with a count,
and a count of zero is written as a triple, not as an empty graph.

### 3.6 Hypotheses stay hypotheses

The rule RFC 0029 set for traversal (`is_pending_review()`), applied to a new output:

| Ledger | Export |
|---|---|
| Relationship or object with `status: unconfirmed` | Only in `graph/claims`, only as a node, with `ekos:status "unconfirmed"` and its confidence. No plain edge anywhere |
| `status: rejected` | Not exported |
| `Custom("SameAs")`, any status | `ekosr:SameAs` on confirmed ones. **Never `owl:sameAs`**: the ledger itself does not merge the two objects even when the match is confirmed, and `owl:sameAs` would make every reasoner merge them |
| Business semantics (RFC 0170) `hypothesis` / `needs_review` | In `graph/claims`; `confirmed` in `graph/facts`. The same default as `ekos export linkml`: nothing unreviewed leaves as a fact by accident |
| `ConflictingEvidence` (RFC 0172) | An ordinary object in `graph/facts` (the disagreement is observed, not guessed) with its `ekosr:Disputes` edge; `claims` as an `rdf:JSON` literal in R1 |
| Ontology mapping suggestions (RFC 0170) | `ekos:suggestedMapping` in `graph/claims`. Never `skos:exactMatch` or `owl:equivalentClass` |
| `Unmapped` transform nodes | Exported like any object, `ekosp:node_type "Unmapped"` with `raw` and `reason` |

### 3.7 The vocabulary

`ekos.ttl`, generated from the kind registry and the relationship kinds, never written by hand, and
checked in so a change shows in review:

- classes: one per registered object kind, plus `ekos:Relationship`, `ekos:Evidence`;
- fixed properties: `ekos:kind`, `ekos:from`, `ekos:to`, `ekos:relationshipKind`, `ekos:status`,
  `ekos:confidence`, `ekos:firstSeen`, `ekos:validFrom`, `ekos:validUntil`, `ekos:sourcePath`,
  `ekos:line`, `ekos:fragment`, `ekos:extractor`, `ekos:sourceArtifact`, `ekos:suggestedMapping`;
- each with `rdfs:label` and `rdfs:comment` taken from the registry's own description.

RDFS only. No domain or range axioms on `ekosp:` properties, no OWL restrictions, and no alignment to
any external ontology: RFC 0170's decision ("inventing ontology URIs would be fabricating") holds. The
`ekos:` namespace is EKOS's own and is not covered by that decision. PROV-O is used for two terms
(`prov:wasDerivedFrom`, `prov:Entity`), `rdfs:` for labels.

Whether `https://ekos.dev/ns` actually serves the file is the owner's call (§9). The export is valid
either way: an IRI does not have to resolve.

### 3.8 Serializer

`oxrdf` and `oxttl` (the Oxigraph project's term and syntax crates) for both writing and the tests'
parsing, if R0 confirms licence, MSRV and `cargo deny` (§8.4). The fallback is a hand-written N-Quads
writer (escaping is a page of code) with `oxttl` as a dev-dependency only, and TriG deferred.

N-Quads is the default: line-based, streamable, sortable, diffable. TriG is the readable form with
prefixes. Turtle is facts only (§3.5).

### 3.9 Command, catalogue, config

- `ekos export rdf` beside `export linkml | ossie | dbt-semantic` in `commands/export.rs`; class `read`
  in the catalogue (RFC 0186), so the console's Commands tab offers it with a generated form.
- `[rdf]` in `ekos.toml`: `base-iri`, `include`. `deny_unknown_fields` as everywhere.
- The ledger is opened read-only, as `semantics list` is, so the export runs beside the console's MCP
  servers.

## 4. Phases

| Phase | Content | Exit |
|---|---|---|
| **R0 Spike** | The mapping on two real ledgers (LedgerSMB, EKOS's own). Measures: quads per graph, file size, time, share of non-deterministic ids, share of property values that fall to `rdf:JSON`, the gate question (§8.6). Loads the result into one external store | A devlog with the numbers, and go / change the mapping |
| **R1 Export** | `ekos-rdf-gen`, `ekos export rdf` (N-Quads, TriG, Turtle), `--as-of`, the generated `ekos.ttl`, the CI job (§6), `docs/rdf.md` with the mapping tables of this RFC | §2's three properties hold on LedgerSMB and the TPC-DS fixture; an unchanged re-export is byte-identical; a planted unconfirmed `SameAs` appears in no plain edge |
| **R2 SPARQL** | `ekos sparql '<query>' [--as-of]` and a read-only endpoint in the console, over an in-memory Oxigraph loaded from the export. Feature-gated; whether it lives in the core or in an extension is §9.4 | Ten documented queries (impact, lineage, evidence for a fact, open claims) return what the matching EKL / MCP call returns |
| **R3 Reach** | JSON-LD with a context; MCP `ekos_rdf_export` (scoped and capped like `ekos_ossie_export`); a download on the console's graph page; the read in the Python package (RFC 0269); property promotions (§3.3) | — |
| **R4 Inbound** | `[semantics] ontology` accepts a Turtle / SKOS vocabulary beside today's YAML (RFC 0170). Suggestions stay suggestions | A SKOS file yields the same suggestions as its YAML equivalent |

R1 does not depend on anything unreleased. R2 needs R1. R3 and R4 are independent of each other.

## 5. What may be said in public, per phase

| After | Accurate | Not accurate |
|---|---|---|
| this RFC | "RDF export is planned (RFC 0270)" | any present-tense claim |
| R1 | "EKOS exports its ledger as an RDF 1.1 dataset (N-Quads, TriG) with PROV-O provenance" | "RDF-compliant", "SPARQL", "OWL" |
| R2 | "…and answers SPARQL over it" | "a triple store", "a SPARQL 1.1 implementation" (the engine is Oxigraph's) |
| R4 | "reads SKOS vocabularies for mapping suggestions" | "imports RDF", "ontology alignment" |

## 6. Tests (written first)

- **`ekos-rdf-gen` unit:** one test per row of §3.2–§3.6. IRI encoding of names with a space, `#`, `/`,
  Cyrillic and an emoji, and injectivity over a generated set; each JSON value type; `rdf:JSON`
  canonical form; a relationship gives exactly one plain edge and one node; an unconfirmed relationship
  gives no plain edge; a rejected one gives nothing; `SameAs` never yields the string `owl#sameAs`.
- **Abstract syntax:** every quad the generator can produce has an absolute IRI subject, predicate and
  graph name, and no blank node (a property test over generated KIR).
- **Determinism:** two exports of one ledger are byte-identical; an export after an unchanged re-commit
  is byte-identical.
- **Round trip (opt-in, like `EKOS_OSSIE_REPO`):** the N-Quads parsed back with `oxttl` gives the same
  quad count the default graph states; TriG and N-Quads of one export parse to the same dataset.
- **Independent validation in CI (`rdf.yml`):** Apache Jena's `riot --validate` on the exports of the
  TPC-DS fixture and LedgerSMB. A second parser from a different project is the point: passing EKOS's
  own dependency proves less.
- **Gates:** a restricted reader's export contains nothing its `ekos_search` cannot return.
- **`as_of`:** an export at T has the object and relationship counts of `ekos graph export --as-of T`.

## 7. Not in scope

- RDF as the ledger's storage, or any triple store as a dependency of the write path.
- OWL semantics, reasoning, SHACL validation of user data. SHACL shapes for the export itself may come
  with R3 if they earn their keep.
- RDF 1.2 triple terms (RDF-star). They would fit §3.4 better than a relationship node, but the target
  here is the 1.1 Recommendation and what stores load today. Revisit when 1.2 is a Recommendation and
  two mainstream stores read it (§8.7).
- Ingesting arbitrary RDF as a source of facts. R4 reads vocabularies only.
- `KirEvent` in R1 (§8.3).
- Alignments to schema.org, DCAT, FIBO or any other ontology shipped by EKOS.

## 8. To verify before R1, not assumed here

1. The current fields of `KirObject`, `KirRelationship`, `KirEvidence` and `SourceLocation` (RFC 0003's
   text is from Phase 5; RFC 0047 and 0137 changed them). In particular: where the extractor name and
   the line live, and whether objects carry `created_at` directly.
2. How many ids in a real ledger are still not deterministic after RFC 0136.
3. What `KirEvent`s a ledger actually holds today, and whether a `prov:Activity` mapping is worth R3.
4. `oxrdf` / `oxttl`: licence, MSRV against the workspace's, `cargo deny`, binary size.
5. Whether table columns are objects or properties today (it decides how much lands in `rdf:JSON`).
6. Which function applies role restrictions, the licence gate and masking on reads, and that a bulk
   export can go through it (`ekos-read`, RFC 0269, is the likely seam).
7. The status of RDF 1.2 at W3C and its support in Jena, Oxigraph, GraphDB.
8. `rdf:JSON` is defined by JSON-LD 1.1; that Jena and Oxigraph accept it as an ordinary datatype IRI
   (they should — an unknown datatype is still a valid literal — but it is checked, not assumed).
9. Size: whether a ledger of the iDempiere scale needs streaming straight from the store, not a
   collected and sorted vector.

## 9. Owner's decisions needed

| # | Question | Recommendation |
|---|---|---|
| 1 | Default IRIs | `urn:uuid:`; a base IRI is the project's choice |
| 2 | The vocabulary namespace `https://ekos.dev/ns#`, and whether the site serves `ekos.ttl` there | Yes to both; serve it once R1 ships, not before |
| 3 | Graph structure | The four fixed graphs of §3.5 |
| 4 | SPARQL (R2): core or a separate extension | Core, feature-gated, if Oxigraph's footprint in R0 is acceptable |
| 5 | `--include claims` default | Off, as `export linkml` defaults to `confirmed` |
| 6 | The article | After R1, with a real export of LedgerSMB or iDempiere and the Jena validation log; framing per §5 |

## 10. R0 and R1: what the code said (2026-11-29)

### 10.1 §8, item by item

| # | Finding |
|---|---|
| 1 | `KirObject`, `KirRelationship` and `KirEvidence` each carry `created_at` directly; a relationship also has `valid_from` / `valid_until`. `SourceLocation` is `path`, `line`, `column`. **`KirEvidence` has no extractor name and no source artifact id** (they live in the ledger's audit trail, per write, RFC 0135) — so `ekos:extractor` and `ekos:sourceArtifact` are not written, and `ekos:column` is |
| 2 | LedgerSMB: 4,700 of 55,058 exported ids are random (8.5%); EKOS's own ledger: 12,537 of 62,999 (19.9%). **Every one is an evidence record** written before evidence ids became content-derived (issue #10); no object or relationship id is random. The export states the number (`ekos:randomIds`) |
| 3 | Not measured: `KirEvent` stays out of R1 (§7) |
| 4 | `oxrdf` 0.3.5 and `oxttl` 0.2.5: MIT OR Apache-2.0, MSRV 1.87 (the workspace is on 1.98), four new crates in the lock file (`oxrdf`, `oxttl`, `oxiri`, `oxilangtag`). The repository has no `cargo deny`; `scripts/audit.sh` covers advisories. Used for writing and for the tests' parsing |
| 5 | A table's columns are a property (`columns`, an array), not objects: they are one `rdf:JSON` literal. Share of property values that are `rdf:JSON`: 2.5% (LedgerSMB), 7.7% (EKOS) |
| 6 | Reads are gated in one place, `ekos_ledger::scope::ScopedStore` (RFC 0181), which every store the CLI opens is wrapped in. The export reads objects, relationships and evidence through it and nothing else, so `--read-scope` is accepted and enforced (`with_read_scope`); `crates/cli/tests/read_scope.rs` holds the leak test. Agent session memory (RFC 0151) is dropped as in `graph export`. The licence gate is a rule of the estate documentation (`docs-gen/src/estate.rs`), not of ledger reads, and applies to no other export either; nothing is masked at read time, because redaction (RFC 0043) happens before anything reaches the ledger |
| 7 | Not re-checked; RDF 1.2 stays out of scope (§7) |
| 8 | `oxttl` reads `rdf:JSON` literals back unchanged (tests). Apache Jena: checked by `rdf.yml`, not on the development machine |
| 9 | Collected and sorted in memory: 10 s and 338 MB for LedgerSMB (422,572 quads, 70 MB of N-Quads), 12 s and 458 MB for EKOS (493,762 quads, 92 MB). Streaming from the store is not needed at this size; an iDempiere-scale ledger was not measured |

### 10.2 R0 numbers

`ekos export rdf --include claims,provenance`, release build, one laptop:

| Ledger | Objects | Relationships | Evidence | Quads (facts / provenance / claims) | N-Quads | TriG | Time | Peak memory |
|---|---|---|---|---|---|---|---|---|
| LedgerSMB | 22,931 | 20,419 + 85 pending | 11,623 | 349,800 / 71,978 / 765 | 70.4 MB | 27.6 MB (without claims) | 10.0 s | 338 MB |
| EKOS | 16,670 | 32,893 + 15 pending | 13,421 | 405,075 / 88,523 / 135 | 92.3 MB | — | 11.7 s | 458 MB |

Left out and counted: 566 (LedgerSMB) and 740 (EKOS) relationships with an end that is no longer an
object in the ledger (`OwnedBy`, `CoupledWith`). Two exports of one ledger were byte-identical.
Decision: go, with the changes of §10.3.

### 10.3 Where R1 differs from §3

1. **Relationship kinds have no registry.** `custom_kinds::REGISTRY` covers object kinds only. Every
   relationship kind, built in or `Custom`, is therefore its own name under `ekosr:`; there is no
   second namespace for relationships, and `ekos.ttl` describes the nine built-in kinds only.
   An IRI stays the same if a registry is added later.
2. **`ekos:extractor` and `ekos:sourceArtifact` are not written** (10.1, item 1). `ekos:column` is
   added. `ekos:firstSeen` is the `created_at` of the version read, the same value `graph export
   --first-seen` gives.
3. **A relationship whose end is pending review is itself a claim**: a node in `graph/claims`, no
   plain edge. Otherwise the edge from a hypothesis to a table would sit in `graph/facts`. One whose
   end is rejected is not written. One whose end is not an exported object is left out and counted
   (`ekos:relationshipsWithoutAnEnd`).
4. **The description names no ledger path** (it would differ per machine and say nothing to a
   reader); a project that wants a stable identity sets a base IRI. The description is a node
   (`urn:ekos:export`, or `<base>export`) with the options, what was left out and why, and one node
   per written graph with its counts.
5. **`--include` is the whole set of optional graphs**, not an addition to the default:
   `--include claims,provenance`, `--include claims`, `--include none`. `--vocabulary` prints
   `ekos.ttl`. The evidence link (`prov:wasDerivedFrom`) is written even without `provenance`.

What is not done from R1's list: the LedgerSMB validation runs in CI only (`rdf.yml` clones it at a
pinned tag), and the external store of R0 is Jena TDB2 in the same job.

## 11. R2: what was built (2026-11-30)

### 11.1 Decision 9.4: in the core, feature-gated, on by default

Oxigraph 0.5.13 with `default-features = false` is pure Rust: no RocksDB (the store is in memory),
no HTTP client. It is the optional dependency `oxigraph` of `ekos-rdf-gen` behind that crate's
feature `sparql`, which the `ekos` crate's feature `sparql` turns on; that feature is in the
`ekos` crate's defaults. Measured on the release binary (Linux x86_64): 81.3 MB without, 84.1 MB
with — 2.8 MB, 3.4%. Seventeen new entries in the lock file (three are second versions of crates already there:
`dashmap`, `hashbrown`, `quick-xml`); every one is MIT, Apache-2.0 or both. A build with
`--no-default-features` keeps the command, which says it has no engine.

Oxigraph's evaluator needs `sha1`, `sha2` and `md-5` on one version of `digest`. The workspace had
`sha1` 0.10 (the marketing crate's OAuth 1 signature) beside `sha2` 0.11, and Cargo resolved
Oxigraph's `sha1` to the older one, which does not compile. `hmac` and `sha1` in the workspace
moved to 0.13 and 0.11.

### 11.2 The command

`ekos sparql '<query>' | --file <f> | -` with `--format`, `--out`, `--as-of`, `--include`,
`--base-iri`, `--timeout` (default 60 s) and `--max-rows`. Class `read` in the catalogue;
`--read-scope` is accepted, because the command reads through `export_rdf::dataset` and nothing
else.

- **What is queried is the export.** `Engine::load` puts the quads of `ekos_rdf_gen::build` into
  an Oxigraph `Store`; there is no second mapping.
- **Default graph.** A query that names no dataset reads the export's description and
  `graph/facts`. SPARQL gives the default graph of a store no name, so without this a plain
  pattern would match the description alone; with a union of every graph it would match claims.
  A query with `FROM` gets the dataset it names.
- **Read-only.** The text goes through the query parser, so every update form is a syntax error.
  There is no HTTP client in the build, so `SERVICE` fails at evaluation.
- **The time limit** is enforced by running the query on its own thread and not waiting past the
  limit. Oxigraph's cancellation token alone is not enough: it is looked at when the store is
  read, and a product of sets already in memory reads nothing — a six-way product over 63 quads
  ran for a minute after the token was cancelled. The thread ends at its next read, or with the
  process.
- **Formats.** `table`, and the W3C JSON / CSV / TSV / XML results through `sparesults`;
  Turtle and N-Triples for a graph answer, sorted. Asking for a format the answer cannot have is
  an error.

### 11.3 The exit bar: ten documented queries

`docs/sparql/01…10.rq`. They declare their prefixes and name their graphs, so the same file runs
in any SPARQL 1.1 store. `crates/cli/tests/sparql_e2e.rs` runs each through the binary on the
TPC-DS fixture and compares with the other read, called through `ekos-read` (the functions
behind the MCP tools):

| Query | Compared with |
|---|---|
| 01 tables, 03 foreign keys, 06 lineage, 08 open claims | EKL `FIND …` |
| 02 objects per kind, 09 relationships per kind | EKL `COUNT GROUP BY kind` |
| 04 referrers | `ekos_dependents` |
| 05 impact (`ekosr:ForeignKey+`) | `ekos_impact`, `kinds = ["ForeignKey"]` |
| 07 evidence | `ekos_state` |
| 10 unreferenced tables (`FILTER NOT EXISTS`) | computed from two EKL queries: EKL has no negation |

`rdf.yml` also runs each file in Apache Jena over the loaded N-Quads and in `ekos sparql`, and
fails when the rows differ: two engines from two projects on one file.

Measured on EKOS's own ledger (493,762 quads with evidence), release build: 12.4 s and 459 MB for
one query with evidence loaded, 4.6 s with `--include none`. Nearly all of it is building the
export; the store is rebuilt for every query.

### 11.4 The console

`GET` / `POST /api/workspaces/<id>/sparql` (`routes/sparql.py`), action `read`, not marked
`scoped`. It runs `ekos sparql` through `readproc`, whose allowlist accepts one shape: checked
flags, then `--`, then the query as a single argument, so no text a caller sends is read as an
option. The format follows `Accept`. An error the CLI attributes to the query is a 400.

### 11.5 Not built in R2

- A query page in the console UI. The endpoint and the Commands tab are there.
- A store kept between queries (a server process or a cache on disk). Each query pays for the
  export; the guide says to load a store for many queries.
- The endpoint for a reader who sees part of a workspace: the console would have to hand the CLI
  that reader's scope as a file. `ekos sparql --read-scope` does it on the command line.
- SPARQL as an MCP tool or in the Python package (R3's `ekos_rdf_export` is the planned reach).

### 11.6 The audit exception (owner's decision, 2026-11-30)

Oxigraph 0.5.13, the only release, pins `quick-xml` 0.37, which has two RustSec advisories
(RUSTSEC-2026-0194, RUSTSEC-2026-0195). Both are in XML reading. EKOS reads no XML through it:
the engine has no HTTP client, so no `SERVICE` answer is parsed; no RDF/XML is loaded; the only
`quick-xml` code called is the writer behind `--format xml`. Upstream's main branch is on
`quick-xml` 0.42 with no release yet (oxigraph/oxigraph#2006). A feature flag does not help: a
lock file lists optional dependencies too.

`scripts/audit.sh` ignores the two ids under two conditions it checks itself: every `quick-xml`
older than 0.41 in the lock file is 0.37 and is a dependency of `sparesults` and `oxrdfxml`
alone, and the locked Oxigraph is 0.5.x. Another dependent, or an Oxigraph upgrade, makes the
advisories fatal again. The block is removed with the upgrade to Oxigraph 0.6.

## 12. R3: what was built (2026-11-30)

| Item of §4 | Built as |
|---|---|
| JSON-LD with a context | `Format::JsonLd` (`--format jsonld`, `.jsonld`), written by `oxjsonld`: expanded form with the prefixes as `@context`. It parses back to exactly the quads of the N-Quads file (tests; Jena reads it and counts the same graphs in `rdf.yml`). An `rdf:JSON` value is a typed string, not a native `@json` value: a processor re-serialises `@json` with RFC 8785, which prints numbers as IEEE doubles and would change a 64-bit integer |
| MCP `ekos_rdf_export` | `ekos_read::rdf::export`, one implementation for the MCP tool and the Python read. `format`, `include`, `kinds`, `rel_kinds`, `names`, `match`, `as_of`, `max_objects` (50, at most 500, in name order). The cap is on objects the export writes (`ekos_rdf_gen::is_written`), so a hidden hypothesis does not use a slot. In `SCOPED_TOOLS` and the console's `mcp_policy` |
| A download on the console's graph page | `GET /api/workspaces/<id>/rdf` (the whole export through `ekos export rdf`, a file response) and an **RDF** link in the graph toolbar. Not for a reader who sees part of a workspace |
| The read in the Python package | `Knowledge.rdf(...) -> RdfExport`, `KnowledgeAt.rdf`, `ekos.aio`; row `rdf_export` in `READS` |
| Property promotions (§3.3) | One: each entry of a `columns` property with a `name` is also a node (`ekos:hasColumn` / `ekos:columnOf`, `rdfs:label`, `ekos:ordinal`, `ekos:dataType`, `ekos:notNull`, `ekos:primaryKey`, `ekos:unique`, `rdfs:comment`), in the owner's graph. Its IRI comes from a UUID version 5 of the owner's id and the name, so it is stable and there is still no blank node. The `rdf:JSON` literal stays. Query `docs/sparql/11-columns.rq` is held equal to `ekos_state` |

`export_rdf::dataset` moved to `ekos_read::rdf::dataset`, so the CLI export, `ekos sparql`, the
MCP tool and Python read the ledger through one function.

Not built: SHACL shapes for the export (§7 left them optional); a `prov:Activity` mapping of
`KirEvent` (§8.3); a second promotion — none was asked for, and each needs a shape that is the
same across the analyzers that write the property.

## 13. R4: what was built (2026-11-30)

`ekos_semantic::ontology::Vocabulary::from_turtle` reads a SKOS vocabulary written in Turtle
into the `Vocabulary` the YAML file gives. `commands/semantics.rs::load_vocabulary` chooses by
extension: `.ttl`, `.turtle`, `.nt` are Turtle; anything else is YAML or JSON as before.

- A term is an IRI with a `skos:prefLabel`, or without one an `rdfs:label`. The label is the
  untagged one, else English, else the first by language tag; the other preferred labels,
  `skos:altLabel` and `skos:hiddenLabel` are synonyms. The id is the IRI, shortened with the
  longest prefix the file declares; only prefixes in use are kept.
- `skos:ConceptScheme`, `skos:Collection` and blank nodes are not terms.
- Nothing but labels is read. `skos:exactMatch`, `skos:broader` and definitions are ignored.
- **Exit bar:** a SKOS file and the hand-listed file of the same terms give equal `Vocabulary`
  values and equal suggestions for every tested name (`ontology.rs` tests; the loader's test in
  `commands/semantics.rs` compares a `.ttl` with a `.yaml`).
- RDF/XML (`.rdf`, `.owl`, `.xml`) is refused by name before the file is opened. Reading it
  would be the XML path §11.6 says EKOS does not have.

Suggestions are unchanged in kind: hypotheses, exported as `ekos:suggestedMapping` in
`graph/claims` (§3.6) and as `ekos_suggested_*` annotations in LinkML.

## 14. The follow-ups (2026-11-30, devlog_364)

### 14.1 An iDempiere-scale ledger (§8.9)

The compiled iDempiere project: 156,487 objects, 232,652 relationships, 187,232 evidence records.
Release build, one laptop.

| | |
|---|---|
| `ekos export rdf --include claims,provenance` | 5,164,712 quads; 881 MB of N-Quads; 2 min 20 s; 3.2 GB peak |
| Left out and counted | 49,179 relationships without an exported end (`CoupledWith` 27,941, `OwnedBy` 16,260, `Touches` 4,978) |
| Random ids | 0 of 576,380 |
| Property values that are `rdf:JSON` | 378,932 of 1,500,942 (25.2%) |
| One `ekos sparql` | 2 min 24 s; 3.2 GB: the export is nearly all of it, loading the store a few seconds |

So the answer to §8.9: the collected and sorted vector still works at ten times the size of the
R0 ledgers, and it is the limit of comfort — 3.2 GB for a 0.9 GB file. Streaming from the store
is not built. What this size did change is §14.2.

### 14.2 A store kept between queries

The MCP server keeps the loaded engine. `ekos_sparql` (a new tool; `StoreCache::sparql` in
`commands/mcp.rs`) builds the export once per (reader's scope, graphs, point in time), keeps at
most two engines (`sparql::EngineCache`, least recently used out), and drops them when the store
changes — the same refresh that clears the Ossie model cache.

On the iDempiere ledger, through `ekos mcp serve`: 139 s for the first query, then 0.01–0.17 s
for five different ones (a `COUNT` per kind, the foreign-key closure into `c_bpartner` — 630
tables — the columns of a table, its evidence). The server holds 2.65 GB for the 5.16 million
quads.

Two things this needed in the engine:

- `Engine::len` returned `Store::len`, which walks every quad: 0.86 s per call on this ledger,
  for a number the tool reports with each answer. The count is now kept from the load.
- An engine that lives for hours must not collect threads. A query stopped by its time limit
  may run on until its next read of the store (§11.2); each engine now counts its running
  queries and refuses a new one at four (`SparqlError::Busy`).

A cache on disk was not built: it would be a second copy of the ledger with its own staleness.

### 14.3 The console

- `GET` / `POST /api/workspaces/<id>/sparql` now call `ekos_sparql` through the caller's scoped
  MCP client instead of running the CLI. That gives the kept store, and it gives **a reader who
  sees part of a workspace** the endpoint: the scope travels with the call as it does for the
  graph. The routes are marked `scoped` and are in the pinned list of
  `test_only_the_listed_routes_are_open_to_a_restricted_reader`. The console no longer runs a
  `sparql` command at all (`readproc`'s allowlist says so in a test).
- A **SPARQL page** (`pages/Sparql.tsx`, under Explore; in `RESTRICTED_TABS`): a query box,
  seven examples, the answer as a table (IRIs shortened, the whole IRI as a title), yes/no for
  `ASK`, text for a graph, a note when the answer was cut, a CSV download.
- The first query after a change can outlast the console's `mcp_call_timeout_seconds` (30 s);
  the server finishes regardless and the next request is served. The page and the guide say so.

### 14.4 The vocabulary at its own address (decision 9.2)

`https://ekos.dev/ns` — and `/ns/rel`, `/ns/prop`, `/ns/custom` — answer with `ekos.ttl` as
`text/turtle` (CORS open, `Vary: Accept`), or with a page listing the terms when the request
accepts `text/html`. The served file is byte-identical to `crates/rdf-gen/ekos.ttl`. The site
repository's `tools/sync_vocabulary.py` copies the file and generates the page; the rule is in
the server's nginx configuration (the site's `DEPLOY.md`). The site's docs have the guide as
`/docs/usage/rdf.html`.

### 14.5 The article (decision 9.6)

`marketing/drafts/2026-11-30-rdf-sparql-article.md`, with the LedgerSMB Jena summary and the
iDempiere measurements, worded per §5; a short post beside it. Publishing is the owner's.

## 15. What is left of this RFC

- Oxigraph 0.6 and the end of the audit exception (§11.6).
- Streaming the export from the store, if a ledger several times iDempiere's size has to be
  exported on a small machine (§14.1).
- SPARQL in the Python package: `ekos-read` would need the engine, and a handle that is a
  snapshot would have to keep it.
