// RFC 0315–0318 (console P6.11) — the governance catalog's types and pure helpers, kept apart so they are tested
// without a DOM. The shapes are `ekos govern home|search|asset --json`'s.

export type Band = "good" | "warning" | "failing";

export interface Score {
  rules: number;
  passed: number;
  failed: number;
  not_run: number;
  score: number | null;
  /** `scored`, `unverified` (a reconciliation failed or its planted control did not fire), `no_rules`. */
  state: string;
  band?: Band | null;
  worst: Worst[];
}

export interface RuleResult {
  rule: string;
  outcome: "pass" | "fail" | "not_run";
  failing?: number;
  run_id?: string;
  at?: string;
  basis: string;
  unverifies?: boolean;
}

export interface Worst {
  asset: string;
  check: string;
  severity: string;
  result: RuleResult;
}

export interface Rule {
  id: string;
  asset: string;
  check: string;
  dimension: string;
  severity: string;
  source: string;
}

export interface QualityFacet {
  score: Score;
  thresholds: { good: number; warning: number };
  rules: { rule: Rule; result: RuleResult }[];
  trend?: { at: string; run_id: string; passed: number; tests: number }[];
}

export interface Placed {
  node: string;
  label: string;
  level: string;
  state: "applied" | "confirmed" | "downgraded";
  origin: "own" | "propagated";
  basis: string;
  path: string[];
}

export interface Neighbour {
  name: string;
  asset?: string;
  kind: string;
  via: string;
}

export interface ReviewItem {
  subject: string;
  item: string;
  proposed?: unknown;
  decision?: unknown;
  facts: Record<string, unknown>;
}

export interface AssetPage {
  asset: {
    id: string;
    type: string;
    qualified_name: string;
    name: string;
    system: string;
    layer: string;
    object: string;
    kind: string;
    also?: string[];
  };
  description: { text: string; source: string }[];
  about: Record<string, unknown>;
  columns?: { name: string; data_type?: string; description?: string; review?: ReviewItem[] }[];
  lineage: {
    upstream: Neighbour[];
    upstream_total: number;
    downstream: Neighbour[];
    downstream_total: number;
    references: Neighbour[];
    references_total: number;
  };
  domain: {
    name: string;
    state: string;
    owners: string[];
    stewards: string[];
    rule: string;
    also_matched?: string[];
  } | null;
  terms: { term: string; status: string; definition: string; how: string }[];
  labels: Placed[];
  quality: QualityFacet | null;
  elsewhere?: Neighbour[];
  review: ReviewItem[];
  approvals: {
    subject: string;
    state: string;
    signed_by?: string;
    signed_at?: string;
    decided: number;
    items: number;
  }[];
  evidence: string[];
  not_yet: string[];
}

export interface SearchItem {
  type: string;
  /** An asset's. */
  qualified_name?: string;
  /** A term's `<domain>/<name>`, a product's name. */
  key?: string;
  name: string;
  layer?: string;
  system?: string;
  domain?: string | null;
  state?: string | null;
  labels?: string[];
  quality?: string;
  score?: number;
}

export interface SearchResult {
  total: number;
  items: SearchItem[];
  current_compile: boolean;
}

export interface Home {
  current_compile: boolean;
  assets: { total: number; by_type: Record<string, number>; by_layer: Record<string, number> };
  domains: {
    domains: { name: string; state: string; owners: string[]; assets: number; description?: string }[];
    unassigned: number;
  };
  quality: {
    rules: number;
    tables_without_rules: number;
    domains: { domain: string; rules: number; passed: number; failed: number; not_run: number; score: number | null; state: string; band?: Band | null }[];
    worst?: { asset: string; layer: string; score: Score }[];
  };
  products: { name: string; status: string; owner?: string | null; purpose: string; quality: { score: number | null; state: string; band?: Band | null }; missing_for_publication: string[] }[];
  terms: { total: number; by_status: Record<string, number> };
  labels: { review_state: boolean; per_label: { label: string; own: number; propagated: number }[]; exceptions: number };
}

export const TYPES = ["table", "view", "column", "routine", "mart", "code", "dashboard", "chart", "system", "term", "product"] as const;
export const LAYERS = ["source", "script", "bronze", "silver", "gold", "application", "bi", "platform"] as const;
export const QUALITY = ["good", "warning", "failing", "unverified"] as const;

/** A share as a percentage, or a dash when there is none (no rules is not 0 %). */
export function pct(x: number | null | undefined): string {
  return x === null || x === undefined ? "—" : `${(x * 100).toFixed(1)}%`;
}

/** The chip class for a quality band or state: unverified is never shown as a grade. */
export function qualityChip(bandOrState: string | null | undefined): string {
  switch (bandOrState) {
    case "good":
      return "chip ok";
    case "warning":
      return "chip warn";
    case "failing":
    case "unverified":
      return "chip bad";
    default:
      return "chip";
  }
}

/** What a score says in words: the band, `unverified`, or `no rules`. */
export function scoreWords(s: { state: string; band?: Band | null; score: number | null }): string {
  if (s.state === "unverified") return "unverified";
  if (s.state === "no_rules" || s.score === null) return "no rules";
  return `${pct(s.score)} ${s.band ?? ""}`.trim();
}

/** The link to an asset's page (a qualified name carries `/`, so it travels as a query parameter). */
export function assetHref(workspace: string, nameOrId: string): string {
  return `/w/${workspace}/catalog/asset?name=${encodeURIComponent(nameOrId)}`;
}

/** Where a search result goes: an asset's, a term's or a product's page. */
export function resultHref(workspace: string, item: SearchItem): string | null {
  if (item.qualified_name) return assetHref(workspace, item.qualified_name);
  if (item.type === "term" && item.key) return `/w/${workspace}/catalog/term?key=${encodeURIComponent(item.key)}`;
  if (item.type === "product") return `/w/${workspace}/catalog/product?${new URLSearchParams({ name: item.key ?? item.name })}`;
  return null;
}

/** A table's labels by column (the part of the node after the table's qualified name). */
export function labelsByColumn(table: string, labels: Placed[]): Map<string, Placed[]> {
  const out = new Map<string, Placed[]>();
  const prefix = `${table}.`;
  for (const p of labels) {
    const col = p.node.startsWith(prefix) ? p.node.slice(prefix.length) : p.node;
    out.set(col, [...(out.get(col) ?? []), p]);
  }
  return out;
}

/** The query string for a search, empty values left out. */
export function searchQuery(f: Record<string, string>): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(f)) if (v.trim() !== "") p.set(k, v.trim());
  return p.toString();
}

/** The last runs as bars, oldest first: each run's share of tests passed (0–1); empty runs are skipped. */
export function trendShares(trend: { passed: number; tests: number }[] | undefined): number[] {
  return (trend ?? []).filter((t) => t.tests > 0).map((t) => t.passed / t.tests);
}
