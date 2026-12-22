// RFC 0316 §2 (console P6.12) — one glossary term: its definition and where it came from, what changed since it
// was approved, what a change reaches through lineage, the assets it is linked to, its versions, and the
// decision. Read from `ekos govern term show --json`. Approving and deprecating are a person's
// (`ekos govern term approve|deprecate`, human-only); the CLI lets only the term's owner or an owner of its
// domain decide, and this page says who that is before anyone tries.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { api, apiPost } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { type Me, mayOperate, mayReview } from "../WorkspaceShell";
import { assetHref } from "./catalog-shared";
import { ReviewerField } from "./decide-kit";
import { TermForm } from "./GlossaryForm";
import {
  type Domain,
  type TermPage,
  changeText,
  glossaryHref,
  impactCount,
  statusChip,
  statusWords,
} from "./glossary-shared";
import { loadReviewer, saveReviewer } from "./semantics-shared";

const FIRST = 20;

export function GlossaryTerm() {
  const me = useOutletContext<Me>();
  const { id = "" } = useParams();
  const [params] = useSearchParams();
  const key = params.get("key") ?? "";
  const page = useQuery({
    queryKey: ["glossary-term", id, key],
    queryFn: () => api<TermPage>(`/workspaces/${id}/glossary/term?key=${encodeURIComponent(key)}`),
    enabled: id !== "" && key !== "",
  });
  const [editing, setEditing] = useState(false);

  if (key === "") {
    return (
      <Empty title="No term named" icon="catalog">
        Open a term from the <Link to={glossaryHref(id)}>glossary</Link>.
      </Empty>
    );
  }
  if (page.isPending) return <Skeleton rows={6} label="loading the term" />;
  if (page.isError) return <ErrorNote error={page.error} what="glossary term" />;
  const t = page.data;
  const canEdit = mayOperate(me) && !me.read_only;

  return (
    <div className="sem-page cat-page">
      <PageHead title={t.name} sub={`${t.status === "approved" ? "An" : "A"} ${t.status} term of ${t.domain}: ${statusWords(t)}.`} />
      <p className="muted">
        <Link to={glossaryHref(id)}>← Glossary</Link> · <Link to={glossaryHref(id, { domain: t.domain })}>{t.domain}</Link>
      </p>
      <section className="card" aria-label="definition">
        <h2 className="card-label">
          Definition <span className={statusChip(t.status)}>{t.status}</span>
        </h2>
        <p>{t.definition || <span className="muted">No definition yet: a term without one cannot be approved.</span>}</p>
        <dl className="cat-facts">
          {(
            [
              ["owner", t.owner ?? "none"],
              ["synonyms", t.synonyms.length > 0 ? t.synonyms.join(", ") : "—"],
              ["parent", t.parent ?? "—"],
              ["came from", t.source === "person" ? "a person" : t.source],
              ["last changed by", t.changed_by || "—"],
            ] as const
          ).map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
        </dl>
        {canEdit && (
          <button type="button" onClick={() => setEditing((x) => !x)}>
            {editing ? "Close" : "Edit"}
          </button>
        )}
        {editing && (
          <TermForm
            workspace={id}
            me={me}
            domains={[] as Domain[]}
            editing
            initial={{
              domain: t.domain,
              name: t.name,
              definition: t.definition,
              synonyms: "",
              owner: t.owner ?? "",
              links: "",
            }}
            onDone={() => setEditing(false)}
          />
        )}
      </section>
      <SinceApproval t={t} />
      <Decision workspace={id} me={me} t={t} />
      <Impact workspace={id} t={t} />
      <section className="card" aria-label="linked assets">
        <h2 className="card-label">Linked assets ({t.links.length})</h2>
        {t.links.length === 0 ? (
          <p className="muted">No asset carries this term yet.</p>
        ) : (
          <ul className="sem-items">
            {t.links.map((l) => (
              <li key={l.asset} className="sem-item">
                <Link to={assetHref(id, l.asset)}>{l.asset}</Link>{" "}
                <span className="muted">{l.how === "concept" ? "the business meaning reads it" : "linked by a person"}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
      <section className="card" aria-label="history">
        <h2 className="card-label">Versions ({t.history.length})</h2>
        <ol className="sem-items">
          {t.history.map((h) => (
            <li key={h.at} className="sem-item">
              <span className={statusChip(h.status)}>{h.status}</span> <span className="muted">{h.at}</span> by{" "}
              {h.changed_by || "—"}
              <div>{h.definition || <span className="muted">no definition</span>}</div>
            </li>
          ))}
        </ol>
      </section>
    </div>
  );
}

function SinceApproval({ t }: { t: TermPage }) {
  if (t.status !== "changed") return null;
  return (
    <section className="card" aria-label="changes since approval">
      <h2 className="card-label">Changed since {t.approval?.by ?? "?"} approved it</h2>
      {t.since_approval === null ? (
        <p className="muted">The approved version is not in this term's history, so the changes cannot be shown.</p>
      ) : (
        <table className="gl-changes">
          <thead>
            <tr>
              <th>field</th>
              <th>as approved</th>
              <th>now</th>
            </tr>
          </thead>
          <tbody>
            {t.since_approval.map((c) => (
              <tr key={c.field}>
                <td>{c.field}</td>
                <td>{changeText(c.approved)}</td>
                <td>{changeText(c.now)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function Decision({ workspace, me, t }: { workspace: string; me: Me; t: TermPage }) {
  const qc = useQueryClient();
  const [reviewer, setReviewer] = useState(loadReviewer());
  const decide = useMutation({
    mutationFn: (action: "approve" | "deprecate") =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/glossary/term/${action}`, {
        key: t.term,
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      void qc.invalidateQueries({ queryKey: ["glossary-term"] });
      void qc.invalidateQueries({ queryKey: ["glossary"] });
      void qc.invalidateQueries({ queryKey: ["catalog-home"] });
    },
  });
  const canDecide = mayReview(me) && !me.read_only;
  const needsName = me.mode !== "oidc" && !reviewer.trim();
  const reach = impactCount(t.impact);
  return (
    <section className="card" aria-label="decision">
      <h2 className="card-label">Decision</h2>
      <p>
        {t.deciders.length === 0
          ? "Nobody may decide this term yet: it has no owner and its domain has none. An admin names a domain owner, or an edit names the term's owner."
          : `Only ${t.deciders.join(", ")} may approve or deprecate it; anyone else is refused.`}
      </p>
      {!t.domain_known && <p className="muted">Its domain no longer exists.</p>}
      {!canDecide && <p className="muted">Deciding needs the review role, and is a person's: an API token never decides.</p>}
      {canDecide && (
        <>
          <p className="muted">
            An approval holds for the definition, synonyms, parent and links as they are now; it reaches {reach} asset(s)
            through lineage (below).
          </p>
          {me.mode !== "oidc" && (
            <>
              <p className="muted">
                Nobody is signed in here, so a decision is recorded as {me.mode}:&lt;name&gt;; it is accepted only
                when the owner is named that way.
              </p>
              <ReviewerField ariaLabel="reviewer" value={reviewer} onChange={setReviewer} />
            </>
          )}
          <div className="dk-actions">
            <button
              type="button"
              disabled={decide.isPending || needsName || t.status === "approved" || t.definition.trim() === ""}
              onClick={() => decide.mutate("approve")}
            >
              Approve as it is now
            </button>
            <button
              type="button"
              disabled={decide.isPending || needsName || t.status === "deprecated"}
              onClick={() => decide.mutate("deprecate")}
            >
              Deprecate
            </button>
          </div>
          {decide.isError && <ErrorNote error={decide.error} />}
          {decide.isSuccess && <p className="ok-line">Recorded as {decide.data.by}.</p>}
        </>
      )}
    </section>
  );
}

function Impact({ workspace, t }: { workspace: string; t: TermPage }) {
  const [all, setAll] = useState(false);
  const types = Object.entries(t.impact);
  const n = impactCount(t.impact);
  return (
    <section className="card" aria-label="impact">
      <h2 className="card-label">What a change reaches ({n})</h2>
      {n === 0 ? (
        <p className="muted">Nothing: no linked asset, or none has anything downstream.</p>
      ) : (
        <>
          <p className="muted">The linked assets and everything downstream of them through lineage, up to four steps.</p>
          <div className="cat-cols">
            {types.map(([type, names]) => (
              <div key={type}>
                <h3 className="dk-sub">
                  {type} ({names.length})
                </h3>
                <ul className="sem-items">
                  {(all ? names : names.slice(0, FIRST)).map((q) => (
                    <li key={q} className="sem-item">
                      <Link to={assetHref(workspace, q)}>{q}</Link>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
          {!all && types.some(([, v]) => v.length > FIRST) && (
            <button type="button" onClick={() => setAll(true)}>
              Show all {n}
            </button>
          )}
        </>
      )}
    </section>
  );
}
