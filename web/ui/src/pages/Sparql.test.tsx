import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mockDownload } from "../test/mockDownload";
import { Sparql } from "./Sparql";

type Reply = { status?: number; type?: string; truncated?: boolean; body: string };

function mockFetch(replies: Reply[]) {
  const calls: { url: string; init: RequestInit }[] = [];
  const fetchMock = vi.fn(async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    const reply = replies[Math.min(calls.length - 1, replies.length - 1)];
    return new Response(reply.body, {
      status: reply.status ?? 200,
      headers: {
        "Content-Type": reply.type ?? "application/sparql-results+json",
        "X-Ekos-Truncated": reply.truncated ? "true" : "false",
      },
    });
  });
  vi.stubGlobal("fetch", fetchMock);
  return calls;
}

function open(search = "") {
  render(
    <MemoryRouter initialEntries={[`/w/shop/sparql${search}`]}>
      <Routes>
        <Route path="/w/:id/sparql" element={<Sparql />} />
      </Routes>
    </MemoryRouter>,
  );
}

const SELECT = JSON.stringify({
  head: { vars: ["table", "name"] },
  results: {
    bindings: [
      { table: { type: "uri", value: "urn:uuid:1" }, name: { type: "literal", value: "orders" } },
      { table: { type: "uri", value: "https://ekos.dev/ns#Table" }, name: { type: "literal", value: "customers" } },
    ],
  },
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("Sparql page", () => {
  it("sends the query as the body and draws the rows", async () => {
    const calls = mockFetch([{ body: SELECT }]);
    open();
    const box = screen.getByLabelText("SPARQL query");
    fireEvent.change(box, { target: { value: "SELECT ?table ?name WHERE { ?table rdfs:label ?name }" } });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "query answer" });
    expect(calls[0].url).toBe("/api/workspaces/shop/sparql?include=provenance&max_rows=1000");
    expect(calls[0].init.method).toBe("POST");
    expect(calls[0].init.body).toBe("SELECT ?table ?name WHERE { ?table rdfs:label ?name }");
    expect((calls[0].init.headers as Record<string, string>)["Content-Type"]).toBe("application/sparql-query");
    expect(screen.getByText("orders")).toBeInTheDocument();
    // A known IRI is shortened; the whole IRI stays in the cell's title.
    expect(screen.getByText("ekos:Table")).toHaveAttribute("title", "https://ekos.dev/ns#Table");
    expect(screen.getByTestId("sparql-count").textContent).toMatch(/^2 rows · /);
  });

  it("loads the claims graph when asked, and an example that needs it ticks the box", async () => {
    const calls = mockFetch([{ body: SELECT }]);
    open();
    fireEvent.change(screen.getByLabelText("example queries"), { target: { value: "6" } });
    expect((screen.getByLabelText("SPARQL query") as HTMLTextAreaElement).value).toContain("graph/claims");
    expect(screen.getByRole("checkbox")).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "query answer" });
    expect(calls[0].url).toContain("include=claims%2Cprovenance");
  });

  it("shows yes or no for ASK, a graph as text, and says when the answer was cut", async () => {
    mockFetch([
      { body: JSON.stringify({ head: {}, boolean: true }) },
      { body: "<urn:a> <urn:b> <urn:c> .\n", type: "text/turtle; charset=utf-8", truncated: true },
    ]);
    open();
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect((await screen.findByTestId("sparql-boolean")).textContent).toBe("yes");
    expect(screen.getByRole("button", { name: "Download CSV" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    expect((await screen.findByLabelText("graph answer")).textContent).toContain("<urn:a>");
    expect(screen.getByRole("status").textContent).toContain("cut at 1000 rows");
  });

  it("shows the server's reason when a query is refused, and Ctrl+Enter runs", async () => {
    const calls = mockFetch([
      { status: 400, type: "application/json", body: JSON.stringify({ detail: "not a SPARQL query: expected SELECT" }) },
    ]);
    open();
    const box = screen.getByLabelText("SPARQL query");
    fireEvent.change(box, { target: { value: "DELETE WHERE { ?s ?p ?o }" } });
    fireEvent.keyDown(box, { key: "Enter", ctrlKey: true });
    expect(await screen.findByText(/not a SPARQL query/)).toBeInTheDocument();
    expect(calls).toHaveLength(1);
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("downloads the same query as CSV", async () => {
    const calls = mockFetch([{ body: SELECT }, { body: "table,name\r\nurn:uuid:1,orders\r\n", type: "text/csv" }]);
    const download = mockDownload();
    open();
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    await screen.findByRole("table", { name: "query answer" });
    fireEvent.click(screen.getByRole("button", { name: "Download CSV" }));
    await waitFor(() => expect(download.click).toHaveBeenCalled());
    expect((calls[1].init.headers as Record<string, string>).Accept).toBe("text/csv");
    expect(download.lastFilename()).toBe("shop-query.csv");
  });

  it("does not run an empty query", () => {
    mockFetch([{ body: SELECT }]);
    open();
    fireEvent.change(screen.getByLabelText("SPARQL query"), { target: { value: "   " } });
    expect(screen.getByRole("button", { name: "Run" })).toBeDisabled();
  });

  it("takes a query and the claims graph from the link, and offers a link back", async () => {
    mockFetch([{ body: SELECT }]);
    const writeText = vi.fn(async () => {});
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    open("?query=ASK+%7B%7D&claims=1");
    expect((screen.getByLabelText("SPARQL query") as HTMLTextAreaElement).value).toBe("ASK {}");
    expect(screen.getByRole("checkbox")).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Copy link" }));
    await screen.findByRole("button", { name: "Link copied" });
    expect(writeText).toHaveBeenCalledWith(expect.stringContaining("/w/shop/sparql?query=ASK+%7B%7D&claims=1"));
  });

  it("offers the whole ledger as a file, in the format and with the graphs chosen", () => {
    mockFetch([{ body: SELECT }]);
    open();
    const link = screen.getByRole("link", { name: "Download" });
    expect(link).toHaveAttribute("href", "/api/workspaces/shop/rdf?format=nquads&include=provenance");
    fireEvent.change(screen.getByLabelText("RDF format"), { target: { value: "jsonld" } });
    fireEvent.click(screen.getByRole("checkbox"));
    expect(screen.getByRole("link", { name: "Download" })).toHaveAttribute(
      "href",
      "/api/workspaces/shop/rdf?format=jsonld&include=claims%2Cprovenance",
    );
  });
});
