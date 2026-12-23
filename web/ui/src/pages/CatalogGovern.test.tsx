import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import type { Me } from "../WorkspaceShell";
import { CatalogHealth } from "./CatalogHealth";
import { CatalogProduct } from "./CatalogProduct";
import { CatalogQuality } from "./CatalogQuality";
import {
  type HealthItem,
  type HealthPage,
  type ProductPage,
  type QualityList,
  actionHref,
  bandOf,
  coverage,
  healthHref,
  productHref,
  qualityHref,
  ruleFor,
} from "./govern-shared";

const counts = (over: Partial<HealthPage["domains"][number]["counts"]> = {}) => ({
  unowned: 0,
  undescribed: 0,
  no_rules: 0,
  failing: 0,
  unverified: 0,
  draft_terms: 0,
  unconfirmed_labels: 0,
  ...over,
});

const health = (over: Partial<HealthPage> = {}): HealthPage => ({
  current_compile: true,
  review_state: true,
  lists: ["unowned", "undescribed", "no_rules", "failing", "unverified", "draft_terms", "unconfirmed_labels"],
  domains: [
    {
      domain: "(unassigned)",
      owners: [],
      assets: 4467,
      owned: 0,
      columns: 17122,
      described: 12,
      terms: 0,
      approved_terms: 0,
      labels_own: 289,
      labels_confirmed: 0,
      counts: counts({ unowned: 4467, undescribed: 17110, unconfirmed_labels: 289 }),
    },
  ],
  estate: { open_conflicts: 311, stale_signoffs: [] },
  not_yet: ["open questions per domain"],
  ...over,
});

const label: HealthItem = {
  list: "unconfirmed_labels",
  domain: "(unassigned)",
  subject: "dolibarr_db/dolibarr.llx_societe.email",
  kind: "email",
  asset: "dolibarr_db/dolibarr.llx_societe",
  detail: "applied from column_name; masked downstream until a person decides",
  action: { kind: "confirm_label", words: "confirm it, or take it off with the reason" },
};

const unowned: HealthItem = {
  list: "unowned",
  domain: "(unassigned)",
  subject: "dolibarr_db/dolibarr.llx_societe",
  kind: "table",
  asset: "dolibarr_db/dolibarr.llx_societe",
  detail: "no domain's rules take it",
  action: { kind: "assign_domain", words: "add it to a domain with a rule" },
};

