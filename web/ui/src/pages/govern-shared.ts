// RFC 0318 (console P6.14) — quality, data products and estate health: types and pure helpers, tested without a
// DOM. The shapes are `ekos govern quality|health|product … --json`'s.

import { type Band, type Score, assetHref } from "./catalog-shared";
import { termHref } from "./glossary-shared";

export interface QualityRow {
  asset: string;
  layer: string;
  domain: string | null;
  score: Score;
}

export interface QualityDomain {
  domain: string;
  rules: number;
  passed: number;
  failed: number;
  not_run: number;
  score: number | null;
  state: string;
  band?: Band | null;
}

export interface QualityList {
  rules: number;
  thresholds: { good: number; warning: number };
  tables_without_rules: number;
  domains: QualityDomain[];
  total: number;
  assets: QualityRow[];
}

export type ListName =
  | "unowned"
  | "undescribed"
  | "no_rules"
  | "failing"
  | "unverified"
  | "draft_terms"
  | "unconfirmed_labels";

export interface HealthAction {
  kind: "assign_domain" | "assign_owner" | "open_asset" | "open_term" | "confirm_label";
  words: string;
  domain?: string;
}

export interface HealthItem {
  list: ListName;
  domain: string;
  subject: string;
  kind: string;
  asset?: string;
  detail: string;
  action: HealthAction;
}

export interface DomainHealth {
  domain: string;
  owners: string[];
  assets: number;
  owned: number;
  columns: number;
  described: number;
  terms: number;
  approved_terms: number;
  labels_own: number;
  labels_confirmed: number;
  counts: Record<ListName, number>;
}

export interface HealthPage {
  current_compile: boolean;
  review_state: boolean;
  lists: ListName[];
  domains: DomainHealth[];
  estate: {
    open_conflicts: number | null;
    stale_signoffs: { subject: string; signed_by: string | null; signed_at: string | null }[];
  };
  not_yet: string[];
  list?: { name: ListName; domain: string | null; total: number; items: HealthItem[] };
}

export interface ProductRow {
  name: string;
  status: string;
  owner?: string | null;
  domain?: string | null;
  purpose: string;
  tables: string[];
  quality: { score: number | null; state: string; band?: Band | null };
  missing_for_publication: string[];
}

export interface Product {
  name: string;
  purpose: string;
  owner?: string;
  domain?: string;
  tables: string[];
  contents: { asset: string; role: string }[];
  reads: string[];
  terms: string[];
  access: string;
  spec?: {
    mart: string;
    path: string;
    digest: string;
    approved_by: string;
    approved_at: string;
    merged_by?: string;
    merged_at?: string;
    model_matches_spec: boolean;
  };
  publication?: { by: string; at: string; digest: string };
  changed_by: string;
}

export interface ProductPage {
  product: Product;
  status: string;
  terms: { term: string; definition: string | null; status: string | null }[];
  quality: Score;
  service_levels: {
    freshness_observed: { table: string; last_run: string | null; status: string | null; run_id: string | null }[];
    freshness_stated: string | null;
    note: string;
  };
  missing_for_publication: string[];
  history: { at: string; by: string; status: string; published_by: string | null }[];
  /** RFC 0320 §4.2 (P7.16): the BI dashboards that read the product's tables. */
  dashboards?: { qualified_name: string; name: string; bi_id?: number | null; charts: string[] }[];
}

/** What each list is called on the page, in a reader's words. */
export const LIST_WORDS: Record<ListName, string> = {
  unowned: "assets without an owner",
  undescribed: "columns without a description",
  no_rules: "tables without a rule",
  failing: "failing tables",
  unverified: "unverified tables",
  draft_terms: "terms in draft",
  unconfirmed_labels: "labels to confirm",
};

export const LIST_ORDER: ListName[] = [
  "unowned",
  "undescribed",
  "no_rules",
  "failing",
  "unverified",
  "draft_terms",
  "unconfirmed_labels",
];

/** `done of total`, with the share when there is a total. */
export function coverage(done: number, total: number): string {
  if (total === 0) return "none to cover";
  return `${done.toLocaleString()} of ${total.toLocaleString()} (${Math.round((done / total) * 100)} %)`;
}

/** The health page, or one of its lists. The domain `(unassigned)` is asked for as `unassigned`. */
export function healthHref(workspace: string, list?: ListName, domain?: string): string {
  const p = new URLSearchParams();
  if (list) p.set("list", list);
  if (domain) p.set("domain", domain === "(unassigned)" ? "unassigned" : domain);
  const qs = p.toString();
  return `/w/${workspace}/catalog/health${qs ? `?${qs}` : ""}`;
}

export function productHref(workspace: string, name: string): string {
  return `/w/${workspace}/catalog/product?${new URLSearchParams({ name })}`;
}

export function qualityHref(workspace: string, f: Record<string, string> = {}): string {
  const p = new URLSearchParams(Object.entries(f).filter(([, v]) => v !== ""));
  const qs = p.toString();
  return `/w/${workspace}/catalog/quality${qs ? `?${qs}` : ""}`;
}

/** Where an item's action is done when it is done on another page; `null` when it is done on this one. */
export function actionHref(workspace: string, item: HealthItem): string | null {
  switch (item.action.kind) {
    case "open_term":
      return termHref(workspace, item.subject);
    case "open_asset":
      return assetHref(workspace, item.asset ?? item.subject);
    default:
      return null;
  }
}

/** A membership rule that takes exactly this asset into a domain. */
export function ruleFor(qualifiedName: string): string {
  return `qualified:${qualifiedName}`;
}

/** The band to colour a score by: unverified wins over the number. */
export function bandOf(s: { state: string; band?: Band | null }): string | null {
  return s.state === "unverified" ? "unverified" : (s.band ?? null);
}
