// RFC 0316 §2 (console P6.12) — the business glossary: every term with its status, filtered by domain, status
// and text; a new draft; and drafts proposed from business meanings (RFC 0170), which a person adds. Read from
// `ekos govern term list|propose --json`; adding writes a draft through `ekos govern term add`, never an
// approval.

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useNavigate, useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { type Me, mayOperate } from "../WorkspaceShell";
import { assetHref } from "./catalog-shared";
import { TermForm } from "./GlossaryForm";
import {
  type Domain,
  type Proposal,
  STATUSES,
  type TermSummary,
  conceptId,
  filterTerms,
  glossaryHref,
  statusChip,
  termHref,
} from "./glossary-shared";

export function Glossary() {
  const me = useOutletContext<Me>();
  const { id = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const domain = params.get("domain") ?? "";
  const status = params.get("status") ?? "";
  const [q, setQ] = useState("");
  const [adding, setAdding] = useState(false);
  const [showProposals, setShowProposals] = useState(false);
  const navigate = useNavigate();
  const qs = new URLSearchParams(Object.entries({ domain, status }).filter(([, v]) => v !== "")).toString();
  const list = useQuery({
    queryKey: ["glossary", id, qs],
    queryFn: () => api<{ total: number; terms: TermSummary[] }>(`/workspaces/${id}/glossary${qs ? `?${qs}` : ""}`),
    enabled: id !== "",
  });
  const domains = useQuery({
    queryKey: ["glossary-domains", id],
    queryFn: () => api<{ domains: Domain[] }>(`/workspaces/${id}/glossary/domains`),
    enabled: id !== "",
  });
  const ds = domains.data?.domains ?? [];
  const canWrite = mayOperate(me) && !me.read_only;
  const setFilter = (k: string, v: string) => {
    const p = new URLSearchParams(params);
    if (v === "") p.delete(k);
    else p.set(k, v);
    setParams(p);
  };

  return (
    <div className="sem-page">
      <PageHead
        title="Glossary"
        sub="Business terms with their definitions, owners and the assets that carry them. A term is approved by its owner or an owner of its domain, and an edit stops the approval from holding until they approve it again."
      />
      <p className="muted">
        <Link to={`/w/${id}/catalog`}>← Catalog</Link>
      </p>
      <div className="sem-views x-filters" role="search" aria-label="glossary filters">
        <input aria-label="filter terms" placeholder="name, synonym or definition" value={q} onChange={(e) => setQ(e.target.value)} />
        <select aria-label="domain filter" value={domain} onChange={(e) => setFilter("domain", e.target.value)}>
          <option value="">every domain</option>
          {ds.map((d) => (
            <option key={d.name} value={d.name}>
              {d.name}
            </option>
          ))}
        </select>
        <select aria-label="status filter" value={status} onChange={(e) => setFilter("status", e.target.value)}>
          <option value="">every status</option>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {s}
            </option>
          ))}
        </select>
        {canWrite && (
          <button type="button" onClick={() => setAdding((x) => !x)}>
            {adding ? "Close" : "New term"}
          </button>
        )}
      </div>
      {adding && (
        <section className="card" aria-label="new term">
          <h2 className="card-label">New draft term</h2>
          {ds.length === 0 ? (
            <p className="muted">
              A term belongs to a domain, and there is none yet: an admin creates one with{" "}
              <code>ekos govern domain add</code>.
            </p>
          ) : (
            <TermForm
              workspace={id}
              me={me}
              domains={ds}
              initial={{ domain, name: "", definition: "", synonyms: "", owner: "", links: "" }}
              onDone={(key) => navigate(termHref(id, key))}
            />
          )}
        </section>
      )}
      <Terms workspace={id} query={list} q={q} />
      <section className="card" aria-label="proposals">
        <h2 className="card-label">Proposed from business meanings</h2>
        {showProposals ? (
          <Proposals workspace={id} me={me} domains={ds} canWrite={canWrite} />
        ) : (
          <>
            <p className="muted">
              Drafts recovered from code and data (RFC 0170), each with the columns its rule reads. Reading them goes
              through the whole ledger, so they load on request.
            </p>
            <button type="button" onClick={() => setShowProposals(true)}>
              Show proposals
            </button>
          </>
        )}
      </section>
    </div>
  );
}