function mount(path: string, me: Me) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/w/:id" element={<Outlet context={me} />}>
            <Route path="catalog/health" element={<CatalogHealth />} />
            <Route path="catalog/quality" element={<CatalogQuality />} />
            <Route path="catalog/product" element={<CatalogProduct />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const READER: Me = { mode: "oidc", email: "r@x.org", role: "read" };
const STEWARD: Me = { mode: "oidc", email: "ann", role: "write", canOperate: true, canReview: true, canAdmin: true };

afterEach(() => vi.restoreAllMocks());

describe("govern helpers", () => {
  it("links lists, products and quality filters through the query string", () => {
    expect(healthHref("w")).toBe("/w/w/catalog/health");
    expect(healthHref("w", "unowned", "(unassigned)")).toBe("/w/w/catalog/health?list=unowned&domain=unassigned");
    expect(productHref("w", "Sales by month")).toBe("/w/w/catalog/product?name=Sales+by+month");
    expect(qualityHref("w", { band: "failing", layer: "" })).toBe("/w/w/catalog/quality?band=failing");
    expect(ruleFor("db/s.t")).toBe("qualified:db/s.t");
    expect(coverage(12, 17122)).toBe("12 of 17,122 (0 %)");
    expect(coverage(0, 0)).toBe("none to cover");
    expect(bandOf({ state: "unverified", band: "good" })).toBe("unverified");
    expect(bandOf({ state: "scored", band: "warning" })).toBe("warning");
  });

  it("sends an item to the page where its action is done, or keeps it here", () => {
    expect(actionHref("w", { ...label, action: { kind: "open_term", words: "" }, subject: "Sales/Revenue" })).toBe(
      "/w/w/catalog/term?key=Sales%2FRevenue",
    );
    expect(actionHref("w", { ...unowned, action: { kind: "open_asset", words: "" } })).toMatch(/catalog\/asset\?name=/);
    expect(actionHref("w", label)).toBeNull();
    expect(actionHref("w", unowned)).toBeNull();
  });
});

describe("estate health", () => {
  it("shows each count as a link to its list, and the estate's conflicts", async () => {
    vi.spyOn(client, "api").mockResolvedValue(health());
    mount("/w/w/catalog/health", READER);
    const link = await screen.findByRole("link", { name: "4467 assets without an owner in (unassigned)" });
    expect(link.getAttribute("href")).toBe("/w/w/catalog/health?list=unowned&domain=unassigned");
    expect(screen.getByText("12 of 17,122 (0 %)")).toBeTruthy();
    expect(screen.getByRole("link", { name: "311 open conflict(s)" }).getAttribute("href")).toBe("/w/w/conflicts");
    expect(screen.getByText("open questions per domain")).toBeTruthy();
  });

  it("lets a reviewer confirm a label, and a downgrade needs its reason", async () => {
    vi.spyOn(client, "api").mockResolvedValue(
      health({ list: { name: "unconfirmed_labels", domain: null, total: 1, items: [label] } }),
    );
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount("/w/w/catalog/health?list=unconfirmed_labels", STEWARD);
    const off = await screen.findByRole("button", { name: "Take it off" });
    expect((off as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Confirm email" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/label/confirm", {
        column: label.subject,
        label: "email",
        reason: null,
        reviewer: null,
      }),
    );
    expect(await screen.findByText(`email on ${label.subject}: confirmed, recorded as ann.`)).toBeTruthy();
  });

  it("never offers a reader the decision or the domain form", async () => {
    vi.spyOn(client, "api").mockResolvedValue(
      health({ list: { name: "unowned", domain: null, total: 2, items: [unowned, label] } }),
    );
    mount("/w/w/catalog/health?list=unowned", READER);
    expect(await screen.findByText(/add it to a domain with a rule \(an admin's\)/)).toBeTruthy();
    expect(screen.getByText(/needs the review role/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Confirm/ })).toBeNull();
  });

  it("opens the domain form with a rule that takes exactly the asset", async () => {
    vi.spyOn(client, "api").mockResolvedValue(
      health({ list: { name: "unowned", domain: null, total: 1, items: [unowned] } }),
    );
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount("/w/w/catalog/health?list=unowned", STEWARD);
    fireEvent.click(await screen.findByRole("button", { name: "add it to a domain with a rule" }));
    fireEvent.change(screen.getByLabelText("domain"), { target: { value: "Sales" } });
    fireEvent.change(screen.getByLabelText(/^owner/), { target: { value: "ann" } });
    fireEvent.click(screen.getByRole("button", { name: "Save the domain" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/domain", {
        name: "Sales",
        owners: ["ann"],
        rules: ["qualified:dolibarr_db/dolibarr.llx_societe"],
        reviewer: null,
      }),
    );
  });
});

describe("quality", () => {
  it("lists tables worst first with what failed, and says what is not built", async () => {
    const q: QualityList = {
      rules: 10,
      thresholds: { good: 0.95, warning: 0.8 },
      tables_without_rules: 1,
      domains: [{ domain: "(unassigned)", rules: 10, passed: 9, failed: 1, not_run: 0, score: 0.9, state: "scored", band: "warning" }],
      total: 1,
      assets: [
        {
          asset: "lakehouse/silver/doli__llx_societe",
          layer: "silver",
          domain: null,
          score: {
            rules: 10,
            passed: 9,
            failed: 1,
            not_run: 0,
            score: 0.9,
            state: "scored",
            band: "warning",
            worst: [
              {
                asset: "lakehouse/silver/doli__llx_societe.email",
                check: "not_null",
                severity: "high",
                result: { rule: "r1", outcome: "fail", basis: "run 42 failed not_null" },
              },
            ],
          },
        },
      ],
    };
    const api = vi.spyOn(client, "api").mockResolvedValue(q);
    mount("/w/w/catalog/quality?band=warning", READER);
    expect(await screen.findByText(/not_null on lakehouse\/silver\/doli__llx_societe.email/)).toBeTruthy();
    expect(api).toHaveBeenCalledWith("/workspaces/w/catalog/quality?band=warning&limit=500");
    expect(screen.getByText(/rule editor comes with them/)).toBeTruthy();
  });
});

describe("product page", () => {
  const page = (over: Partial<ProductPage> = {}): ProductPage => ({
    product: {
      name: "sales_by_month",
      purpose: "Revenue by month",
      owner: "ann",
      tables: ["lakehouse/gold/sales_by_month"],
      contents: [{ asset: "lakehouse/gold/sales_by_month.month", role: "dimension" }],
      reads: ["lakehouse/silver/doli__llx_facture"],
      terms: [],
      access: "",
      spec: {
        mart: "sales_by_month",
        path: "marts/sales_by_month.md",
        digest: "abcdef0123456789",
        approved_by: "ann",
        approved_at: "2026-12-20",
        model_matches_spec: true,
      },
      changed_by: "sam",
    },
    status: "draft",
    terms: [],
    quality: { rules: 2, passed: 2, failed: 0, not_run: 0, score: 1, state: "scored", band: "good", worst: [] },
    service_levels: { freshness_observed: [], freshness_stated: null, note: "observed, not a promise" },
    missing_for_publication: ["access"],
    history: [],
    ...over,
  });

  it("shows the approvals and keeps publishing shut while something is missing", async () => {
    vi.spyOn(client, "api").mockResolvedValue(page());
    mount("/w/w/catalog/product?name=sales_by_month", STEWARD);
    expect(await screen.findByText(/it was built from this approved specification/)).toBeTruthy();
    expect(screen.getByText("To publish it needs: access.")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Publish as it is now" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("publishes for its owner when nothing is missing", async () => {
    vi.spyOn(client, "api").mockResolvedValue(page({ missing_for_publication: [] }));
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount("/w/w/catalog/product?name=sales_by_month", STEWARD);
    fireEvent.click(await screen.findByRole("button", { name: "Publish as it is now" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/product/publish", {
        name: "sales_by_month",
        reviewer: null,
      }),
    );
  });

  it("sends only what an edit changed", async () => {
    vi.spyOn(client, "api").mockResolvedValue(page());
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount("/w/w/catalog/product?name=sales_by_month", STEWARD);
    fireEvent.change(await screen.findByLabelText("how to get access"), { target: { value: "Ask ann" } });
    fireEvent.click(screen.getByRole("button", { name: "Save a new version" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/product", {
        name: "sales_by_month",
        purpose: null,
        owner: null,
        domain: null,
        access: "Ask ann",
        terms: [],
        reviewer: null,
      }),
    );
  });
});
