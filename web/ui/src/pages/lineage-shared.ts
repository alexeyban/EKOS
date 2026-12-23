// RFC 0317 §2 (console P6.13) — the reader's lineage graph: types (`ekos govern lineage --json`) and the pure
// layout, kept apart so it is tested without a DOM. Steps run left to right — upstream on the left, the asset in
// the middle, what uses it on the right — so every edge points the way data moves.

export interface LineageNode {
  name: string;
  type: string;
  layer: string;
  system: string;
  /** Negative upstream, positive downstream, 0 for the asset asked for. */
  step: number;
  labels: string[];
  quality?: string;
}

export interface LineageEdge {
  from: string;
  to: string;
  via: string;
  origin: string;
  evidence?: string[];
}

export interface LineageGraph {
  root: string;
  level: "table" | "column";
  direction: "up" | "down" | "both";
  depth: number;
  nodes: LineageNode[];
  edges: LineageEdge[];
  truncated: boolean;
  outside: number;
  /** Imported edges running against a compiled one: shown, never applied. */
  contradictions?: LineageEdge[];
  not_yet: string[];
  current_compile?: boolean;
}

export const BOX = { w: 260, h: 54, gapX: 90, gapY: 14, pad: 16 } as const;

export interface Placed {
  node: LineageNode;
  x: number;
  y: number;
}

export interface Layout {
  width: number;
  height: number;
  placed: Map<string, Placed>;
  /** The steps shown, left to right. */
  steps: number[];
}

/** One column per step, nodes in their given order (layer, then name) inside it. */
export function layout(g: Pick<LineageGraph, "nodes">): Layout {
  const steps = [...new Set(g.nodes.map((n) => n.step))].sort((a, b) => a - b);
  const byStep = new Map<number, LineageNode[]>();
  for (const n of g.nodes) byStep.set(n.step, [...(byStep.get(n.step) ?? []), n]);
  const placed = new Map<string, Placed>();
  let rows = 0;
  steps.forEach((s, col) => {
    const list = [...(byStep.get(s) ?? [])].sort((a, b) => a.layer.localeCompare(b.layer) || a.name.localeCompare(b.name));
    rows = Math.max(rows, list.length);
    list.forEach((node, row) => {
      placed.set(node.name, {
        node,
        x: BOX.pad + col * (BOX.w + BOX.gapX),
        y: BOX.pad + row * (BOX.h + BOX.gapY),
      });
    });
  });
  return {
    width: BOX.pad * 2 + Math.max(steps.length, 1) * BOX.w + Math.max(steps.length - 1, 0) * BOX.gapX,
    height: BOX.pad * 2 + Math.max(rows, 1) * BOX.h + Math.max(rows - 1, 0) * BOX.gapY,
    placed,
    steps,
  };
}

/** A curve from the right side of `a` to the left side of `b`; a backward or same-column edge bends around. */
export function edgePath(a: Placed, b: Placed): string {
  const x1 = a.x + BOX.w;
  const y1 = a.y + BOX.h / 2;
  const x2 = b.x;
  const y2 = b.y + BOX.h / 2;
  const bend = Math.max(40, Math.abs(x2 - x1) / 2);
  return `M ${x1} ${y1} C ${x1 + bend} ${y1}, ${x2 - bend} ${y2}, ${x2} ${y2}`;
}

/** A qualified name that fits a box: the end of it, which tells tables apart. */
export function shortName(name: string, max = 36): string {
  return name.length <= max ? name : `…${name.slice(name.length - (max - 1))}`;
}

/** The box's outline: the quality band's colour; no rules, no colour. */
export function qualityClass(q: string | undefined): string {
  switch (q) {
    case "good":
      return "ln-good";
    case "warning":
      return "ln-warn";
    case "failing":
    case "unverified":
      return "ln-bad";
    default:
      return "ln-none";
  }
}

/** How an edge is known, in words. */
export function viaWords(via: string): string {
  switch (via) {
    case "depends_on":
      return "built from";
    case "feeds_into":
      return "feeds";
    case "reads":
      return "read by";
    case "writes":
      return "writes";
    case "same_table":
      return "loaded as";
    case "copied":
      return "copied to";
    case "column_lineage":
      return "column lineage";
    case "openlineage":
      return "reported (OpenLineage) to feed";
    default:
      return via.replaceAll("_", " ");
  }
}

/** The page's address for a lineage view. */
export function lineageHref(
  workspace: string,
  name: string,
  f: { direction?: string; depth?: number; level?: string } = {},
): string {
  const p = new URLSearchParams({ name });
  if (f.direction) p.set("direction", f.direction);
  if (f.depth) p.set("depth", String(f.depth));
  if (f.level) p.set("level", f.level);
  return `/w/${workspace}/catalog/lineage?${p.toString()}`;
}

/** The asset page a node opens: a column opens its table's page (a column known only from dbt's column lineage
 * has no page of its own; every node's table does). */
export function nodeAsset(n: Pick<LineageNode, "name" | "type">): string {
  if (n.type !== "column") return n.name;
  const cut = n.name.lastIndexOf(".");
  return cut > 0 ? n.name.slice(0, cut) : n.name;
}

/** How an edge is drawn: by-name and imported edges are proposals, each with its own dash. */
export function edgeClass(e: Pick<LineageEdge, "origin">): string {
  if (e.origin === "name") return "ln-edge ln-edge-name";
  if (e.origin === "imported") return "ln-edge ln-edge-imported";
  return "ln-edge";
}

/** What an edge's origin means to a reader; empty for a compiled edge. */
export function originWords(e: Pick<LineageEdge, "origin" | "evidence">): string {
  if (e.origin === "name") return "matched by name, unconfirmed";
  if (e.origin === "imported") {
    const runs = e.evidence ?? [];
    return `imported from another tool's run${runs.length ? ` (${runs.join("; ")})` : ""}, a proposal`;
  }
  return "";
}
