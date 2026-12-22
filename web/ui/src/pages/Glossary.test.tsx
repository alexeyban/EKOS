import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import type { Me } from "../WorkspaceShell";
import { Glossary } from "./Glossary";
import { GlossaryTerm } from "./GlossaryTerm";
import {
  type TermPage,
  type TermSummary,
  changeText,
  conceptId,
  filterTerms,
  glossaryHref,
  impactCount,
  splitList,
  statusChip,
  statusWords,
  termHref,
} from "./glossary-shared";

const KEY = "Sales/Third party";
const CONCEPT = "0d3c2f8e-1b7a-5c4d-9e6f-a1b2c3d4e5f6";

const summary = (over: Partial<TermSummary> = {}): TermSummary => ({
  term: KEY,
  domain: "Sales",
  name: "Third party",
  status: "draft",
  definition: "A company or person the business deals with",
  synonyms: ["Customer"],
  owner: "ann",
  links: [{ asset: "dolibarr_db/dolibarr.llx_societe", how: "person" }],
  source: "person",
  changed_by: "sam",
  ...over,
});

const termPage = (over: Partial<TermPage> = {}): TermPage => ({
  ...summary(),
  history: [{ at: "2026-12-22T10:00:00Z", status: "draft", definition: "A company", changed_by: "sam" }],
  impact: { table: ["dolibarr_db/dolibarr.llx_societe", "lakehouse/silver/doli__llx_societe"], mart: ["lakehouse/gold/sales"] },
  since_approval: null,
  deciders: ["ann", "lee"],
  domain_known: true,
  ...over,
});

