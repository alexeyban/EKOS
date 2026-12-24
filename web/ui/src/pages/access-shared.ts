// RFC 0318 §5–6 (console P6.15) — access policies, requests and the audit trail: types and pure helpers, tested
// without a DOM. The shapes are `ekos govern policy|request … --json` and `ekos govern audit --json`'s.

export type PolicyStatus = "draft" | "approved" | "changed" | "expired" | "withdrawn";
export type RequestState = "requested" | "approved" | "refused" | "expired";

export interface Act {
  by: string;
  at: string;
  digest?: string;
  reason?: string;
}

export interface Grantee {
  kind: "group" | "role" | "person";
  name: string;
}

export interface PolicyRow {
  name: string;
  on: string;
  to: Grantee;
  status: PolicyStatus;
  author: string;
  approved_by: string | null;
  expires: string | null;
  from_request: string | null;
  owners: string[];
}

export interface Policy {
  name: string;
  on: { kind: string; name: string };
  grant: string[];
  to: Grantee;
  row_filter?: string;
  mask?: Record<string, string>;
  min_group_size?: number;
  expires?: string;
  author: string;
  approval?: Act;
  withdrawn?: Act;
  from_request?: string;
}

export interface AuditEvent {
  at: string;
  by: string;
  subject: string;
  what: string;
  detail?: string;
}

export interface PolicyPage {
  policy: Policy;
  status: PolicyStatus;
  owners: string[];
  not_approver: string[];
  problems: string[];
  digest: string;
  history: { at: string; author: string; status: PolicyStatus }[];
  events: AuditEvent[];
  /** RFC 0318 §5.1: where approved policies are applied (the SQL endpoint, Superset). */
  enforced_by: string[];
  note: string;
}

export interface RequestRow {
  id: string;
  requester: string;
  on: string;
  purpose: string;
  days: number;
  raised_at: string;
  state: RequestState;
  policy: string | null;
  expires: string | null;
  decided_by: string | null;
  reason: string | null;
  deciders: string[];
}

export const POLICY_STATUSES: PolicyStatus[] = ["draft", "approved", "changed", "expired", "withdrawn"];
export const REQUEST_STATES: RequestState[] = ["requested", "approved", "refused", "expired"];
export const MASKS = ["null", "hash", "partial", "none"] as const;

export function policyHref(workspace: string, name: string): string {
  return `/w/${workspace}/catalog/policy?${new URLSearchParams({ name })}`;
}

/** The audit view, for one subject (`policy <name>` / `request <id>`) or all. */
export function auditHref(workspace: string, subject?: string): string {
  return `/w/${workspace}/catalog/audit${subject ? `?${new URLSearchParams({ subject })}` : ""}`;
}

export function statusChip(s: string): string {
  switch (s) {
    case "approved":
      return "chip ok";
    case "changed":
    case "requested":
      return "chip warn";
    case "expired":
    case "withdrawn":
    case "refused":
      return "chip bad";
    default:
      return "chip";
  }
}

/** `group analysts`, `role viewer`, `person ann`. */
export function granteeWords(g: Grantee): string {
  return `${g.kind} ${g.name}`;
}

/** Mask lines `email=hash` from a text area, one per line or comma-separated; blanks dropped. */
export function maskLines(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter((s) => s !== "");
}
