# Your codebase as an RDF dataset: what we promised, what we did not, and how we checked

*Draft for Medium. Every number below is from a run named in the text. Framing follows RFC 0270 §5.*

EKOS compiles what an organisation already has — schemas, code, pipelines, documents — into a
ledger of objects, relationships and the evidence each one was derived from. Until this week the
ways to read that ledger were EKOS's own: a query language, a set of MCP tools for agents, a
Python package.

People who run a triple store asked a fair question: can I load it into what I already have?

Now they can. `ekos export rdf` writes the ledger as an RDF 1.1 dataset, and `ekos sparql`
answers SPARQL over the same data. This article is about the decisions that were harder than
the code, and about how the result was checked by software we did not write.

## What "RDF" means when a tool says it

RDF 1.1 itself says software cannot conform to it directly. So "RDF-compliant" is a claim nobody
can test, and we do not make it. We claim three things that can be tested:

1. **Syntax.** Every file is N-Quads 1.1, TriG 1.1, Turtle 1.1 or JSON-LD 1.1.
2. **Abstract syntax.** Every subject, predicate and graph name is an absolute IRI. Every object
   is an absolute IRI or a literal with a datatype. There are no blank nodes.
3. **No change of meaning.** What the ledger holds as pending review is not a fact in the export.

The third is the one that matters, and it is the one most exports get wrong.

## A hypothesis must not become a triple

EKOS proposes things. It notices that `customers` in the CRM schema and `cust_mstr` in the legacy
database look like the same entity. It reads a `CHECK (status IN ('A','L'))` and guesses what the
codes mean. Each proposal waits for a person, and until then it is marked as unreviewed
everywhere EKOS shows it.

The lazy mapping writes the first one as `<customers> owl:sameAs <cust_mstr>`. Load that into a
store with a reasoner and the two tables are one resource. Every property of one is a property
of the other. A guess has become a fact, in a place where nobody can see it was a guess.

So the export has four rules:

- **Something pending review is a node in its own graph (`graph/claims`) and never a plain
  edge.** The graph is written only when asked for.
- **An edge to a hypothesis is itself a claim.** Otherwise "hypothesis → table" would sit among
  the facts.
- **A rejected item is not written.**
- **A confirmed identity match is `ekosr:SameAs`, never `owl:sameAs`**, and a suggested mapping
  to your vocabulary is `ekos:suggestedMapping`, never `skos:exactMatch`. EKOS knows that a
  person agreed two records describe one thing. It does not know that every statement about one
  holds for the other, which is what OWL would say.

## Four graphs

| Graph | Holds |
|---|---|
| default | The export's own description: options, counts per graph, what was left out and why |
| `graph/facts` | Objects, and each relationship twice: as a plain edge for traversal, and as a node carrying its properties and evidence |
| `graph/provenance` | Evidence records: file, line, the source fragment. Linked with PROV-O's `prov:wasDerivedFrom` |
| `graph/claims` | What is pending review. Only with `--include claims` |

The description graph states how many quads each graph holds. That turns "did the store load
everything?" into a query.

## Checked by a parser and a store from another project

EKOS writes with the Oxigraph project's serializers. Passing the parser of the library you
wrote with proves little, so CI uses Apache Jena for the check:

- `riot --validate` on every file;
- the N-Quads and the JSON-LD loaded into a TDB2 store, and the quads per graph counted in
  SPARQL and compared with what the export states;
- eleven documented queries run in Jena and in `ekos sparql` on a TPC-DS schema, with the rows
  compared.

On LedgerSMB (an open-source ERP, cloned at tag 1.13.9), the job's summary reads:

```
ledgersmb: .nq      valid — 65,128,161 bytes; 2 literals hold U+FFFD from source text that was not UTF-8
ledgersmb: .trig    valid — 26,034,978 bytes
ledgersmb: .jsonld  valid — 43,898,417 bytes
ledgersmb: second export    byte-identical
ledgersmb: loaded into Jena TDB2, counted in SPARQL    372,646 quads in 3 named graphs, as stated
```

The U+FFFD line is there on purpose. One source file in LedgerSMB is not valid UTF-8, the ledger
holds the replacement character, and Jena warns about it. We report the warning and count it.
Hiding it would be easier.

