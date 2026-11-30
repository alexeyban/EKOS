# RDF export

`ekos export rdf` writes a compiled ledger as an RDF 1.1 dataset: every object, every
relationship and the evidence each was derived from, as N-Quads, TriG, JSON-LD or Turtle. Load the file
into the triple store you already run (Apache Jena, GraphDB, Stardog, Neptune, Oxigraph) and
query it there.

Available from EKOS 1.8.0. It is an export, not a storage change: the ledger is read, never
written, and no RDF store is involved in compiling. Design and measurements: [RFC 0270](https://github.com/alexeyban/EKOS/blob/main/ekos/docs/rfcs/0270-rdf-export.md).

```bash
ekos export rdf --out shop.nq                              # N-Quads: facts and their evidence
ekos export rdf --out shop.trig                            # the same dataset, with prefixes
ekos export rdf --out shop.jsonld                          # the same dataset as JSON-LD 1.1
ekos export rdf --out facts.ttl                            # Turtle: the facts alone
ekos export rdf --include claims,provenance --out all.nq   # also what is pending review
ekos export rdf --as-of 2026-10-01T00:00:00Z --out then.nq # the ledger as it stood then
ekos export rdf --kinds Table,View --rel-kinds ForeignKey --out schema.nq
ekos export rdf --base-iri https://kg.example.com/shop/ --out shop.nq
ekos export rdf --vocabulary > ekos.ttl                    # the vocabulary; reads no ledger
```

Without `--out` the dataset goes to standard output. The format is
`--format nquads|trig|jsonld|turtle`, or the extension of `--out` (`.nq`, `.trig`, `.jsonld`,
`.ttl`), or N-Quads.

JSON-LD is written in expanded form — full IRIs, every literal with its datatype — with the
prefixes as its `@context`, so a JSON-LD processor can compact it. It converts to exactly the
quads of the N-Quads file: an `rdf:JSON` value is a typed string there too, not a native
`@json` value, which a processor would re-serialise.

## What is promised

RDF 1.1 itself says software cannot conform to it directly, so the claim here is three things
that can be checked:

1. **Syntax.** Every file is N-Quads 1.1, TriG 1.1, Turtle 1.1 or JSON-LD 1.1. EKOS writes with
   the Oxigraph project's `oxttl` and `oxjsonld`; CI reads the files back with Apache Jena (`riot --validate`), loads them into
   a Jena TDB2 store and counts each graph in SPARQL.
2. **Abstract syntax.** Every subject, predicate and graph name is an absolute IRI; every object is
   an absolute IRI or a literal with a datatype. There are no blank nodes.
3. **No change of meaning.** What the ledger holds as pending review is not a fact in the export
   (see [Hypotheses](#hypotheses-stay-hypotheses)).

The export is deterministic: quads are sorted, and an unchanged ledger exported twice with the
same options gives the same bytes.

EKOS does not claim OWL semantics, reasoning or SHACL. `ekos sparql` answers SPARQL over the
same data (see [SPARQL](#sparql)); the engine is the Oxigraph project's, and EKOS is not a triple
store.

## IRIs

| Thing | IRI |
|---|---|
| Object, relationship, evidence record | `urn:uuid:<id>`. With a base IRI: `<base>object/<id>`, `<base>relationship/<id>`, `<base>evidence/<id>` |
| Named graph | `urn:ekos:graph/<name>`, or `<base>graph/<name>` |
| The export itself | `urn:ekos:export`, or `<base>export` |
| Vocabulary: classes and fixed properties | `https://ekos.dev/ns#` (prefix `ekos:`) |
| Object kind, built in or registered in EKOS | `ekos:<Kind>` — `ekos:Table`, `ekos:TransformNode` |
| Object kind of an extension or a project | `https://ekos.dev/ns/custom#<name>` (prefix `ekosc:`) |
| Relationship kind | `https://ekos.dev/ns/rel#<Kind>` (prefix `ekosr:`) — `ekosr:ForeignKey`, `ekosr:FeedsInto` |
| Property key | `https://ekos.dev/ns/prop#<key>` (prefix `ekosp:`) — `ekosp:node_type` |

A name becomes the local part of an IRI unchanged when it is ASCII letters, digits, `-._~` or
non-ASCII characters an IRI allows; every other character, `%` included, is percent-encoded
(`with space` → `with%20space`). Two different names never give one IRI.

Set the base IRI with `--base-iri` or in `ekos.toml`; it must be absolute and end in `/` or `#`.
Two ledgers exported without one share the graph names `urn:ekos:graph/…`, so give each a base
IRI before loading both into one store.

An IRI is as stable as the id behind it. On the two ledgers measured for RFC 0270 no object or
relationship id was random; evidence ids written by older EKOS versions are, and change when the
sources are compiled again. The export's description says how many random ids it holds
(`ekos:randomIds`).

## Objects

```turtle
<urn:uuid:9f0c…>  a                    ekos:Table ;
                  rdfs:label           "orders" ;
                  ekos:kind            "Table" ;
                  ekos:firstSeen       "2026-10-03T09:12:44Z"^^xsd:dateTime ;
                  ekosp:schema         "public" ;
                  ekosp:columns        "[{\"name\":\"id\",…}]"^^rdf:JSON ;
                  prov:wasDerivedFrom  <urn:uuid:51ab…> .
```

| Property value in the ledger | In RDF |
|---|---|
| text | `xsd:string`, as stored: no language tag, not normalised to Unicode NFC |
| true / false | `xsd:boolean` |
| whole number | `xsd:integer` |
| other number | `xsd:double` |
| null | no triple |
| list or map | one `rdf:JSON` literal, keys sorted |

A list is not turned into repeated triples (the order would be lost) or an `rdf:List` (blank
nodes). The cost: a nested value is opaque to SPARQL. One nested value is also written as nodes.

### Columns

Each entry of a `columns` property that has a `name` is, beside the literal, a node in the same
graph as its table or view:

```turtle
<urn:uuid:9f0c…>  ekos:hasColumn  <urn:uuid:c41e…> .

<urn:uuid:c41e…>  a                ekos:Column ;
                  rdfs:label       "customer_id" ;
                  ekos:columnOf    <urn:uuid:9f0c…> ;
                  ekos:ordinal     2 ;
                  ekos:dataType    "INTEGER" ;
                  ekos:notNull     true ;
                  ekos:primaryKey  false ;
                  rdfs:comment     "who placed the order" .
```

- `ekos:ordinal` is the position in the list, from 1. `ekos:dataType`, `ekos:notNull`,
  `ekos:primaryKey`, `ekos:unique` and `rdfs:comment` (the entry's `description`) are written
  when the entry states them. Any other key of an entry is in the literal only.
- The node's id is derived from the table's id and the column's name: the same in every export.
  Under a base IRI it is `<base>column/<id>`. It is not an object of the ledger, states no
  `ekos:kind`, and is not counted in `ekos:objectCount`; the description counts these nodes as
  `ekos:columnNodes`.
- A second entry with a name already seen in the same table is left to the literal.
- The columns of a table that is pending review are in `graph/claims` with it.

This is the only such mapping. Another property becomes nodes when someone needs to query it
and its shape is the same across the analyzers that write it.

## Relationships and evidence

A triple has no identity, and a relationship in the ledger has an id, properties, evidence and a
validity window. Each relationship is therefore written twice:

```turtle
# the plain edge: what a traversal wants
<urn:uuid:9f0c…>  ekosr:ForeignKey  <urn:uuid:77d2…> .

# the relationship as a node: everything the edge cannot carry
<urn:uuid:c41e…>  a                      ekos:Relationship ;
                  ekos:from              <urn:uuid:9f0c…> ;
                  ekos:to                <urn:uuid:77d2…> ;
                  ekos:relationshipKind  ekosr:ForeignKey ;
                  ekos:firstSeen         "…"^^xsd:dateTime ;
                  ekosp:fk_desc          "customer_id" ;
                  prov:wasDerivedFrom    <urn:uuid:51ab…> .
```

`ekos:validFrom` and `ekos:validUntil` are written when the ledger states them.

```turtle
<urn:uuid:51ab…>  a                ekos:Evidence , prov:Entity ;
                  ekos:sourcePath  "sql/Pg-database.sql" ;
                  ekos:line        412 ;
                  ekos:fragment    "REFERENCES entity(id)" ;
                  ekos:confidence  "0.95"^^xsd:double ;
                  ekos:firstSeen   "…"^^xsd:dateTime .
```

`ekos:sourcePath` is text, not a `file:` IRI: it is relative to a source root and names no host.
Provenance is as fine as the ledger records it — per object and per relationship, not per
property.

## Named graphs

| Graph | Holds | Written |
|---|---|---|
| default graph | The export's description: EKOS version, options, what was left out, and for each named graph its counts | always |
| `graph/facts` | Objects, plain edges and relationship nodes that are not pending review | always |
| `graph/provenance` | Evidence records | with `provenance` (the default) |
| `graph/claims` | Objects and relationship nodes pending review. Never a plain edge | with `claims` |

`--include` names the optional graphs to write: `provenance` (the default), `claims`,
`claims,provenance`, or `none`. The link from a thing to its evidence
(`prov:wasDerivedFrom`) is written in every case.

Turtle has no named graphs. `--format turtle` writes `graph/facts` alone and says so in a comment
at the top of the file.

A graph that was asked for and is empty is still described, with counts of zero, since some
stores do not keep an empty named graph.

## Hypotheses stay hypotheses

| In the ledger | In the export |
|---|---|
| A relationship or object pending review (`status` `unconfirmed`, `hypothesis`, `needs_review`, `proposed`) | Only in `graph/claims`, only as a node, with `ekos:status`. No plain edge anywhere. Not written at all without `--include claims` |
| A relationship with an end that is pending review | The same: a node in `graph/claims` |
| `status: rejected` | Not exported |
| A confirmed identity match (`SameAs`) | `ekosr:SameAs`. **Never `owl:sameAs`**: the ledger keeps the two objects apart even when the match is confirmed, and `owl:sameAs` would make a reasoner merge them |
| A business meaning (concept, code meaning) | Confirmed: `graph/facts`. Unreviewed: `graph/claims` |
| A conflict between sources (`ConflictingEvidence`) | An object in `graph/facts` — the disagreement is observed — with its `ekosr:Disputes` edge |
| An ontology mapping suggestion | `ekos:suggestedMapping` in `graph/claims`. Never `skos:exactMatch` or `owl:equivalentClass` |
| Agent session memory | Not exported |

A relationship whose end is not an exported object (it was filtered out, or the ledger no longer
holds it) is left out; the description counts them (`ekos:relationshipsWithoutAnEnd`).

## The vocabulary

`ekos export rdf --vocabulary` prints `ekos.ttl`: one `rdfs:Class` per object kind EKOS defines,
`ekos:Relationship`, `ekos:Evidence`, the fixed properties and the nine built-in relationship
kinds, each with a label and a comment. It is generated from the code and checked in at
`ekos/crates/rdf-gen/ekos.ttl`.

The same file is served at the namespace's own address. An RDF client gets Turtle; a browser
gets a page that lists the terms:

```bash
curl -H 'Accept: text/turtle' https://ekos.dev/ns
```

`https://ekos.dev/ns/rel`, `/ns/prop` and `/ns/custom` answer with the same file.

RDFS only: no domain or range, no OWL, and no alignment to schema.org, DCAT or any other
ontology. Property keys, other relationship kinds and the kinds of extensions are open sets named
after what a ledger holds, so they are not listed. PROV-O is used for two terms,
`prov:wasDerivedFrom` and `prov:Entity`.

## Configuration

```toml
[rdf]
base-iri = "https://kg.example.com/shop/"   # default: urn:uuid: and urn:ekos:
include  = ["provenance"]                   # the optional graphs; add "claims"
```

The command's options override both for one run.

## Access

The export reads the ledger through the same read scope as `ekos ekl` and the MCP server
(`--read-scope`): a restricted reader's file holds no object, edge or evidence fragment the scope
hides. `ekos sparql` reads the same way. In the web console both commands are in the Commands
tab with class `read`.

## SPARQL

`ekos sparql` answers a SPARQL 1.1 query over the ledger without a triple store:

```bash
ekos sparql 'SELECT ?name WHERE { ?t a ekos:Table ; rdfs:label ?name } ORDER BY ?name'
ekos sparql --file docs/sparql/05-impact.rq --format csv
ekos sparql --file q.rq --include claims,provenance --out answer.json
ekos sparql 'ASK { ?t a ekos:View }' --as-of 2026-10-01T00:00:00Z
cat q.rq | ekos sparql -
```

Each run builds what `ekos export rdf` would write with the same `--as-of`, `--include` and
`--base-iri`, loads it into an in-memory [Oxigraph](https://oxigraph.org/) store and hands the
query to Oxigraph's engine. Every rule of this page therefore holds for a query as it holds for a
file, and nothing is kept between runs.

| | |
|---|---|
| **Prefixes** | `ekos:`, `ekosr:`, `ekosp:`, `ekosc:`, `rdf:`, `rdfs:`, `xsd:` and `prov:` are known without a `PREFIX` line |
| **Default graph** | A query without `FROM` reads the export's description and `graph/facts`, so a plain pattern matches accepted facts only. Evidence and what is pending review are reached by naming their graph: `GRAPH <urn:ekos:graph/provenance> { … }`, `GRAPH <urn:ekos:graph/claims> { … }` |
| **What is loaded** | `--include` as for the export: evidence by default, claims only with `--include claims` |
| **Formats** | `SELECT` / `ASK`: `table` (default), `json`, `csv`, `tsv`, `xml` (the W3C result formats). `CONSTRUCT` / `DESCRIBE`: `turtle` (default), `ntriples`. `--format`, or the extension of `--out` |
| **Limits** | `--timeout` seconds (default 60, `0` for none); `--max-rows N` cuts the answer and says so on standard error |
| **Read-only** | The text is parsed as a query: `INSERT`, `DELETE`, `LOAD`, `CLEAR` and the other updates are syntax errors. The engine is built without a network client, so a `SERVICE` clause fails |
| **Access** | `--read-scope` limits a query exactly as it limits the export |

A plain pattern in `ekos sparql` and the same pattern in another store differ in one way: another
store's default graph is usually the export's description alone. A query that names its graphs
gives the same answer everywhere.

**Cost.** `ekos sparql` on the command line rebuilds the export for every query, and nearly all
of the time is reading the ledger:

| Ledger | Quads | One `ekos sparql` | Memory |
|---|---|---|---|
| EKOS's own | 0.5 million | 12 s | 0.5 GB |
| iDempiere (156,000 objects) | 5.2 million | 2 min 24 s | 3.2 GB |

For more than one query, use the store that is kept: the MCP tool `ekos_sparql` and the console
(below) build the export once per project and answer from memory until the ledger changes. On
the iDempiere ledger the first query took 139 s and the following ones 0.01–0.17 s. Or export
once and load your own triple store.

**Builds.** The engine is the `sparql` feature of the `ekos` crate, on by default. A build with
`--no-default-features` keeps the command, which then says it has no engine.

### Eleven queries

[`docs/sparql/`](sparql/) holds eleven queries written to run unchanged in any SPARQL 1.1 store:
they declare their prefixes and name their graphs. Each states which EKL query or MCP tool gives
the same answer, and the tests hold them to it (`crates/cli/tests/sparql_e2e.rs`); CI also runs
each in Apache Jena and in `ekos sparql` and compares the rows.

| Query | Question | The same answer from |
|---|---|---|
| [`01-tables`](sparql/01-tables.rq) | Every table | `ekos ekl "FIND Object WHERE kind = 'Table'"` |
| [`02-objects-per-kind`](sparql/02-objects-per-kind.rq) | Objects per kind, reviewed or not | `FIND Object COUNT GROUP BY kind` |
| [`03-foreign-keys`](sparql/03-foreign-keys.rq) | Every foreign key, as a node | `FIND Relationship WHERE kind = 'ForeignKey'` |
| [`04-referrers`](sparql/04-referrers.rq) | What refers to one table | `ekos_dependents` |
| [`05-impact`](sparql/05-impact.rq) | What reaches one table over any number of foreign keys | `ekos_impact` |
| [`06-lineage`](sparql/06-lineage.rq) | Reads, writes, feeds, depends on | `FIND Relationship WHERE kind = 'ReadsFrom'` and three more |
| [`07-evidence`](sparql/07-evidence.rq) | The evidence a fact stands on | `ekos_state` |
| [`08-open-claims`](sparql/08-open-claims.rq) | What is waiting for a person | `FIND Object WHERE status = 'hypothesis'` |
| [`09-relationships-per-kind`](sparql/09-relationships-per-kind.rq) | Relationships per kind | `FIND Relationship COUNT GROUP BY kind` |
| [`10-unreferenced-tables`](sparql/10-unreferenced-tables.rq) | Tables no foreign key refers to | query 01 minus the ends of query 03 (EKL has no negation) |
| [`11-columns`](sparql/11-columns.rq) | A table's columns, in order, with types and key | `ekos_state` (`object.properties.columns`) |

Queries 02, 08 and 09 need `--include claims`. The graph names in the files are the default
ones; with a base IRI they are `<base>graph/facts` and so on. The counts of 02 and 09 equal EKL's
when the ledger holds nothing rejected and no relationship whose end is gone: the export leaves
those out and states how many (see [Named graphs](#named-graphs)).

### In the web console

The **SPARQL** page of a workspace (under Explore) has a query box, examples, the answer as a
table, and a CSV download. It is open to a reader whose role covers only part of a workspace:
they query that part.

- **Copy link** gives an address that opens the page with the query in the box, to send to a
  colleague.
- An object's panel on the graph page has **Query this object in SPARQL**: everything stated
  about it and everything that refers to it.
- **The whole ledger as RDF**, at the foot of the page, downloads the export as N-Quads, TriG,
  JSON-LD or Turtle (for a reader who sees all of the workspace).

The page uses the console's endpoint, which any SPARQL client can call:
`GET /api/workspaces/<id>/sparql?query=…`, or `POST` with the query as the body
(`Content-Type: application/sparql-query`). The answer's format follows `Accept` (SPARQL results
JSON by default; XML, CSV, TSV; Turtle or N-Triples for a graph). Query parameters: `include`,
`as_of`, `max_rows` (default 10,000; the header `X-Ekos-Truncated` says when the answer was cut)
and `timeout` (default 30 s, at most 300). An update or a malformed query is a 400.

The endpoint asks the project's MCP server (`ekos_sparql`), which keeps the store in memory:

- The first query after the ledger changes waits while the store is built — seconds on a small
  project, minutes on a large one. If the console gives up first (`mcp_call_timeout_seconds`,
  30 s by default), the server still finishes; ask again, or raise that setting.
- The server keeps at most two stores per project (one per set of graphs, point in time and
  reader's scope), each about 0.5 GB per million quads.
- A query stopped by its time limit may keep a thread busy until it next reads the store. An
  engine with four such queries refuses new ones until one ends.

`GET /api/workspaces/<id>/rdf?format=nquads|trig|turtle|jsonld&include=…` serves the whole export
as a file to save; the **RDF** link on the graph page downloads the N-Quads with evidence and
nothing pending review. An export over 256 MB is refused there: run `ekos export rdf --out` on
the machine (the iDempiere ledger's N-Quads are 881 MB).

## For agents and for Python

The MCP tool `ekos_sparql` answers a SPARQL query for an agent: `query`, `format` (`json` by
default — the W3C result document — or `csv`, `tsv`, `xml`, `table`; `turtle` or `ntriples` for a
graph), `include`, `as_of`, `max_rows` (default 1,000) and `timeout` (default 30 s). It is the
kept store described [above](#in-the-web-console), read-only, and a reader with a restricted
scope may call it. The tool's description tells an agent the prefixes and which graph holds
what.

The MCP tool `ekos_rdf_export` returns part of the ledger as RDF text for an agent or a tool that
works with RDF: `format`, `include`, `kinds`, `rel_kinds`, `names` (exact object names), `match`
(a part of the name), `as_of`, and `max_objects` (default 50, at most 500, taken in name order).
The answer says how many objects matched and whether it was cut. A relationship is written when
both its ends are in the answer. It is read-only, and a reader with a restricted scope may call
it: it reads through the same store as `ekos_search`.

The Python package has the same read:

```python
import ekos
kb = ekos.open("path/to/workspace")
export = kb.rdf(kinds=["Table", "View"], format="trig", include=["provenance"])
export.text          # the dataset
export.truncated     # True when more than max_objects matched
```

For the whole ledger as a file, run `ekos export rdf` (from Python: `project.run("export",
"rdf", out="ledger.nq")`).

## A SKOS vocabulary as input

The other direction is narrow on purpose. `[semantics] ontology` (business semantics, RFC 0170)
names the vocabulary EKOS suggests mappings from. Beside the YAML list it takes a SKOS file
written in Turtle:

```toml
[semantics]
enabled = true
ontology = "vocab/finance.ttl"     # .ttl, .turtle or .nt
```

```turtle
@prefix skos:   <http://www.w3.org/2004/02/skos/core#> .
@prefix schema: <https://schema.org/> .

schema:Invoice a skos:Concept ;
    skos:prefLabel "Invoice"@en, "Rechnung"@de ;
    skos:altLabel  "bill"@en .
```

- A term is any IRI with a `skos:prefLabel`, or without one an `rdfs:label`. Its label is the
  untagged one, else the English one, else the first by language tag. `skos:altLabel`,
  `skos:hiddenLabel` and the labels in other languages are synonyms.
- Its id is the IRI, shortened with a prefix the file declares (`schema:Invoice`).
- A `skos:ConceptScheme` or `skos:Collection` is not a term. A blank node is skipped.
- Only names are read. `skos:exactMatch`, `skos:broader`, definitions and every other statement
  are ignored: a vocabulary gives EKOS names to suggest and never facts.
- The file gives the same suggestions as a YAML file listing the same terms, and they are the
  same kind of thing: an exact word match with a label is an *exact* suggestion, with a synonym a
  *close* one, exported as `ekos:suggestedMapping` in `graph/claims` and never as
  `skos:exactMatch`.
- RDF/XML (`.rdf`, `.owl`) is not read. Convert it first, for example
  `riot --output=turtle thesaurus.rdf > thesaurus.ttl`.

EKOS does not import RDF as facts and does no ontology alignment.

## Checking an export yourself

```bash
scripts/rdf-validate.sh --out rdf-report              # the TPC-DS fixture; downloads Apache Jena
scripts/rdf-validate.sh --out rdf-report --ledgersmb  # and LedgerSMB, cloned at a pinned tag
```

The script compiles the fixture, exports all three formats and the vocabulary, runs
`riot --validate` on each, loads the N-Quads into TDB2 and compares the per-graph counts a SPARQL
query returns with the ones the export states. One riot warning is reported, not failed on:
U+FFFD in a string, which is in the ledger when a source file was not valid UTF-8 (two evidence
fragments in LedgerSMB). `.github/workflows/rdf.yml` runs it on every
change to the exporter. It also runs the queries of `docs/sparql/` in Jena and in
`ekos sparql` and fails when the two engines return different rows.
