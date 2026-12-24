// RFC 0318 §5–6 (console P6.15) — access: policies (written by an owner of their target, approved by a second
// person, withdrawn by an owner with the reason), requests (raised with a purpose and a duration, decided by the
// target's owner, never by who raised them; an approval writes a time-bound grant) and the audit trail of both.
// Approved policies are enforced where compiled (RFC 0318 §5.1): the SQL endpoint, and Superset through it.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { Link, useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { api, apiPost } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { type Me, mayOperate, mayReview } from "../WorkspaceShell";
import {
  type AuditEvent,
  MASKS,
  type PolicyPage,
  type PolicyRow,
  REQUEST_STATES,
  type RequestRow,
  auditHref,
  granteeWords,
  maskLines,
  policyHref,
  statusChip,
} from "./access-shared";
import { ReviewerField } from "./decide-kit";
import { loadReviewer, saveReviewer } from "./semantics-shared";

const NOT_ENFORCED =
  "Enforced where compiled: the SQL endpoint applies approved policies (row filters, masks; labelled columns masked unless granted) once `lakehouse policies compile` has written its file, and Superset reads it as each person's role. Not enforced yet: the minimum group size and an audit fact per access decision.";

function NotEnforced() {
  return (
    <p className="banner" role="note">
      {NOT_ENFORCED}
    </p>
  );
}

function Nav({ workspace }: { workspace: string }) {
  return (
    <p>
      <Link to={`/w/${workspace}/catalog`}>← catalog</Link> · <Link to={`/w/${workspace}/catalog/policies`}>policies</Link>{" "}
      · <Link to={`/w/${workspace}/catalog/requests`}>requests</Link> · <Link to={auditHref(workspace)}>audit</Link>
    </p>
  );
}

/** Who acts, in token or local mode; nothing in OIDC mode, where the signed-in person acts. */
function useActor(me: Me) {
  const [reviewer, setReviewer] = useState(loadReviewer());
  const field =
    me.mode !== "oidc" ? (
      <>
        <p className="muted">
          Nobody is signed in here, so this is recorded as {me.mode}:&lt;name&gt;; the rules (owner, second person)
          apply to that name.
        </p>
        <ReviewerField ariaLabel="who acts" value={reviewer} onChange={setReviewer} />
      </>
    ) : null;
  return {
    field,
    reviewer: me.mode !== "oidc" ? reviewer : null,
    missing: me.mode !== "oidc" && !reviewer.trim(),
    remember: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
    },
  };
}

// ── Policies ──

