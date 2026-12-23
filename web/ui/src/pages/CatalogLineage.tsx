// RFC 0317 §2 (console P6.13) — an asset's lineage for a reader: steps left to right, upstream on the left and what
// uses it on the right, at table or column level, each box with its layer, sensitivity labels and quality band.
// Read from `ekos govern lineage --json`; nothing is decided here. What the graph cannot show yet is named, and an
// edge matched by name only says so.

import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { assetHref } from "./catalog-shared";
import {
  BOX,
  type LineageGraph,
  edgePath,
  layout,
  lineageHref,
  nodeAsset,
  qualityClass,
  shortName,
  viaWords, edgeClass, originWords } from "./lineage-shared";

export function CatalogLineage() {
  const { id = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const name = params.get("name") ?? "";
  const direction = params.get("direction") ?? "both";
  const depth = Number(params.get("depth") ?? "3");
  const level = params.get("level") ?? "table";
  const qs = new URLSearchParams({ name, direction, depth: String(depth), level }).toString();
  const graph = useQuery({
    queryKey: ["catalog-lineage", id, qs],
    queryFn: () => api<LineageGraph>(`/workspaces/${id}/catalog/lineage?${qs}`),
    enabled: id !== "" && name !== "",
  });
  const set = (k: string, v: string) => {
    const p = new URLSearchParams(params);
    p.set(k, v);
    setParams(p);
  };

  if (name === "") {
    return (
      <Empty title="No asset named" icon="search">
        Open lineage from an asset's page in the <Link to={`/w/${id}/catalog`}>catalog</Link>.
      </Empty>
    );
  }
  return (
    <div className="sem-page cat-page">
      <PageHead
        title="Lineage"
        sub="Where this asset's data comes from (left) and what uses it (right). Each box shows its layer, its sensitivity labels and its quality; each line says how it is known."
      />
      <p className="muted">
        <Link to={assetHref(id, name)}>← {name}</Link>
      </p>
      <div className="sem-views x-filters" role="group" aria-label="lineage view">
        <select aria-label="direction" value={direction} onChange={(e) => set("direction", e.target.value)}>
          <option value="both">both ways</option>
          <option value="up">upstream</option>
          <option value="down">downstream</option>
        </select>
        <select aria-label="depth" value={String(depth)} onChange={(e) => set("depth", e.target.value)}>
          {[1, 2, 3, 4, 5, 6, 7, 8].map((d) => (
            <option key={d} value={d}>
              {d} step{d > 1 ? "s" : ""}
            </option>
          ))}
        </select>
        <select aria-label="level" value={level} onChange={(e) => set("level", e.target.value)}>
          <option value="table">tables</option>
          <option value="column">columns</option>
        </select>
      </div>
      {graph.isPending && <Skeleton rows={6} label="tracing lineage" />}
      {graph.isError && <ErrorNote error={graph.error} what="lineage" />}
      {graph.data && <Drawing workspace={id} g={graph.data} />}
    </div>
  );
}

function Drawing({ workspace, g }: { workspace: string; g: LineageGraph }) {
  const navigate = useNavigate();
  if (g.nodes.length <= 1 && g.edges.length === 0) {
    return (
      <>
        <Empty title="No lineage recorded" icon="catalog">
          Nothing compiled connects this asset {g.level === "column" ? "column by column" : "to another"} within{" "}
          {g.depth} step(s).
          {g.level === "table" ? " Columns come from bronze copies and dbt's column lineage only." : ""}
        </Empty>
        <NotYet g={g} />
      </>
    );
  }
  const l = layout(g);
  const open = (n: string, type: string) => navigate(lineageHref(workspace, nodeAsset({ name: n, type }), { level: g.level }));
  return (
    <>
      <p className="muted">
        {g.nodes.length} node(s), {g.edges.length} edge(s)
        {g.truncated && " — cut at the node limit; narrow the direction or the steps"}
        {g.outside > 0 && ` · ${g.outside} step(s) reach objects outside the catalog (files, build outputs), not drawn`}
        {g.current_compile === false && " · no compiled model found: objects from earlier compiles may appear"}
      </p>
      <div className="ln-scroll" role="figure" aria-label={`lineage of ${g.root}`}>
        <svg width={l.width} height={l.height} className="ln-svg" aria-label={`lineage graph of ${g.root}: ${g.nodes.length} nodes`}>
          <defs>
            <marker id="ln-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">
              <path d="M 0 0 L 10 5 L 0 10 z" className="ln-arrowhead" />
            </marker>
          </defs>
          {g.edges.map((e) => {
            const a = l.placed.get(e.from);
            const b = l.placed.get(e.to);
            if (!a || !b) return null;
            return (
              <path
                key={`${e.from}>${e.to}:${e.via}`}
                d={edgePath(a, b)}
                className={edgeClass(e)}
                markerEnd="url(#ln-arrow)"
              >
                <title>{`${e.from} ${viaWords(e.via)} ${e.to}${originWords(e) ? ` (${originWords(e)})` : ""}`}</title>
              </path>
            );
          })}
          {[...l.placed.values()].map(({ node: n, x, y }) => (
            <g
              key={n.name}
              transform={`translate(${x},${y})`}
              className={`ln-node ${qualityClass(n.quality)}${n.step === 0 ? " ln-root" : ""}`}
              role="link"
              tabIndex={0}
              aria-label={n.name}
              onClick={() => open(n.name, n.type)}
              onKeyDown={(e) => {
                if (e.key === "Enter") open(n.name, n.type);
              }}
            >
              <title>{`${n.name}\n${n.type} · ${n.layer}${n.quality ? ` · quality ${n.quality}` : ""}${n.labels.length ? `\nlabels: ${n.labels.join(", ")}` : ""}`}</title>
              <rect width={BOX.w} height={BOX.h} rx={6} />
              <text x={10} y={20} className="ln-name">
                {shortName(n.name)}
              </text>
              <text x={10} y={40} className="ln-meta">
                {n.layer}
                {n.quality ? ` · ${n.quality}` : ""}
                {n.labels.length > 0 ? ` · ${n.labels.slice(0, 2).join(", ").replaceAll("_", " ")}${n.labels.length > 2 ? "…" : ""}` : ""}
              </text>
            </g>
          ))}
        </svg>
      </div>
      <details className="card">
        <summary>Every edge as a list ({g.edges.length})</summary>
        <ul className="sem-items">
          {g.edges.map((e) => (
            <li key={`${e.from}>${e.to}:${e.via}`} className="sem-item">
              <Link to={assetHref(workspace, nodeAsset({ name: e.from, type: g.level === "column" ? "column" : "table" }))}>
                {e.from}
              </Link>{" "}
              <span className="muted">{viaWords(e.via)}</span>{" "}
              <Link to={assetHref(workspace, nodeAsset({ name: e.to, type: g.level === "column" ? "column" : "table" }))}>
                {e.to}
              </Link>
              {e.origin === "name" && <span className="chip small warn">by name, unconfirmed</span>}
              {e.origin === "imported" && <span className="chip small warn">{originWords(e)}</span>}
            </li>
          ))}
        </ul>
      </details>
      {(g.contradictions ?? []).length > 0 && (
        <section className="card" aria-label="contradictions">
          <h2 className="card-label">Imported edges against compiled ones ({(g.contradictions ?? []).length})</h2>
          <p className="muted">
            Another tool reported these the other way round from what EKOS compiled. The compiled edge stays; look at
            both before trusting either.
          </p>
          <ul className="sem-items">
            {(g.contradictions ?? []).map((e) => (
              <li key={`${e.from}>${e.to}`} className="sem-item">
                {e.from} → {e.to} <span className="muted">({originWords(e)})</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      <NotYet g={g} />
    </>
  );
}

function NotYet({ g }: { g: LineageGraph }) {
  return (
    <p className="muted">
      Not shown yet: {g.not_yet.join("; ")}.
    </p>
  );
}
