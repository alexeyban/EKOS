// RFC 0318 §7 (console P6.14) — estate health: per domain, what is undefined, unowned, unchecked or undecided.
// Each count links to its list, and each item has its action: name a domain's owner or add the asset to a domain
// (admin), confirm a label or take it off with the reason (review, a person's), or open the page where the rest
// is done (a term's approval, a table's checks). Counts and lists come from one read, so a count is always the
// length of its list.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { Link, useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { api, apiPost } from "../api/client";
import { ErrorNote, PageHead, Skeleton } from "../ui";
import { type Me, mayAdmin, mayReview } from "../WorkspaceShell";
import { assetHref } from "./catalog-shared";
import { ReviewerField } from "./decide-kit";
import {
  type DomainHealth,
  type HealthItem,
  type HealthPage,
  LIST_ORDER,
  LIST_WORDS,
  type ListName,
  actionHref,
  coverage,
  healthHref,
  qualityHref,
  ruleFor,
} from "./govern-shared";
import { loadReviewer, saveReviewer } from "./semantics-shared";

export function CatalogHealth() {
  const { id = "" } = useParams();
  const me = useOutletContext<Me>();
  const [params] = useSearchParams();
  const list = (params.get("list") ?? "") as ListName | "";
  const domain = params.get("domain") ?? "";
  const qs = new URLSearchParams(
    Object.entries({ list, domain }).filter(([, v]) => v !== ""),
  ).toString();
  const q = useQuery({
    queryKey: ["catalog-health", id, qs],
    queryFn: () => api<HealthPage>(`/workspaces/${id}/catalog/health?${qs}${qs ? "&" : ""}limit=500`),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="Estate health"
        sub="What is still undefined, unowned, unchecked or undecided, per domain. Each count opens its list; each item says what clears it."
      />
      <p>
        <Link to={`/w/${id}/catalog`}>← catalog</Link> · <Link to={qualityHref(id)}>quality</Link>
        {list && (
          <>
            {" "}
            · <Link to={healthHref(id)}>every domain</Link>
          </>
        )}
      </p>
      {q.isPending && <Skeleton rows={6} label="loading estate health" />}
      {q.isError && <ErrorNote error={q.error} what="estate health" />}
      {q.data && (
        <>
          {!q.data.current_compile && (
            <p className="muted">No compiled model was found: objects from earlier compiles may be counted.</p>
          )}
          {!q.data.review_state && (
            <p className="muted">No review state yet: labels come from the review's personal-data items.</p>
          )}
          {q.data.list ? (
            <ListView workspace={id} me={me} list={q.data.list} />
          ) : (
            <Overview workspace={id} h={q.data} />
          )}
          <section className="card" aria-label="not counted yet">
            <h2 className="card-label">Not counted yet</h2>
            <ul className="muted">
              {q.data.not_yet.map((n) => (
                <li key={n}>{n}</li>
              ))}
            </ul>
          </section>
        </>
      )}
    </div>
  );
}

function Overview({ workspace, h }: { workspace: string; h: HealthPage }) {
  return (
    <>
      <section className="card" aria-label="per domain">
        <h2 className="card-label">Per domain</h2>
        <div className="table-scroll">
          <table className="lm-table">
            <thead>
              <tr>
                <th>domain</th>
                {LIST_ORDER.map((l) => (
                  <th key={l}>{LIST_WORDS[l]}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {h.domains.map((d) => (
                <tr key={d.domain}>
                  <th scope="row">
                    {d.domain}
                    <div className="muted">{d.owners.length > 0 ? `owned by ${d.owners.join(", ")}` : "no owner"}</div>
                  </th>
                  {LIST_ORDER.map((l) => (
                    <td key={l}>
                      {d.counts[l] > 0 ? (
                        <Link to={healthHref(workspace, l, d.domain)} aria-label={`${d.counts[l]} ${LIST_WORDS[l]} in ${d.domain}`}>
                          {d.counts[l].toLocaleString()}
                        </Link>
                      ) : (
                        <span className="muted">0</span>
                      )}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      <section className="card" aria-label="coverage">
        <h2 className="card-label">Coverage</h2>
        {h.domains.map((d) => (
          <Coverage key={d.domain} d={d} />
        ))}
      </section>
      <section className="card" aria-label="the whole estate">
        <h2 className="card-label">The whole estate</h2>
        <p>
          {h.estate.open_conflicts === null ? (
            "Open conflicts: unknown (no commit has written the conflicts manifest)."
          ) : (
            <>
              <Link to={`/w/${workspace}/conflicts`}>{h.estate.open_conflicts.toLocaleString()} open conflict(s)</Link>{" "}
              where sources disagree.
            </>
          )}
        </p>
        {h.estate.stale_signoffs.length === 0 ? (
          <p className="muted">No stale sign-off.</p>
        ) : (
          <>
            <p>
              <Link to={`/w/${workspace}/review`}>{h.estate.stale_signoffs.length} stale sign-off(s)</Link>: what was
              signed has changed since.
            </p>
            <ul className="sem-items">
              {h.estate.stale_signoffs.map((s) => (
                <li key={s.subject} className="sem-item">
                  {s.subject}
                  <span className="muted">
                    {" "}
                    · signed by {s.signed_by ?? "?"} on {s.signed_at ?? "?"}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
      </section>
    </>
  );
}

function Coverage({ d }: { d: DomainHealth }) {
  const facts: [string, string][] = [
    ["assets owned", coverage(d.owned, d.assets)],
    ["columns described", coverage(d.described, d.columns)],
    ["terms approved", coverage(d.approved_terms, d.terms)],
    ["labels confirmed", coverage(d.labels_confirmed, d.labels_own)],
  ];
  return (
    <>
      <h3 className="card-label">{d.domain}</h3>
      <dl className="cat-facts">
        {facts.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}

function ListView({ workspace, me, list }: { workspace: string; me: Me; list: NonNullable<HealthPage["list"]> }) {
  const [domainForm, setDomainForm] = useState<{ name: string; rule: string } | null>(null);
  // The item leaves the list once decided, so what was recorded is said here, above the list.
  const [recorded, setRecorded] = useState<string | null>(null);
  return (
    <section className="card" aria-label={LIST_WORDS[list.name]}>
      <h2 className="card-label">
        {LIST_WORDS[list.name]}
        {list.domain ? ` in ${list.domain === "unassigned" ? "(unassigned)" : list.domain}` : ""}:{" "}
        {list.total.toLocaleString()}
        {list.items.length < list.total && `, first ${list.items.length}`}
      </h2>
      {recorded && <p className="ok-line">{recorded}</p>}
      {domainForm && (
        <DomainForm workspace={workspace} me={me} initial={domainForm} onDone={() => setDomainForm(null)} />
      )}
      {list.items.length === 0 ? (
        <p className="muted">Nothing in this list.</p>
      ) : (
        <ul className="sem-items">
          {list.items.map((i) => (
            <Row
              key={`${i.subject}:${i.kind}`}
              workspace={workspace}
              me={me}
              item={i}
              onDomain={(name, rule) => setDomainForm({ name, rule })}
              onRecorded={setRecorded}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function Row({
  workspace,
  me,
  item,
  onDomain,
  onRecorded,
}: {
  workspace: string;
  me: Me;
  item: HealthItem;
  onDomain: (name: string, rule: string) => void;
  onRecorded: (what: string) => void;
}) {
  const href = actionHref(workspace, item);
  const admin = mayAdmin(me) && !me.read_only;
  let action;
  if (href) {
    action = <Link to={href}>{item.action.words}</Link>;
  } else if (item.action.kind === "confirm_label") {
    action = <LabelDecision workspace={workspace} me={me} item={item} onRecorded={onRecorded} />;
  } else if (admin) {
    action = (
      <button
        type="button"
        className="btn link"
        onClick={() => onDomain(item.action.domain ?? "", item.action.kind === "assign_domain" ? ruleFor(item.subject) : "")}
      >
        {item.action.words}
      </button>
    );
  } else {
    action = <span className="muted">{item.action.words} (an admin's)</span>;
  }
  return (
    <li className="sem-item">
      <span className="chip small">{item.kind.replaceAll("_", " ")}</span>{" "}
      {item.asset && item.action.kind !== "open_asset" ? (
        <Link to={assetHref(workspace, item.asset)}>{item.subject}</Link>
      ) : (
        <span>{item.subject}</span>
      )}
      <div className="muted">{item.detail}</div>
      <div>{action}</div>
    </li>
  );
}

function LabelDecision({
  workspace,
  me,
  item,
  onRecorded,
}: {
  workspace: string;
  me: Me;
  item: HealthItem;
  onRecorded: (what: string) => void;
}) {
  const qc = useQueryClient();
  const [reviewer, setReviewer] = useState(loadReviewer());
  const [reason, setReason] = useState("");
  const decide = useMutation({
    mutationFn: (action: "confirm" | "downgrade") =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/label/${action}`, {
        column: item.subject,
        label: item.kind,
        reason: reason.trim() || null,
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: (r, action) => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      onRecorded(`${item.kind.replaceAll("_", " ")} on ${item.subject}: ${action === "confirm" ? "confirmed" : "taken off"}, recorded as ${r.by}.`);
      void qc.invalidateQueries({ queryKey: ["catalog-health"] });
      void qc.invalidateQueries({ queryKey: ["catalog-home"] });
    },
  });
  if (!(mayReview(me) && !me.read_only)) {
    return <span className="muted">{item.action.words} (needs the review role; a person's, never a token's)</span>;
  }
  const needsName = me.mode !== "oidc" && !reviewer.trim();
  return (
    <div className="dk-actions">
      {me.mode !== "oidc" && <ReviewerField ariaLabel={`who decides ${item.subject}`} value={reviewer} onChange={setReviewer} />}
      <input
        aria-label={`reason for ${item.subject}`}
        placeholder="reason (needed to take it off)"
        value={reason}
        maxLength={2000}
        onChange={(e) => setReason(e.target.value)}
      />
      <button type="button" disabled={decide.isPending || needsName} onClick={() => decide.mutate("confirm")}>
        Confirm {item.kind.replaceAll("_", " ")}
      </button>
      <button
        type="button"
        disabled={decide.isPending || needsName || reason.trim() === ""}
        onClick={() => decide.mutate("downgrade")}
      >
        Take it off
      </button>
      {decide.isError && <ErrorNote error={decide.error} />}
    </div>
  );
}

function DomainForm({
  workspace,
  me,
  initial,
  onDone,
}: {
  workspace: string;
  me: Me;
  initial: { name: string; rule: string };
  onDone: () => void;
}) {
  const qc = useQueryClient();
  const [f, setF] = useState({ name: initial.name, owner: "", rule: initial.rule });
  const [reviewer, setReviewer] = useState(loadReviewer());
  const save = useMutation({
    mutationFn: () =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/domain`, {
        name: f.name,
        owners: f.owner.trim() ? [f.owner.trim()] : [],
        rules: f.rule.trim() ? [f.rule.trim()] : [],
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      void qc.invalidateQueries({ queryKey: ["catalog-health"] });
      void qc.invalidateQueries({ queryKey: ["catalog-home"] });
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate();
  };
  return (
    <form className="gl-form" aria-label="change a domain" onSubmit={submit}>
      <p className="muted">
        Creates the domain if it does not exist, or adds the owner and the rule to it. Its owner then confirms its
        membership (<code>ekos govern domain confirm</code>).
      </p>
      <label>
        <span>domain</span>
        <input value={f.name} maxLength={120} required onChange={(e) => setF({ ...f, name: e.target.value })} />
      </label>
      <label>
        <span>owner (an identity: an OIDC subject or a group)</span>
        <input value={f.owner} maxLength={200} onChange={(e) => setF({ ...f, owner: e.target.value })} />
      </label>
      <label>
        <span>membership rule (name:, qualified:, system: or layer: and a value; * matches any text)</span>
        <input value={f.rule} maxLength={400} onChange={(e) => setF({ ...f, rule: e.target.value })} />
      </label>
      {me.mode !== "oidc" && <ReviewerField ariaLabel="who changes the domain" value={reviewer} onChange={setReviewer} />}
      <div className="dk-actions">
        <button
          type="submit"
          className="btn primary"
          disabled={save.isPending || !f.name.trim() || (!f.owner.trim() && !f.rule.trim())}
        >
          Save the domain
        </button>
        <button type="button" className="btn link" onClick={onDone}>
          close
        </button>
      </div>
      {save.isError && <ErrorNote error={save.error} />}
      {save.isSuccess && <p className="ok-line">Saved as {save.data.by}.</p>}
    </form>
  );
}
