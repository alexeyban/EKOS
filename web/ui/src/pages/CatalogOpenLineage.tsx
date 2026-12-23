// RFC 0317 §5 (console P6.16) — OpenLineage in: the runs other tools posted, each dataset with the catalog asset it
// matched (or the external asset it became), what was dropped on the way in, and how many imported edges they add.
// Imported edges are proposals: the lineage page draws them dotted and never lets them replace a compiled edge.

import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { assetHref } from "./catalog-shared";

export interface OlDataset {
  namespace: string;
  name: string;
  asset: string | null;
  external: boolean;
  fields: number;
  column_lineage: number;
  counts: Record<string, number>;
}

export interface OlRun {
  job: string;
  run_id: string;
  state: string;
  events: { event_type: string; event_time: string; producer: string }[];
  inputs: OlDataset[];
  outputs: OlDataset[];
  dropped: string[];
}

export interface OlRuns {
  total: number;
  runs: OlRun[];
  imported_edges: { tables: number; columns: number };
  external_assets: number;
  note: string;
}

/** `START → COMPLETE` with the last event's time. */
export function eventLine(r: Pick<OlRun, "events">): string {
  if (r.events.length === 0) return "no event";
  const last = r.events[r.events.length - 1];
  return `${r.events.map((e) => e.event_type).join(" → ")} · ${last.event_time}`;
}

function Datasets({ workspace, side, list }: { workspace: string; side: string; list: OlDataset[] }) {
  if (list.length === 0) return null;
  return (
    <div>
      <span className="muted">{side}:</span>{" "}
      {list.map((d, i) => (
        <span key={`${d.namespace}/${d.name}`}>
          {i > 0 && ", "}
          {d.asset ? <Link to={assetHref(workspace, d.asset)}>{d.external ? `${d.namespace}/${d.name}` : d.asset}</Link> : d.name}
          {d.external && <span className="chip small">external</span>}
        </span>
      ))}
    </div>
  );
}

export function CatalogOpenLineage() {
  const { id = "" } = useParams();
  const q = useQuery({
    queryKey: ["catalog-openlineage", id],
    queryFn: () => api<OlRuns>(`/workspaces/${id}/catalog/openlineage`),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="OpenLineage runs"
        sub="Run events other tools posted: what each job read and wrote, matched to catalog assets. Only names and counts are kept."
      />
      <p>
        <Link to={`/w/${id}/catalog`}>← catalog</Link>
      </p>
      {q.isPending && <Skeleton rows={4} label="loading runs" />}
      {q.isError && <ErrorNote error={q.error} what="OpenLineage runs" />}
      {q.data && (
        <>
          <p className="muted">
            {q.data.imported_edges.tables} imported table edge(s), {q.data.imported_edges.columns} column edge(s),{" "}
            {q.data.external_assets} external asset(s). {q.data.note}.
          </p>
          {q.data.runs.length === 0 ? (
            <Empty title="No run posted yet" icon="search">
              A tool posts OpenLineage run events to <code>/api/openlineage/&lt;tenant&gt;/&lt;project&gt;</code> with an
              API token that may operate here, or a person runs <code>ekos import openlineage &lt;file&gt;</code>.
            </Empty>
          ) : (
            <ul className="sem-items">
              {q.data.runs.map((r) => (
                <li key={`${r.job}:${r.run_id}`} className="sem-item">
                  <strong>{r.job}</strong> <span className="chip small">{r.state.toLowerCase()}</span>{" "}
                  <span className="muted">
                    run {r.run_id} · {eventLine(r)}
                  </span>
                  <Datasets workspace={id} side="read" list={r.inputs} />
                  <Datasets workspace={id} side="wrote" list={r.outputs} />
                  {r.dropped.length > 0 && (
                    <div className="muted">Dropped on the way in (values never stored): {r.dropped.length} facet(s)</div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