The first run of that job failed, on exactly that warning. Finding that out is what the job is
for.

## A larger one: iDempiere

iDempiere is an open-source ERP. Its compiled ledger holds 156,487 objects — 1,233 of them
tables — with 232,652 relationships and 187,232 evidence records. The export:

| | |
|---|---|
| Quads | 5,164,712 |
| N-Quads | 881 MB |
| Time | 2 min 20 s |
| Peak memory | 3.2 GB |
| Ids that would change on a re-compile | 0 of 576,380 |
| Property values that are a JSON literal | 25% |

The last row is an honest cost. A list or a map in the ledger becomes one `rdf:JSON` literal,
because turning a list into repeated triples loses its order and an `rdf:List` needs blank
nodes. A nested value is therefore opaque to SPARQL. One exception was worth making: a table's
columns are also written as nodes, so this works:

```sparql
SELECT ?name ?type WHERE {
  ?t a ekos:Table ; rdfs:label "c_order" ; ekos:hasColumn ?c .
  ?c rdfs:label ?name ; ekos:ordinal ?o ; ekos:primaryKey true .
  OPTIONAL { ?c ekos:dataType ?type }
} ORDER BY ?o
```

```
name,type
c_order_id,"numeric(10,0)"
```

## SPARQL without running a store

`ekos sparql` builds that export in memory and hands the query to Oxigraph's engine. The engine
is theirs; we are not a SPARQL implementation and not a triple store. What EKOS adds is small
and deliberate:

- A query that names no graph reads the facts. Evidence and claims are reached by naming their
  graph, so a casual `?t a ekos:Table` cannot return a hypothesis.
- Only a query is accepted. An update is a syntax error, and the engine is built without a
  network client, so `SERVICE` cannot reach anything.
- A read scope applies: someone allowed to see part of a project queries that part.

One query rebuilds the export, which on iDempiere costs the same 2 minutes 20 seconds. So the
MCP server and the web console keep the store in memory until the ledger changes. Measured on
the same ledger: the first query took 139 seconds, and the next five took between 0.01 and 0.17
seconds. One of them asks which tables reach `c_bpartner` through any chain of foreign keys:

```sparql
SELECT (COUNT(DISTINCT ?x) AS ?n) WHERE {
  ?t a ekos:Table ; rdfs:label ?l . FILTER(LCASE(?l) = 'c_bpartner')
  ?x ekosr:ForeignKey+ ?t
}
```

630 tables, in 0.02 seconds. Keeping that store costs 2.7 GB of memory for 5 million quads.

## What it does not do

- **No OWL, no reasoning, no SHACL.** The vocabulary is RDFS: classes, properties, labels,
  comments. It is at [ekos.dev/ns](https://ekos.dev/ns).
- **No alignment to schema.org, DCAT or FIBO.** A project brings its own vocabulary, and EKOS
  suggests matches by exact words. It reads SKOS labels for that, and nothing else from the
  file: your vocabulary's `skos:exactMatch` is its author's claim, not something your sources
  state.
- **It does not import RDF as facts.** The ledger is filled by compiling sources.
- **RDF is not the storage.** The export is a rendering. No triple store is involved in
  compiling.

One more thing we should say. The SPARQL engine's latest release depends on an XML library
version with two published advisories, both in XML reading. EKOS reads no XML through it, the
exception is written down in the audit script with the reason, and it ends by itself when the
engine is upgraded. We would rather you read that here than find it.

## Try it

```bash
ekos export rdf --out project.nq                      # facts and their evidence
ekos export rdf --include claims,provenance --out all.trig
ekos sparql 'SELECT ?n WHERE { ?t a ekos:Table ; rdfs:label ?n } ORDER BY ?n'
scripts/rdf-validate.sh --ledgersmb                   # the Jena checks, on your machine
```

The mapping, the eleven queries and the design record:

- Guide: https://ekos.dev/docs/usage/rdf.html
- Queries: https://github.com/alexeyban/EKOS/tree/main/docs/sparql
- Design and measurements (RFC 0270): https://github.com/alexeyban/EKOS/blob/main/ekos/docs/rfcs/0270-rdf-export.md

EKOS is open source (MIT). The RDF export and SPARQL are on `main` and will be in the release
after 1.7.0.
