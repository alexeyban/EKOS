import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import type { Me } from "../WorkspaceShell";
import { CatalogLineage } from "./CatalogLineage";
import {
  BOX,
  type LineageGraph,
  edgePath,
  layout,
  lineageHref,
  nodeAsset,
  qualityClass,
  shortName,
  viaWords,
} from "./lineage-shared";

const SILVER = "lakehouse/silver/app__customer";

const graph = (over: Partial<LineageGraph> = {}): LineageGraph => ({
  root: SILVER,
  level: "table",
  direction: "both",
  depth: 3,
  nodes: [
    { name: "crm_db/app.customer", type: "table", layer: "source", system: "crm_db", step: -2, labels: ["email"] },
    { name: "lakehouse/bronze/bronze_app.customer", type: "table", layer: "bronze", system: "lakehouse", step: -1, labels: [] },
    { name: SILVER, type: "table", layer: "silver", system: "lakehouse", step: 0, labels: ["email"], quality: "warning" },
    { name: "lakehouse/gold/gold__contacts", type: "table", layer: "gold", system: "lakehouse", step: 1, labels: [] },
  ],
  edges: [
    { from: "crm_db/app.customer", to: "lakehouse/bronze/bronze_app.customer", via: "same_table", origin: "name" },
    { from: "lakehouse/bronze/bronze_app.customer", to: SILVER, via: "depends_on", origin: "compiled" },
    { from: SILVER, to: "lakehouse/gold/gold__contacts", via: "depends_on", origin: "compiled" },
  ],
  truncated: false,
  outside: 1,
  not_yet: ["measures and charts: the Superset end lives in ekos-lakehouse (`lakehouse trace`)"],
  current_compile: true,
  ...over,
});

function mount(path: string) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const me: Me = { mode: "oidc", email: "r@x.org", role: "read" };
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/w/:id" element={<Outlet context={me} />}>
            <Route path="catalog/lineage" element={<CatalogLineage />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.restoreAllMocks());

describe("lineage layout", () => {
  it("puts each step in its own column, upstream on the left, and every edge left to right", () => {
    const l = layout(graph());
    expect(l.steps).toEqual([-2, -1, 0, 1]);
    const x = (n: string) => l.placed.get(n)?.x ?? -1;
    expect(x("crm_db/app.customer")).toBeLessThan(x("lakehouse/bronze/bronze_app.customer"));
    expect(x(SILVER)).toBeLessThan(x("lakehouse/gold/gold__contacts"));
    expect(l.width).toBe(BOX.pad * 2 + 4 * BOX.w + 3 * BOX.gapX);
    const a = l.placed.get(SILVER);
    const b = l.placed.get("lakehouse/gold/gold__contacts");
    expect(a && b && edgePath(a, b).startsWith(`M ${a.x + BOX.w} `)).toBe(true);
  });

  it("names, colours and links in words", () => {
    expect(shortName("short")).toBe("short");
    const long = "lakehouse/silver/a_very_long_model_name_that_does_not_fit";
    expect(shortName(long, 20)).toHaveLength(20);
    expect(shortName(long, 20).startsWith("…")).toBe(true);
    expect(qualityClass("unverified")).toBe("ln-bad");
    expect(qualityClass(undefined)).toBe("ln-none");
    expect(viaWords("same_table")).toBe("loaded as");
    expect(lineageHref("w", "db/s.t", { level: "column" })).toBe("/w/w/catalog/lineage?name=db%2Fs.t&level=column");
    expect(nodeAsset({ name: "db/s.t.email", type: "column" })).toBe("db/s.t");
    expect(nodeAsset({ name: "db/s.t", type: "table" })).toBe("db/s.t");
  });
});

describe("CatalogLineage", () => {
  it("draws the graph, marks a by-name edge as unconfirmed and names what is not built", async () => {
    const api = vi.spyOn(client, "api").mockResolvedValue(graph());
    mount(`/w/ws1/catalog/lineage?name=${encodeURIComponent(SILVER)}`);
    expect(await screen.findByRole("figure", { name: `lineage of ${SILVER}` })).toBeTruthy();
    expect(screen.getByText(/4 node\(s\), 3 edge\(s\)/)).toBeTruthy();
    expect(screen.getByText(/1 step\(s\) reach objects outside the catalog/)).toBeTruthy();
    expect(screen.getByText("by name, unconfirmed")).toBeTruthy();
    expect(screen.getByText(/Not shown yet: measures and charts/)).toBeTruthy();
    expect(api).toHaveBeenCalledWith(
      `/workspaces/ws1/catalog/lineage?name=${encodeURIComponent(SILVER)}&direction=both&depth=3&level=table`,
    );
    fireEvent.change(screen.getByLabelText("level"), { target: { value: "column" } });
    await waitFor(() =>
      expect(api).toHaveBeenLastCalledWith(
        `/workspaces/ws1/catalog/lineage?name=${encodeURIComponent(SILVER)}&direction=both&depth=3&level=column`,
      ),
    );
  });

  it("says when nothing is connected rather than drawing an empty box", async () => {
    vi.spyOn(client, "api").mockResolvedValue(
      graph({ nodes: [graph().nodes[2]], edges: [], outside: 0 }),
    );
    mount(`/w/ws1/catalog/lineage?name=${encodeURIComponent(SILVER)}`);
    expect(await screen.findByText("No lineage recorded")).toBeTruthy();
  });
});
