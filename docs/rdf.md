# RDF export

`ekos export rdf` writes a compiled ledger as an RDF 1.1 dataset: every object, every
relationship and the evidence each was derived from, as N-Quads, TriG or Turtle. Load the file
into the triple store you already run (Apache Jena, GraphDB, Stardog, Neptune, Oxigraph) and
query it there.

It is an export, not a storage change: the ledger is read, never written, and no RDF store is
involved in compiling. Design and measurements: [RFC 0270](https://github.com/alexeyban/EKOS/blob/main/ekos/docs/rfcs/0270-rdf-export.md).

```bash
ekos export rdf --out shop.nq                              # N-Quads: facts and their evidence
ekos export rdf --out shop.trig                            # the same dataset, with prefixes
ekos export rdf --out facts.ttl                            # Turtle: the facts alone
ekos export rdf --include claims,provenance --out all.nq   # also what is pending review
ekos export rdf --as-of 2026-10-01T00:00:00Z --out then.nq # the ledger as it stood then
ekos export rdf --kinds Table,View --rel-kinds ForeignKey --out schema.nq
ekos export rdf --base-iri https://kg.example.com/shop/ --out shop.nq
ekos export rdf --vocabulary > ekos.ttl                    # the vocabulary; reads no ledger
```

Without `--out` the dataset goes to standard output. The format is `--format nquads|trig|turtle`,
or the extension of `--out` (`.nq`, `.trig`, `.ttl`), or N-Quads.

## What is promised

RDF 1.1 itself says software cannot conform to it directly, so the claim here is three things
that can be checked:

1. **Syntax.** Every file is N-Quads 1.1, TriG 1.1 or Turtle 1.1. EKOS writes with the Oxigraph
   project's `oxttl`; CI reads the files back with Apache Jena (`riot --validate`), loads them into
   a Jena TDB2 store and counts each graph in SPARQL.
2. **Abstract syntax.** Every subject, predicate and graph name is an absolute IRI; every object is
   an absolute IRI or a literal with a datatype. There are no blank nodes.
3. **No change of meaning.** What the ledger holds as pending review is not a fact in the export
   (see [Hypotheses](#hypotheses-stay-hypotheses)).

The export is deterministic: quads are sorted, and an unchanged ledger exported twice with the
same options gives the same bytes.

EKOS does not claim OWL semantics, reasoning or SHACL, and `ekos export rdf` is not a SPARQL
endpoint.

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
nodes). The cost: a nested value, a table's `columns` among them, is opaque to SPARQL.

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
hides. In the web console the command is in the Commands tab with class `read`.

## Example queries

After loading an export with claims and provenance into a SPARQL store:

```sparql
PREFIX ekos:  <https://ekos.dev/ns#>
PREFIX ekosr: <https://ekos.dev/ns/rel#>
PREFIX prov:  <http://www.w3.org/ns/prov#>
PREFIX rdfs:  <http://www.w3.org/2000/01/rdf-schema#>

# Every table that refers to `customers`, with the source line that says so
SELECT ?table ?path ?line WHERE {
  GRAPH <urn:ekos:graph/facts> {
    ?customers a ekos:Table ; rdfs:label "customers" .
    ?t ekosr:ForeignKey ?customers ; rdfs:label ?table .
    ?r ekos:from ?t ; ekos:to ?customers ; prov:wasDerivedFrom ?e .
  }
  GRAPH <urn:ekos:graph/provenance> { ?e ekos:sourcePath ?path . OPTIONAL { ?e ekos:line ?line } }
}

# What is waiting for review
SELECT ?kind (COUNT(*) AS ?n) WHERE {
  GRAPH <urn:ekos:graph/claims> { ?r a ekos:Relationship ; ekos:relationshipKind ?kind }
} GROUP BY ?kind
```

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
change to the exporter.
