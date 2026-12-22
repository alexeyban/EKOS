// RFC 0316 §2 (console P6.12) — the glossary's types and pure helpers, kept apart so they are tested without a
// DOM. The shapes are `ekos govern term list|show|propose --json`'s and `ekos govern domain list --json`'s.

export type TermStatus = "draft" | "approved" | "changed" | "deprecated";

export interface TermLink {
  asset: string;
  /** `concept` (a business meaning carried by the column), `person` (someone linked it). */
  how: string;
}

export interface Decided {
  by: string;
  at: string;
  digest: string;
}

export interface TermSummary {
  term: string;
  domain: string;
  name: string;
  status: TermStatus;
  definition: string;
  synonyms: string[];
  parent?: string | null;
  owner?: string | null;
  links: TermLink[];
  source: string;
  approval?: Decided | null;
  deprecated?: Decided | null;
  changed_by: string;
}

export interface FieldChange {
  field: "definition" | "synonyms" | "parent" | "links";
  approved: unknown;
  now: unknown;
}

export interface TermPage extends TermSummary {
  history: { at: string; status: TermStatus; definition: string; changed_by: string }[];
  /** Asset type → qualified names a change reaches through lineage. */
  impact: Record<string, string[]>;
  /** What changed since the approval; null when not approved, still as approved, or not comparable. */
  since_approval: FieldChange[] | null;
  /** Who may approve or deprecate: the term's owner and its domain's owners. */
  deciders: string[];
  domain_known: boolean;
}

export interface Proposal {
  name: string;
  definition: string;
  links: TermLink[];
  /** `concept:<id>` */
  source: string;
  status: string;
  existing?: string;
}

export interface Domain {
  name: string;
  state: string;
  owners: string[];
  assets: number;
  description?: string;
}

export const STATUSES: TermStatus[] = ["draft", "approved", "changed", "deprecated"];

/** The link to a term's page (`<domain>/<name>` carries `/`, so it travels as a query parameter). */
export function termHref(workspace: string, key: string): string {
  return `/w/${workspace}/catalog/term?key=${encodeURIComponent(key)}`;
}

export function glossaryHref(workspace: string, f: { domain?: string; status?: string } = {}): string {
  const p = new URLSearchParams();
  if (f.domain) p.set("domain", f.domain);
  if (f.status) p.set("status", f.status);
  const qs = p.toString();
  return `/w/${workspace}/catalog/glossary${qs ? `?${qs}` : ""}`;
}

/** Only `approved` reads as settled; `changed` means an approval no longer holds. */
export function statusChip(s: string): string {
  switch (s) {
    case "approved":
      return "chip ok";
    case "changed":
      return "chip warn";
    case "deprecated":
      return "chip bad";
    default:
      return "chip";
  }
}

/** What a status means for a reader, in words. */
export function statusWords(t: Pick<TermSummary, "status" | "approval" | "deprecated">): string {
  switch (t.status) {
    case "approved":
      return `approved by ${t.approval?.by ?? "?"}`;
    case "changed":
      return `edited since ${t.approval?.by ?? "?"} approved it; the approval no longer holds`;
    case "deprecated":
      return `deprecated by ${t.deprecated?.by ?? "?"}`;
    default:
      return "a draft: nobody has approved it";
  }
}

/** Terms whose name, synonyms or definition contain `q`, case ignored (the list is filtered on the page). */
export function filterTerms<T extends Pick<TermSummary, "name" | "synonyms" | "definition">>(terms: T[], q: string): T[] {
  const n = q.trim().toLowerCase();
  if (n === "") return terms;
  return terms.filter(
    (t) =>
      t.name.toLowerCase().includes(n) ||
      t.synonyms.some((s) => s.toLowerCase().includes(n)) ||
      t.definition.toLowerCase().includes(n),
  );
}

/** A changed field's value as text: lists joined, nothing as a dash. */
export function changeText(v: unknown): string {
  if (v === null || v === undefined || v === "") return "—";
  if (Array.isArray(v)) return v.length === 0 ? "—" : v.map(String).join(", ");
  return String(v);
}

/** The business meaning's id a proposal came from (`concept:<id>`), for `--from-concept`. */
export function conceptId(source: string): string | null {
  const m = /^concept:([0-9a-f-]{36})$/.exec(source);
  return m ? m[1] : null;
}

/** How many assets a change reaches, over every type. */
export function impactCount(impact: Record<string, string[]>): number {
  return Object.values(impact).reduce((n, v) => n + v.length, 0);
}

/** A list typed as text, one item per line or comma; blanks dropped. */
export function splitList(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter((s) => s !== "");
}
