import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import type { Me } from "../WorkspaceShell";
import { Catalog } from "./Catalog";
import { CatalogAsset } from "./CatalogAsset";
import {
  type AssetPage,
  type Home,
  assetHref,
  labelsByColumn,
  pct,
  qualityChip,
  resultHref,
  scoreWords,
  searchQuery,
  trendShares,
} from "./catalog-shared";

const home = (over: Partial<Home> = {}): Home => ({
  current_compile: true,
  assets: { total: 120, by_type: { table: 10, column: 100 }, by_layer: { silver: 4 } },
  domains: { domains: [], unassigned: 14 },
  quality: {
    rules: 30,
    tables_without_rules: 0,
    domains: [{ domain: "(unassigned)", rules: 30, passed: 28, failed: 2, not_run: 0, score: 0.93, state: "scored", band: "warning" }],
    worst: [
      {
        asset: "lakehouse/silver/app__files",
        layer: "silver",
        score: { rules: 8, passed: 6, failed: 2, not_run: 0, score: 0.9, state: "scored", band: "warning", worst: [] },
      },
    ],
  },
  products: [
    {
      name: "sales_by_month",
      status: "proposal",
      owner: null,
      purpose: "Sales per month.",
      quality: { score: 1, state: "scored", band: "good" },
      missing_for_publication: ["an owner", "how to get access"],
    },
  ],
  terms: { total: 0, by_status: {} },
  labels: { review_state: true, per_label: [{ label: "email", own: 2, propagated: 1 }], exceptions: 0 },
  ...over,
});

const TABLE = "lakehouse/silver/app__customer";

const page = (over: Partial<AssetPage> = {}): AssetPage => ({
  asset: {
    id: "a1",
    type: "table",
    qualified_name: TABLE,
    name: "app__customer",
    system: "lakehouse",
    layer: "silver",
    object: "o1",
    kind: "Table",
  },
  description: [{ text: "Customers we invoice.", source: "source comment" }],
  about: { materialized: "table" },
  columns: [
    { name: "id", data_type: "integer" },
    { name: "email", data_type: "text" },
  ],
  lineage: {
    upstream: [{ name: "lakehouse/bronze/app.customer", asset: "b1", kind: "table", via: "depends_on" }],
    upstream_total: 1,
    downstream: [],
    downstream_total: 0,
    references: [],
    references_total: 0,
  },
  domain: null,
  terms: [],
  labels: [
    {
      node: `${TABLE}.email`,
      label: "email",
      level: "confidential",
      state: "applied",
      origin: "propagated",
      basis: "column lineage",
      path: ["crm/app.customer.email", `${TABLE}.email`],
    },
  ],
  quality: {
    score: { rules: 2, passed: 1, failed: 1, not_run: 0, score: 0.5, state: "scored", band: "failing", worst: [] },
    thresholds: { good: 0.95, warning: 0.8 },
    rules: [
      {
        rule: { id: "r1", asset: `${TABLE}.id`, check: "unique", dimension: "uniqueness", severity: "high", source: "dbt test" },
        result: { rule: "r1", outcome: "fail", failing: 3, basis: "named among the run's failing tests" },
      },
    ],
    trend: [
      { at: "t1", run_id: "x", passed: 2, tests: 2 },
      { at: "t2", run_id: "y", passed: 1, tests: 2 },
    ],
  },
  review: [],
  approvals: [{ subject: "pii", state: "stale", signed_by: "ann", decided: 3, items: 4 }],
  evidence: ["e1"],
  not_yet: ["policies (P6.17)"],
  ...over,
});

function mount(path: string) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const me: Me = { mode: "token", email: null, role: "read" };
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/w/:id" element={<Outlet context={me} />}>
            <Route path="catalog" element={<Catalog />} />
            <Route path="catalog/asset" element={<CatalogAsset />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.restoreAllMocks());

describe("catalog helpers", () => {
  it("never shows a missing score as zero, nor an unverified one as a grade", () => {
    expect(pct(null)).toBe("—");
    expect(scoreWords({ state: "no_rules", score: null })).toBe("no rules");
    expect(scoreWords({ state: "unverified", score: 1, band: "good" })).toBe("unverified");
    expect(scoreWords({ state: "scored", score: 0.9, band: "warning" })).toBe("90.0% warning");
    expect(qualityChip("unverified")).toBe("chip bad");
    expect(qualityChip(undefined)).toBe("chip");
  });

  it("links a qualified name as a query parameter, a term and a product to their pages", () => {
    expect(assetHref("w", "a/b.c d")).toBe("/w/w/catalog/asset?name=a%2Fb.c%20d");
    expect(resultHref("w", { type: "term", key: "sales/customer", name: "customer" })).toBe(
      "/w/w/catalog/term?key=sales%2Fcustomer",
    );
    expect(resultHref("w", { type: "product", key: "orders", name: "orders" })).toBe("/w/w/catalog/product?name=orders");
    expect(resultHref("w", { type: "table", qualified_name: "db/s.t", name: "t" })).toBe(assetHref("w", "db/s.t"));
  });

  it("groups a table's labels by column, builds a search and turns a trend into shares", () => {
    const m = labelsByColumn(TABLE, page().labels);
    expect([...m.keys()]).toEqual(["email"]);
    expect(searchQuery({ q: " customer ", type: "", label: "email" })).toBe("q=customer&label=email");
    expect(trendShares([{ passed: 1, tests: 2 }, { passed: 0, tests: 0 }])).toEqual([0.5]);
  });
});