export function CatalogPolicies() {
  const { id = "" } = useParams();
  const me = useOutletContext<Me>();
  const q = useQuery({
    queryKey: ["catalog-policies", id],
    queryFn: () => api<{ total: number; policies: PolicyRow[] }>(`/workspaces/${id}/catalog/policies`),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="Access policies"
        sub="Who may read a product, an asset, a label or a domain, with row filters, masks and an expiry. Written by an owner of the target, approved by a second person."
      />
      <Nav workspace={id} />
      <NotEnforced />
      {q.isPending && <Skeleton rows={4} label="loading policies" />}
      {q.isError && <ErrorNote error={q.error} what="policies" />}
      {q.data && q.data.policies.length === 0 && (
        <Empty title="No policy yet" icon="search">
          Without a policy that grants, a label's columns are to be masked and a product's tables not visible (deny
          by default).
        </Empty>
      )}
      {q.data && q.data.policies.length > 0 && (
        <ul className="sem-items">
          {q.data.policies.map((p) => (
            <li key={p.name} className="sem-item">
              <Link to={policyHref(id, p.name)}>{p.name}</Link> <span className={statusChip(p.status)}>{p.status}</span>
              <div className="muted">
                read on {p.on} for {granteeWords(p.to)} · written by {p.author}
                {p.approved_by && ` · approved by ${p.approved_by}`}
                {p.expires && ` · until ${p.expires}`}
                {p.from_request && " · from a request"}
              </div>
            </li>
          ))}
        </ul>
      )}
      {mayOperate(me) && !me.read_only && <PolicyForm workspace={id} me={me} />}
    </div>
  );
}

interface PolicyFields {
  name: string;
  on: string;
  to: string;
  row_filter: string;
  masks: string;
  min_group_size: string;
  expires: string;
}

function PolicyForm({ workspace, me, initial }: { workspace: string; me: Me; initial?: PolicyFields }) {
  const qc = useQueryClient();
  const actor = useActor(me);
  const blank: PolicyFields = { name: "", on: "", to: "", row_filter: "", masks: "", min_group_size: "", expires: "" };
  const start = initial ?? blank;
  const [f, setF] = useState<PolicyFields>(start);
  const changed = (k: keyof PolicyFields) => f[k] !== start[k];
  const save = useMutation({
    mutationFn: () =>
      apiPost<{ by: string; message: string }>(`/workspaces/${workspace}/catalog/policy`, {
        name: f.name,
        // Only what changed is sent: the CLI keeps the rest of the current version.
        on: changed("on") ? f.on : null,
        to: changed("to") ? f.to : null,
        row_filter: changed("row_filter") ? f.row_filter : null,
        masks: changed("masks") ? maskLines(f.masks) : [],
        min_group_size: changed("min_group_size") && f.min_group_size ? Number(f.min_group_size) : null,
        expires: changed("expires") ? f.expires : null,
        reviewer: actor.reviewer,
      }),
    onSuccess: () => {
      actor.remember();
      void qc.invalidateQueries({ queryKey: ["catalog-policies"] });
      void qc.invalidateQueries({ queryKey: ["catalog-policy"] });
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate();
  };
  const input = (k: keyof PolicyFields, label: string, placeholder = "", readOnly = false) => (
    <label>
      <span>{label}</span>
      <input
        value={f[k]}
        placeholder={placeholder}
        readOnly={readOnly}
        maxLength={k === "row_filter" ? 2000 : 420}
        onChange={(e) => setF({ ...f, [k]: e.target.value })}
      />
    </label>
  );
  return (
    <section className="card" aria-label={initial ? "edit the policy" : "write a policy"}>
      <h2 className="card-label">{initial ? "Edit" : "Write a policy"}</h2>
      <p className="muted">
        Only an owner of the target may write it. Saving writes a draft, or a new version that a second person
        approves again.
      </p>
      <form className="gl-form" onSubmit={submit}>
        {input("name", "name (lower case, digits, - _ .)", "finance-analysts-read-sales", Boolean(initial))}
        {input("on", "on: product:, asset:, label: or domain: and a name", "product:sales")}
        {input("to", "to: group:, role: or person: and a name", "group:finance-analysts")}
        {input("row_filter", "row filter (one SQL expression over the table's columns; an asset only)", "org_id IN (11, 12)")}
        <label>
          <span>masks, one label or column=mask per line ({MASKS.join(", ")})</span>
          <textarea value={f.masks} rows={3} maxLength={4000} onChange={(e) => setF({ ...f, masks: e.target.value })} />
        </label>
        {input("min_group_size", "minimum group size for aggregates", "10")}
        {input("expires", "expires (YYYY-MM-DD)", "2027-06-30")}
        {actor.field}
        <button type="submit" className="btn primary" disabled={save.isPending || actor.missing || !f.name.trim()}>
          {initial ? "Save a new version" : "Write the draft"}
        </button>
      </form>
      {save.isError && <ErrorNote error={save.error} />}
      {save.isSuccess && <p className="ok-line">Saved as {save.data.by}.</p>}
    </section>
  );
}

export function CatalogPolicy() {
  const { id = "" } = useParams();
  const me = useOutletContext<Me>();
  const [params] = useSearchParams();
  const name = params.get("name") ?? "";
  const q = useQuery({
    queryKey: ["catalog-policy", id, name],
    queryFn: () => api<PolicyPage>(`/workspaces/${id}/catalog/policy?${new URLSearchParams({ name })}`),
    enabled: id !== "" && name !== "",
  });
  return (
    <div className="sem-page">
      <PageHead title={name || "Policy"} sub="An access policy: what it grants, to whom, who approved it and what changed." />
      <Nav workspace={id} />
      <NotEnforced />
      {q.isPending && <Skeleton rows={6} label="loading the policy" />}
      {q.isError && <ErrorNote error={q.error} what="policy" />}
      {q.data && <PolicyBody workspace={id} me={me} p={q.data} />}
    </div>
  );
}

function PolicyBody({ workspace, me, p }: { workspace: string; me: Me; p: PolicyPage }) {
  const pol = p.policy;
  const facts: [string, string][] = [
    ["grants", `${pol.grant.join(", ")} on ${pol.on.kind} ${pol.on.name}`],
    ["to", granteeWords(pol.to)],
    ["row filter", pol.row_filter ?? "none: every row"],
    [
      "masks",
      pol.mask && Object.keys(pol.mask).length > 0
        ? Object.entries(pol.mask)
            .map(([k, v]) => `${k}: ${v}`)
            .join(", ")
        : "none stated: labelled columns stay masked",
    ],
    ["minimum group size", pol.min_group_size ? String(pol.min_group_size) : "none"],
    ["expires", pol.expires ?? "never"],
    ["owners of the target", p.owners.length > 0 ? p.owners.join(", ") : "none yet"],
  ];
  return (
    <>
      <section className="card" aria-label="the policy">
        <h2 className="card-label">
          As written <span className={statusChip(p.status)}>{p.status}</span>
        </h2>
        <dl className="cat-facts">
          {facts.map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
        </dl>
        {pol.approval && (
          <p>
            Approved by {pol.approval.by} on {pol.approval.at}
            {p.status === "changed" && "; edited since, so the approval no longer holds"}.
          </p>
        )}
        {pol.withdrawn && (
          <p>
            Withdrawn by {pol.withdrawn.by} on {pol.withdrawn.at}: {pol.withdrawn.reason}
          </p>
        )}
        {pol.from_request && <p className="muted">Written by the approval of request {pol.from_request}.</p>}
        {p.problems.length > 0 && (
          <ul aria-label="problems">
            {p.problems.map((x) => (
              <li key={x} className="warn-line">
                {x}
              </li>
            ))}
          </ul>
        )}
      </section>
      <PolicyDecision workspace={workspace} me={me} p={p} />
      {mayOperate(me) && !me.read_only && p.status !== "withdrawn" && (
        <PolicyForm
          workspace={workspace}
          me={me}
          initial={{
            name: pol.name,
            on: `${pol.on.kind}:${pol.on.name}`,
            to: `${pol.to.kind}:${pol.to.name}`,
            row_filter: pol.row_filter ?? "",
            masks: Object.entries(pol.mask ?? {})
              .map(([k, v]) => `${k}=${v}`)
              .join("\n"),
            min_group_size: pol.min_group_size ? String(pol.min_group_size) : "",
            expires: pol.expires ?? "",
          }}
        />
      )}
      <Events workspace={workspace} events={p.events} subject={`policy ${pol.name}`} />
    </>
  );
}

function PolicyDecision({ workspace, me, p }: { workspace: string; me: Me; p: PolicyPage }) {
  const qc = useQueryClient();
  const actor = useActor(me);
  const [reason, setReason] = useState("");
  const decide = useMutation({
    mutationFn: (action: "approve" | "withdraw") =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/policy/${action}`, {
        name: p.policy.name,
        reason: action === "withdraw" ? reason : null,
        reviewer: actor.reviewer,
      }),
    onSuccess: () => {
      actor.remember();
      void qc.invalidateQueries({ queryKey: ["catalog-policy"] });
      void qc.invalidateQueries({ queryKey: ["catalog-policies"] });
    },
  });
  const can = mayReview(me) && !me.read_only;
  const open = p.status === "draft" || p.status === "changed";
  return (
    <section className="card" aria-label="decision">
      <h2 className="card-label">Decision</h2>
      <p>
        A second person approves it
        {p.not_approver.length > 0 && `: not ${p.not_approver.join(" or ")}, who wrote it since the last approval`}.
        An owner of the target ({p.owners.length > 0 ? p.owners.join(", ") : "none yet"}) withdraws it, with the reason.
      </p>
      {!can && <p className="muted">Deciding needs the review role, and is a person's: an API token never decides.</p>}
      {can && p.status !== "withdrawn" && (
        <>
          {actor.field}
          <div className="dk-actions">
            <button
              type="button"
              disabled={decide.isPending || actor.missing || !open || p.problems.length > 0}
              onClick={() => decide.mutate("approve")}
            >
              Approve as it is now
            </button>
            <input
              aria-label="reason to withdraw"
              placeholder="reason (needed to withdraw)"
              value={reason}
              maxLength={2000}
              onChange={(e) => setReason(e.target.value)}
            />
            <button
              type="button"
              disabled={decide.isPending || actor.missing || reason.trim() === ""}
              onClick={() => decide.mutate("withdraw")}
            >
              Withdraw
            </button>
          </div>
          {decide.isError && <ErrorNote error={decide.error} />}
          {decide.isSuccess && <p className="ok-line">Recorded as {decide.data.by}.</p>}
        </>
      )}
    </section>
  );
}

// ── Requests ──

export function CatalogRequests() {
  const { id = "" } = useParams();
  const me = useOutletContext<Me>();
  const [params, setParams] = useSearchParams();
  const state = params.get("state") ?? "";
  const q = useQuery({
    queryKey: ["catalog-requests", id, state],
    queryFn: () =>
      api<{ total: number; requests: RequestRow[] }>(
        `/workspaces/${id}/catalog/requests${state ? `?${new URLSearchParams({ state })}` : ""}`,
      ),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="Access requests"
        sub="Ask for read access with a purpose and for how long. The target's owner decides; an approval writes a grant that expires on its own."
      />
      <Nav workspace={id} />
      <NotEnforced />
      <div className="sem-views x-filters" role="group" aria-label="request filters">
        <select
          aria-label="state"
          value={state}
          onChange={(e) => setParams(e.target.value ? new URLSearchParams({ state: e.target.value }) : new URLSearchParams())}
        >
          <option value="">every state</option>
          {REQUEST_STATES.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
      </div>
      {mayOperate(me) && !me.read_only && <RaiseForm workspace={id} me={me} />}
      {q.isPending && <Skeleton rows={4} label="loading requests" />}
      {q.isError && <ErrorNote error={q.error} what="requests" />}
      {q.data && q.data.requests.length === 0 && <p className="muted">No request{state && ` ${state}`}.</p>}
      {q.data && q.data.requests.length > 0 && (
        <ul className="sem-items">
          {q.data.requests.map((r) => (
            <RequestItem key={r.id} workspace={id} me={me} r={r} />
          ))}
        </ul>
      )}
    </div>
  );
}

function RaiseForm({ workspace, me }: { workspace: string; me: Me }) {
  const qc = useQueryClient();
  const actor = useActor(me);
  const [f, setF] = useState({ on: "", purpose: "", days: "30" });
  const raise = useMutation({
    mutationFn: () =>
      apiPost<{ by: string; message: string }>(`/workspaces/${workspace}/catalog/request`, {
        on: f.on,
        purpose: f.purpose,
        days: Number(f.days),
        reviewer: actor.reviewer,
      }),
    onSuccess: () => {
      actor.remember();
      setF({ on: "", purpose: "", days: "30" });
      void qc.invalidateQueries({ queryKey: ["catalog-requests"] });
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    raise.mutate();
  };
  return (
    <section className="card" aria-label="ask for access">
      <h2 className="card-label">Ask for access</h2>
      <form className="gl-form" onSubmit={submit}>
        <label>
          <span>on: product:, asset: or domain: and a name</span>
          <input value={f.on} placeholder="product:sales" maxLength={420} onChange={(e) => setF({ ...f, on: e.target.value })} />
        </label>
        <label>
          <span>purpose</span>
          <textarea value={f.purpose} rows={2} maxLength={2000} onChange={(e) => setF({ ...f, purpose: e.target.value })} />
        </label>
        <label>
          <span>days (1 to 365)</span>
          <input type="number" min={1} max={365} value={f.days} onChange={(e) => setF({ ...f, days: e.target.value })} />
        </label>
        {actor.field}
        <button
          type="submit"
          className="btn primary"
          disabled={raise.isPending || actor.missing || !f.on.trim() || !f.purpose.trim()}
        >
          Ask
        </button>
      </form>
      {raise.isError && <ErrorNote error={raise.error} />}
      {raise.isSuccess && <p className="ok-line">{raise.data.message}</p>}
    </section>
  );
}

function RequestItem({ workspace, me, r }: { workspace: string; me: Me; r: RequestRow }) {
  const qc = useQueryClient();
  const actor = useActor(me);
  const [reason, setReason] = useState("");
  const decide = useMutation({
    mutationFn: (action: "approve" | "refuse") =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/request/${action}`, {
        id: r.id,
        reason: action === "refuse" ? reason : null,
        reviewer: actor.reviewer,
      }),
    onSuccess: () => {
      actor.remember();
      void qc.invalidateQueries({ queryKey: ["catalog-requests"] });
      void qc.invalidateQueries({ queryKey: ["catalog-policies"] });
    },
  });
  const can = mayReview(me) && !me.read_only && r.state === "requested";
  return (
    <li className="sem-item">
      <strong>{r.on}</strong> <span className={statusChip(r.state)}>{r.state}</span>{" "}
      <span className="muted">
        by {r.requester} on {r.raised_at} for {r.days} day(s)
      </span>
      <div>{r.purpose}</div>
      <div className="muted">
        {r.state === "requested" &&
          (r.deciders.length > 0 ? `Decided by ${r.deciders.join(" or ")}.` : "Nobody may decide it yet: the target has no owner.")}
        {r.decided_by && `Decided by ${r.decided_by}.`}
        {r.reason && ` Reason: ${r.reason}.`}
        {r.policy && (
          <>
            {" "}
            Grant <Link to={policyHref(workspace, r.policy)}>{r.policy}</Link> until {r.expires}.
          </>
        )}{" "}
        <Link to={auditHref(workspace, `request ${r.id}`)}>its trail</Link>
      </div>
      {can && (
        <>
          {actor.field}
          <div className="dk-actions">
            <button type="button" disabled={decide.isPending || actor.missing} onClick={() => decide.mutate("approve")}>
              Approve for {r.days} day(s)
            </button>
            <input
              aria-label={`reason to refuse ${r.id}`}
              placeholder="reason (needed to refuse)"
              value={reason}
              maxLength={2000}
              onChange={(e) => setReason(e.target.value)}
            />
            <button
              type="button"
              disabled={decide.isPending || actor.missing || reason.trim() === ""}
              onClick={() => decide.mutate("refuse")}
            >
              Refuse
            </button>
          </div>
        </>
      )}
      {decide.isError && <ErrorNote error={decide.error} />}
    </li>
  );
}

// ── Audit ──

export function CatalogAudit() {
  const { id = "" } = useParams();
  const [params] = useSearchParams();
  const subject = params.get("subject") ?? "";
  const q = useQuery({
    queryKey: ["catalog-audit", id, subject],
    queryFn: () =>
      api<{ total: number; events: AuditEvent[]; not_yet: string[] }>(
        `/workspaces/${id}/catalog/audit${subject ? `?${new URLSearchParams({ subject })}` : ""}`,
      ),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="Access audit"
        sub="Who wrote, approved, withdrew, raised and decided which policy or request, newest first. Every step is a version in the append-only ledger."
      />
      <Nav workspace={id} />
      {subject && (
        <p>
          Only {subject} · <Link to={auditHref(id)}>everything</Link>
        </p>
      )}
      {q.isPending && <Skeleton rows={6} label="loading the audit" />}
      {q.isError && <ErrorNote error={q.error} what="audit" />}
      {q.data && <Events workspace={id} events={q.data.events} />}
      {q.data && (
        <ul className="muted" aria-label="not recorded yet">
          {q.data.not_yet.map((n) => (
            <li key={n}>Not recorded yet: {n}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Events({ workspace, events, subject }: { workspace: string; events: AuditEvent[]; subject?: string }) {
  return (
    <section className="card" aria-label="trail">
      <h2 className="card-label">
        Trail ({events.length}){subject && <> · <Link to={auditHref(workspace, subject)}>in the audit view</Link></>}
      </h2>
      {events.length === 0 ? (
        <p className="muted">Nothing yet.</p>
      ) : (
        <table className="lm-table">
          <thead>
            <tr>
              <th>when</th>
              <th>who</th>
              <th>what</th>
              <th>subject</th>
              <th>detail</th>
            </tr>
          </thead>
          <tbody>
            {events.map((e) => (
              <tr key={`${e.at}:${e.subject}:${e.what}`}>
                <td>{e.at}</td>
                <td>{e.by}</td>
                <td>{e.what}</td>
                <td>{e.subject}</td>
                <td>{e.detail ?? ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
