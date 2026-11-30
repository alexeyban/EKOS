import { describe, expect, it } from "vitest";
import { compact, describeObjectQuery, EXAMPLES, sparqlPageHref, sparqlPath, toAnswer } from "./sparql-shared";

describe("compact", () => {
  it("shortens an IRI under a known prefix, the longest namespace first", () => {
    expect(compact("https://ekos.dev/ns#Table")).toBe("ekos:Table");
    expect(compact("https://ekos.dev/ns/rel#ForeignKey")).toBe("ekosr:ForeignKey");
    expect(compact("https://ekos.dev/ns/prop#fk_desc")).toBe("ekosp:fk_desc");
    expect(compact("http://www.w3.org/2000/01/rdf-schema#label")).toBe("rdfs:label");
  });
  it("leaves anything else as it is", () => {
    expect(compact("urn:uuid:1436f21b-70f8-5cc9-a6be-dfd0f80974e8")).toBe(
      "urn:uuid:1436f21b-70f8-5cc9-a6be-dfd0f80974e8",
    );
    expect(compact("https://ekos.dev/ns/prop#odd%20key")).toBe("https://ekos.dev/ns/prop#odd%20key");
    expect(compact("https://ekos.dev/ns#")).toBe("https://ekos.dev/ns#");
  });
});

describe("toAnswer", () => {
  it("reads an ASK document as yes or no", () => {
    expect(toAnswer({ head: {}, boolean: false })).toEqual({ kind: "boolean", value: false });
  });
  it("reads a SELECT document as rows in the head's column order, unbound as empty", () => {
    const answer = toAnswer({
      head: { vars: ["t", "name", "missing"] },
      results: {
        bindings: [
          {
            name: { type: "literal", value: "orders" },
            t: { type: "uri", value: "https://ekos.dev/ns#Table" },
          },
        ],
      },
    });
    expect(answer).toEqual({
      kind: "rows",
      columns: ["t", "name", "missing"],
      rows: [
        {
          key: "row-1",
          cells: {
            t: { text: "ekos:Table", iri: "https://ekos.dev/ns#Table" },
            name: { text: "orders" },
            missing: { text: "" },
          },
        },
      ],
    });
  });
  it("gives no rows for an empty document", () => {
    expect(toAnswer({})).toEqual({ kind: "rows", columns: [], rows: [] });
  });
});

describe("sparqlPath", () => {
  it("asks for evidence, and for claims only when told to", () => {
    expect(sparqlPath("acme.shop", { claims: false, maxRows: 1000 })).toBe(
      "/api/workspaces/acme.shop/sparql?include=provenance&max_rows=1000",
    );
    expect(sparqlPath("a b", { claims: true, maxRows: 5 })).toBe(
      "/api/workspaces/a%20b/sparql?include=claims%2Cprovenance&max_rows=5",
    );
  });
});

describe("examples", () => {
  it("name the claims graph only in an example that loads it", () => {
    for (const example of EXAMPLES) {
      expect(example.query.includes("graph/claims")).toBe(example.claims === true);
      expect(example.query).not.toMatch(/\b(INSERT|DELETE|LOAD|CLEAR|DROP)\b/);
    }
  });
});

describe("links to the page", () => {
  it("carry the query, and the claims graph only when it is wanted", () => {
    expect(sparqlPageHref("shop", "ASK { ?s ?p ?o }")).toBe("/w/shop/sparql?query=ASK+%7B+%3Fs+%3Fp+%3Fo+%7D");
    expect(sparqlPageHref("shop", "ASK {}", true)).toBe("/w/shop/sparql?query=ASK+%7B%7D&claims=1");
  });
  it("describe one object by its IRI, in both directions", () => {
    const query = describeObjectQuery("1436f21b-70f8-5cc9-a6be-dfd0f80974e8");
    expect(query).toContain("VALUES ?object { <urn:uuid:1436f21b-70f8-5cc9-a6be-dfd0f80974e8> }");
    expect(query).toContain("?object ?property ?value");
    expect(query).toContain("?subject ?property ?object");
    expect(query).not.toMatch(/\b(INSERT|DELETE)\b/);
  });
});