describe("Catalog", () => {
  it("shows what the catalog holds, and says what is missing rather than showing it empty", async () => {
    vi.spyOn(client, "api").mockResolvedValue(home());
    mount("/w/ws1/catalog");
    expect(await screen.findByText("sales_by_month")).toBeTruthy();
    expect(screen.getByText(/To publish it needs: an owner, how to get access/)).toBeTruthy();
    expect(screen.getByText(/No governance domain yet/)).toBeTruthy();
    expect(screen.getByRole("link", { name: "lakehouse/silver/app__files" }).getAttribute("href")).toBe(
      assetHref("ws1", "lakehouse/silver/app__files"),
    );
  });

  it("searches through the address bar with the filters chosen", async () => {
    const api = vi.spyOn(client, "api").mockImplementation((path: string) =>
      Promise.resolve(
        path.includes("/catalog/search")
          ? { total: 1, current_compile: true, items: [{ type: "table", qualified_name: TABLE, name: "app__customer", labels: ["email"] }] }
          : home(),
      ),
    );
    mount("/w/ws1/catalog");
    await screen.findByText("sales_by_month");
    fireEvent.change(screen.getByLabelText("search text"), { target: { value: "customer" } });
    fireEvent.change(screen.getByLabelText("type"), { target: { value: "table" } });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(await screen.findByRole("link", { name: TABLE })).toBeTruthy();
    expect(api).toHaveBeenCalledWith("/workspaces/ws1/catalog/search?q=customer&type=table&limit=100");
  });
});

describe("CatalogAsset", () => {
  it("shows an asset's facets with how each is known", async () => {
    const api = vi.spyOn(client, "api").mockResolvedValue(page());
    mount(`/w/ws1/catalog/asset?name=${encodeURIComponent(TABLE)}`);
    expect(await screen.findByText("Customers we invoice.")).toBeTruthy();
    expect(api).toHaveBeenCalledWith(`/workspaces/ws1/catalog/asset?name=${encodeURIComponent(TABLE)}`);
    expect(screen.getByText("50.0% failing")).toBeTruthy();
    expect(screen.getByText("named among the run's failing tests")).toBeTruthy();
    expect(screen.getByText(/from crm\/app\.customer\.email/)).toBeTruthy();
    expect(screen.getByText(/No governance domain takes this asset/)).toBeTruthy();
    expect(screen.getByText("stale")).toBeTruthy();
    expect(screen.getByText(/Not built yet: policies/)).toBeTruthy();
    // Upstream links to the asset page by its id.
    expect(screen.getByRole("link", { name: "lakehouse/bronze/app.customer" }).getAttribute("href")).toBe(
      assetHref("ws1", "b1"),
    );
  });

  it("never grades an unverified asset", async () => {
    const p = page();
    p.quality!.score = { ...p.quality!.score, state: "unverified", band: null };
    vi.spyOn(client, "api").mockResolvedValue(p);
    mount(`/w/ws1/catalog/asset?name=${encodeURIComponent(TABLE)}`);
    expect(await screen.findByText("unverified")).toBeTruthy();
    expect(screen.getByText(/the number is not a grade/)).toBeTruthy();
  });
});

describe("CatalogAsset with a wide table", () => {
  it("shows the first columns, everything else above them, and all on request", async () => {
    const columns = Array.from({ length: 45 }, (_, i) => ({ name: `c${i}` }));
    vi.spyOn(client, "api").mockResolvedValue(page({ columns }));
    mount(`/w/ws1/catalog/asset?name=${encodeURIComponent(TABLE)}`);
    expect(await screen.findByText("c29")).toBeTruthy();
    expect(screen.queryByText("c30")).toBeNull();
    // The facets a reader looks for are above the list, not under 45 rows.
    const order = ["quality", "governance", "lineage", "review and sign-off", "columns"].map((n) =>
      screen.getByRole("region", { name: n }),
    );
    for (let i = 1; i < order.length; i++) {
      expect(order[i - 1].compareDocumentPosition(order[i]) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    fireEvent.click(screen.getByRole("button", { name: "Show all 45 columns" }));
    expect(screen.getByText("c44")).toBeTruthy();
  });
});
