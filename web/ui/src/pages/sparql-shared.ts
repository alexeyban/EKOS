// RFC 0270 — what the SPARQL page does that is not React: the example queries, turning a W3C
// result document into rows, and writing an IRI the way a person reads it.

/** The prefixes the engine knows without a PREFIX line (`ekos_rdf_gen::iri::PREFIXES`). */
export const PREFIXES: [string, string][] = [
  ["ekosc", "https://ekos.dev/ns/custom#"],
  ["ekosr", "https://ekos.dev/ns/rel#"],
  ["ekosp", "https://ekos.dev/ns/prop#"],
  ["ekos", "https://ekos.dev/ns#"],
  ["rdfs", "http://www.w3.org/2000/01/rdf-schema#"],
  ["rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"],
  ["xsd", "http://www.w3.org/2001/XMLSchema#"],
  ["prov", "http://www.w3.org/ns/prov#"],
];

export type Example = { title: string; claims?: boolean; query: string };

/** Queries that run on any compiled project. `claims` marks one that needs the claims graph. */
export const EXAMPLES: Example[] = [
  {
    title: "Objects per kind",
    query: "SELECT ?kind (COUNT(?object) AS ?count) WHERE {\n  ?object ekos:kind ?kind\n}\nGROUP BY ?kind\nORDER BY DESC(?count)",
  },
  {
    title: "Every table",
    query: "SELECT ?table ?name WHERE {\n  ?table a ekos:Table ;\n         rdfs:label ?name .\n}\nORDER BY ?name\nLIMIT 200",
  },
  {
    title: "Foreign keys, with the columns",
    query:
      "SELECT ?from ?to ?columns WHERE {\n  ?fk ekos:relationshipKind ekosr:ForeignKey ;\n      ekos:from ?a ;\n      ekos:to ?b .\n  ?a rdfs:label ?from .\n  ?b rdfs:label ?to .\n  OPTIONAL { ?fk ekosp:fk_desc ?columns }\n}\nORDER BY ?from ?to\nLIMIT 200",
  },
  {
    title: "The most referenced tables",
    query:
      "SELECT ?name (COUNT(?other) AS ?referrers) WHERE {\n  ?other ekosr:ForeignKey ?table .\n  ?table rdfs:label ?name .\n}\nGROUP BY ?name\nORDER BY DESC(?referrers)\nLIMIT 20",
  },
  {
    title: "Columns of the tables, with types",
    query:
      "SELECT ?table ?ordinal ?column ?type WHERE {\n  ?t a ekos:Table ;\n     rdfs:label ?table ;\n     ekos:hasColumn ?c .\n  ?c rdfs:label ?column ;\n     ekos:ordinal ?ordinal .\n  OPTIONAL { ?c ekos:dataType ?type }\n}\nORDER BY ?table ?ordinal\nLIMIT 500",
  },
  {
    title: "Where a fact was read from (evidence)",
    query:
      "SELECT ?name ?path ?line WHERE {\n  ?table a ekos:Table ;\n         rdfs:label ?name ;\n         prov:wasDerivedFrom ?evidence .\n  GRAPH <urn:ekos:graph/provenance> {\n    ?evidence ekos:sourcePath ?path .\n    OPTIONAL { ?evidence ekos:line ?line }\n  }\n}\nORDER BY ?name\nLIMIT 200",
  },
  {
    title: "What is waiting for review",
    claims: true,
    query:
      "SELECT ?name ?kind ?status WHERE {\n  GRAPH <urn:ekos:graph/claims> {\n    ?claim ekos:status ?status ;\n           ekos:kind ?kind ;\n           rdfs:label ?name .\n  }\n}\nORDER BY ?kind ?name\nLIMIT 200",
  },
];

/** An IRI as `ekos:Table` when a known prefix fits and the rest is a plain name, else as is. */
export function compact(iri: string): string {
  for (const [prefix, namespace] of PREFIXES) {
    if (iri.startsWith(namespace)) {
      const local = iri.slice(namespace.length);
      if (/^[\p{L}\p{N}_-]+$/u.test(local)) return `${prefix}:${local}`;
    }
  }
  return iri;
}

type Term = { type: string; value: string };
export type ResultDocument = {
  head?: { vars?: string[] };
  boolean?: boolean;
  results?: { bindings: Record<string, Term>[] };
};

/** One row: a key that is stable for the answer it came with, and a cell per column name. */
export type Row = { key: string; cells: Record<string, Cell> };

export type Answer =
  | { kind: "boolean"; value: boolean }
  | { kind: "rows"; columns: string[]; rows: Row[] }
  | { kind: "graph"; text: string };

/** One cell: its text, and whether it is an IRI (shown shortened, with the whole IRI as a title). */
export type Cell = { text: string; iri?: string };

/** A SPARQL JSON result document as a table or a yes/no. */
export function toAnswer(doc: ResultDocument): Answer {
  if (typeof doc.boolean === "boolean") return { kind: "boolean", value: doc.boolean };
  const columns = doc.head?.vars ?? [];
  const rows = (doc.results?.bindings ?? []).map((binding, position): Row => {
    const cells: Record<string, Cell> = {};
    for (const name of columns) {
      const term = binding[name];
      if (!term) cells[name] = { text: "" };
      else if (term.type === "uri") cells[name] = { text: compact(term.value), iri: term.value };
      else cells[name] = { text: term.value };
    }
    return { key: `row-${position + 1}`, cells };
  });
  return { kind: "rows", columns, rows };
}

/** The request for one query: the path with its options, for `fetch`. */
export function sparqlPath(workspace: string, opts: { claims: boolean; maxRows: number }): string {
  const query = new URLSearchParams({
    include: opts.claims ? "claims,provenance" : "provenance",
    max_rows: String(opts.maxRows),
  });
  return `/api/workspaces/${encodeURIComponent(workspace)}/sparql?${query.toString()}`;
}

/** Everything the ledger states about one object, for the object panel's link. The object's
 * IRI is `urn:uuid:<id>` unless the project sets `[rdf] base-iri`; the comment says what to
 * change then, since this page cannot know the base. */
export function describeObjectQuery(id: string): string {
  return [
    "# Everything stated about one object, and what refers to it.",
    "# With [rdf] base-iri set, its IRI is <base>object/<id> instead.",
    "SELECT ?subject ?property ?value WHERE {",
    `  VALUES ?object { <urn:uuid:${id}> }`,
    "  { ?object ?property ?value . BIND(?object AS ?subject) }",
    "  UNION",
    "  { ?subject ?property ?object . BIND(?object AS ?value) }",
    "}",
    "ORDER BY ?subject ?property",
  ].join("\n");
}

/** A link to the SPARQL page with a query (and the claims graph) already filled in. */
export function sparqlPageHref(workspace: string, query: string, claims = false): string {
  const params = new URLSearchParams({ query });
  if (claims) params.set("claims", "1");
  return `/w/${workspace}/sparql?${params.toString()}`;
}
