import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import { CatalogOpenLineage, type OlRuns, eventLine } from "./CatalogOpenLineage";
import { edgeClass, originWords, viaWords } from "./lineage-shared";

afterEach(() => vi.restoreAllMocks());

const runs: OlRuns = {
  total: 1,
  imported_edges: { tables: 1, columns: 1 },
  external_assets: 1,
  note: "imported edges are proposals",
  runs: [
    {
      job: "airflow.summaries",
      run_id: "r1",
      state: "COMPLETE",
      events: [
        { event_type: "START", event_time: "2026-12-23T09:00:00Z", producer: "p" },
        { event_type: "COMPLETE", event_time: "2026-12-23T09:05:00Z", producer: "p" },
      ],
      inputs: [{ namespace: "postgres://db", name: "tpcds.public.customer", asset: "script/postgres/customer", external: false, fields: 0, column_lineage: 0, counts: {} }],
      outputs: [{ namespace: "s3://b", name: "marts.summary", asset: "openlineage/s3://b/marts.summary", external: true, fields: 0, column_lineage: 1, counts: {} }],
      dropped: ["job.sql"],
    },
  ],
};

describe("OpenLineage", () => {
  it("words imported edges as proposals with their runs", () => {
    expect(edgeClass({ origin: "imported" })).toBe("ln-edge ln-edge-imported");
    expect(edgeClass({ origin: "name" })).toBe("ln-edge ln-edge-name");
    expect(edgeClass({ origin: "compiled" })).toBe("ln-edge");
    expect(originWords({ origin: "imported", evidence: ["airflow.summaries r1"] })).toBe(
      "imported from another tool's run (airflow.summaries r1), a proposal",
    );
    expect(originWords({ origin: "compiled" })).toBe("");
    expect(viaWords("openlineage")).toMatch(/OpenLineage/);
    expect(eventLine(runs.runs[0])).toBe("START → COMPLETE · 2026-12-23T09:05:00Z");
    expect(eventLine({ events: [] })).toBe("no event");
  });

  it("lists each run with its matched and external datasets", async () => {
    vi.spyOn(client, "api").mockResolvedValue(runs);
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={qc}>
        <MemoryRouter initialEntries={["/w/w/catalog/openlineage"]}>
          <Routes>
            <Route path="/w/:id/catalog/openlineage" element={<CatalogOpenLineage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    expect(await screen.findByText("airflow.summaries")).toBeTruthy();
    expect(screen.getByRole("link", { name: "script/postgres/customer" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "s3://b/marts.summary" })).toBeTruthy();
    expect(screen.getByText("external")).toBeTruthy();
    expect(screen.getByText(/1 facet\(s\)/)).toBeTruthy();
  });
});