function mount(path: string, me: Me) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/w/:id" element={<Outlet context={me} />}>
            <Route path="catalog/glossary" element={<Glossary />} />
            <Route path="catalog/term" element={<GlossaryTerm />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const READER: Me = { mode: "oidc", email: "r@x.org", role: "read" };
const OWNER: Me = { mode: "oidc", email: "ann", role: "write", canOperate: true, canReview: true };

afterEach(() => vi.restoreAllMocks());

describe("glossary helpers", () => {
  it("links terms through the query string and says what a status means", () => {
    expect(termHref("w", KEY)).toBe("/w/w/catalog/term?key=Sales%2FThird%20party");
    expect(glossaryHref("w", { domain: "Sales" })).toBe("/w/w/catalog/glossary?domain=Sales");
    expect(glossaryHref("w")).toBe("/w/w/catalog/glossary");
    expect(statusChip("approved")).toBe("chip ok");
    expect(statusChip("changed")).toBe("chip warn");
    expect(statusWords({ status: "changed", approval: { by: "ann", at: "", digest: "" } })).toMatch(/no longer holds/);
    expect(statusWords({ status: "draft" })).toMatch(/nobody has approved/);
  });

  it("filters by name, synonym and definition, and reads lists and changes as text", () => {
    const ts = [summary(), summary({ term: "Sales/Invoice", name: "Invoice", synonyms: [], definition: "A bill" })];
    expect(filterTerms(ts, "customer").map((t) => t.name)).toEqual(["Third party"]);
    expect(filterTerms(ts, " BILL ").map((t) => t.name)).toEqual(["Invoice"]);
    expect(filterTerms(ts, "")).toHaveLength(2);
    expect(splitList("a, b\n\nc ,")).toEqual(["a", "b", "c"]);
    expect(changeText(null)).toBe("—");
    expect(changeText([])).toBe("—");
    expect(changeText(["x", "y"])).toBe("x, y");
    expect(conceptId(`concept:${CONCEPT}`)).toBe(CONCEPT);
    expect(conceptId("person")).toBeNull();
    expect(impactCount({ table: ["a", "b"], mart: ["c"] })).toBe(3);
  });
});

describe("Glossary", () => {
  it("lists terms with their status and filters them on the page; a reader gets no writing controls", async () => {
    vi.spyOn(client, "api").mockImplementation((path: string) =>
      Promise.resolve(
        path.includes("/glossary/domains")
          ? { domains: [{ name: "Sales", state: "confirmed", owners: ["lee"], assets: 3 }] }
          : { total: 2, terms: [summary(), summary({ term: "Sales/Invoice", name: "Invoice", synonyms: [], status: "approved", definition: "A bill" })] },
      ),
    );
    mount("/w/ws1/catalog/glossary", READER);
    expect(await screen.findByRole("link", { name: "Third party" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Third party" }).getAttribute("href")).toBe(termHref("ws1", KEY));
    fireEvent.change(screen.getByLabelText("filter terms"), { target: { value: "bill" } });
    expect(screen.queryByRole("link", { name: "Third party" })).toBeNull();
    expect(screen.getByText("1 of 2 term(s)")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "New term" })).toBeNull();
  });

  it("loads proposals on request and adds one as a draft with its business meaning", async () => {
    vi.spyOn(client, "api").mockImplementation((path: string) =>
      Promise.resolve(
        path.includes("/glossary/domains")
          ? { domains: [{ name: "Sales", state: "confirmed", owners: ["lee"], assets: 3 }] }
          : path.includes("/glossary/proposals")
            ? { semantics: true, proposals: [{ name: "Preferred customer", definition: "flag Y", links: [], source: `concept:${CONCEPT}`, status: "hypothesis" }] }
            : { total: 0, terms: [] },
      ),
    );
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann", message: "" });
    mount("/w/ws1/catalog/glossary", OWNER);
    fireEvent.click(await screen.findByRole("button", { name: "Show proposals" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add as a draft" }));
    fireEvent.change(await screen.findByLabelText("domain"), { target: { value: "Sales" } });
    fireEvent.click(screen.getByRole("button", { name: "Add the draft" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/ws1/glossary/term", {
        key: "Sales/Preferred customer",
        definition: null,
        synonyms: [],
        owner: null,
        links: [],
        from_concept: CONCEPT,
        reviewer: null,
      }),
    );
  });
});

describe("GlossaryTerm", () => {
  it("shows the definition, who may decide, what a change reaches and the versions", async () => {
    vi.spyOn(client, "api").mockResolvedValue(termPage());
    mount(`/w/ws1/catalog/term?key=${encodeURIComponent(KEY)}`, READER);
    expect(await screen.findByText("A company or person the business deals with")).toBeTruthy();
    expect(screen.getByText(/Only ann, lee may approve or deprecate it/)).toBeTruthy();
    expect(screen.getByText("What a change reaches (3)")).toBeTruthy();
    expect(screen.getByRole("link", { name: "lakehouse/gold/sales" })).toBeTruthy();
    expect(screen.getByText(/Deciding needs the review role/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Approve as it is now" })).toBeNull();
  });

  it("shows what changed since the approval and lets an owner approve it again", async () => {
    vi.spyOn(client, "api").mockResolvedValue(
      termPage({
        status: "changed",
        approval: { by: "ann", at: "2026-12-22T10:00:00Z", digest: "d" },
        since_approval: [{ field: "definition", approved: "A company", now: "A company or person the business deals with" }],
      }),
    );
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount(`/w/ws1/catalog/term?key=${encodeURIComponent(KEY)}`, OWNER);
    expect(await screen.findByText("Changed since ann approved it")).toBeTruthy();
    expect(screen.getByRole("cell", { name: "A company" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Approve as it is now" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/ws1/glossary/term/approve", { key: KEY, reviewer: null }),
    );
    expect(await screen.findByText("Recorded as ann.")).toBeTruthy();
  });

  it("never offers approval of a term without a definition", async () => {
    vi.spyOn(client, "api").mockResolvedValue(termPage({ definition: "" }));
    mount(`/w/ws1/catalog/term?key=${encodeURIComponent(KEY)}`, OWNER);
    const approve = await screen.findByRole("button", { name: "Approve as it is now" });
    expect((approve as HTMLButtonElement).disabled).toBe(true);
  });
});