function Terms({
  workspace,
  query,
  q,
}: {
  workspace: string;
  query: ReturnType<typeof useQuery<{ total: number; terms: TermSummary[] }>>;
  q: string;
}) {
  if (query.isPending) return <Skeleton rows={4} label="loading the glossary" />;
  if (query.isError) return <ErrorNote error={query.error} />;
  const terms = filterTerms(query.data.terms, q);
  if (query.data.total === 0) {
    return (
      <Empty title="No terms here yet" icon="catalog">
        Nobody has added a term with these filters. A draft can come from a person or from a business meaning below;
        its owner approves it.
      </Empty>
    );
  }
  return (
    <section className="card" aria-label="terms">
      <h2 className="card-label">
        {terms.length} of {query.data.total} term(s)
      </h2>
      <ul className="sem-items">
        {terms.map((t) => (
          <li key={t.term} className="sem-item">
            <Link to={termHref(workspace, t.term)}>{t.name}</Link> <span className={statusChip(t.status)}>{t.status}</span>{" "}
            <Link className="muted" to={glossaryHref(workspace, { domain: t.domain })}>
              {t.domain}
            </Link>
            <div>{t.definition || <span className="muted">no definition yet</span>}</div>
            <span className="muted">
              {t.owner ? `owner ${t.owner}` : "no owner"} · {t.links.length} linked asset(s)
              {t.synonyms.length > 0 && ` · also ${t.synonyms.join(", ")}`}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Proposals({
  workspace,
  me,
  domains,
  canWrite,
}: {
  workspace: string;
  me: Me;
  domains: Domain[];
  canWrite: boolean;
}) {
  const navigate = useNavigate();
  const [open, setOpen] = useState<string | null>(null);
  const props = useQuery({
    queryKey: ["glossary-proposals", workspace],
    queryFn: () => api<{ semantics: boolean; proposals: Proposal[] }>(`/workspaces/${workspace}/glossary/proposals`),
  });
  if (props.isPending) return <Skeleton rows={3} label="reading business meanings" />;
  if (props.isError) return <ErrorNote error={props.error} />;
  if (!props.data.semantics) {
    return (
      <p className="muted">
        No business meanings were derived for this project: set <code>[semantics] enabled = true</code> in{" "}
        <code>ekos.toml</code> and commit.
      </p>
    );
  }
  if (props.data.proposals.length === 0) return <p className="muted">No business meaning to propose.</p>;
  return (
    <ul className="sem-items">
      {props.data.proposals.map((p) => {
        const concept = conceptId(p.source);
        return (
          <li key={p.source} className="sem-item">
            <strong>{p.name}</strong> <span className="chip small">{p.status}</span>
            {p.existing && (
              <>
                {" "}
                in the glossary as <Link to={termHref(workspace, p.existing)}>{p.existing}</Link>
              </>
            )}
            <div>{p.definition || <span className="muted">no definition recovered</span>}</div>
            <span className="muted">
              {p.links.length === 0
                ? "no asset matched"
                : p.links.slice(0, 5).map((l, n) => (
                    <span key={l.asset}>
                      {n > 0 && ", "}
                      <Link to={assetHref(workspace, l.asset)}>{l.asset}</Link>
                    </span>
                  ))}
              {p.links.length > 5 && ` and ${p.links.length - 5} more`}
            </span>
            {canWrite && !p.existing && concept && (
              <div>
                {open === p.source ? (
                  <TermForm
                    workspace={workspace}
                    me={me}
                    domains={domains}
                    initial={{ domain: "", name: p.name, definition: "", synonyms: "", owner: "", links: "", from_concept: concept }}
                    onDone={(key) => navigate(termHref(workspace, key))}
                  />
                ) : (
                  <button type="button" onClick={() => setOpen(p.source)} disabled={domains.length === 0}>
                    Add as a draft
                  </button>
                )}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
