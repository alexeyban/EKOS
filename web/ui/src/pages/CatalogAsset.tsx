// RFC 0315–0318 (console P6.11) — one data asset's page: what it is and where that is said, its columns, where
// it comes from and goes, its domain, glossary terms, sensitivity labels, quality, the review items and sign-offs
// that cover it, and its evidence. Read from `ekos govern asset --json`; nothing is decided here. A facet that is
// not built yet is named, never shown as empty.

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import {
  type AssetPage,
  type Neighbour,
  type Placed,
  assetHref,
  labelsByColumn,
  pct,
  qualityChip,
  scoreWords,
  trendShares,
} from "./catalog-shared";
import { statusChip, termHref } from "./glossary-shared";
import { lineageHref } from "./lineage-shared";
import { ObjectPanel } from "./ObjectPanel";

export function CatalogAsset() {
  const { id = "" } = useParams();
  const [params] = useSearchParams();
  const name = params.get("name") ?? "";
  const page = useQuery({
    queryKey: ["catalog-asset", id, name],
    queryFn: () => api<AssetPage>(`/workspaces/${id}/catalog/asset?name=${encodeURIComponent(name)}`),
    enabled: id !== "" && name !== "",
  });
  // The evidence panel shows the asset's object; a related object opened from it replaces it there.
  const [evidence, setEvidence] = useState<string | null>(null);

  if (name === "") {
    return (
      <Empty title="No asset named" icon="search">
        Open an asset from the <Link to={`/w/${id}/catalog`}>catalog</Link>.
      </Empty>
    );
  }
  if (page.isPending) return <Skeleton rows={10} label="loading the asset" />;
  if (page.isError) return <ErrorNote error={page.error} what={`asset ${name}`} />;
  const p = page.data;
  const a = p.asset;
  return (
    <div className="sem-page">
      <PageHead
        title={a.qualified_name}
        sub={
          <>
            <span className="chip small">{a.type}</span> <span className="muted">{a.layer} · {a.system}</span>
            {p.domain ? (
              <span className="muted"> · domain {p.domain.name} ({p.domain.state})</span>
            ) : (
              <span className="muted"> · no domain</span>
            )}
          </>
        }
        actions={
          <>
            <Link className="btn" to={`/w/${id}/catalog`}>
              Catalog
            </Link>
            <button type="button" className="btn" onClick={() => setEvidence((x) => (x ? null : a.object))}>
              {evidence ? "Hide evidence" : "Evidence"}
            </button>
          </>
        }
      />
      <div className={evidence ? "sem-layout with-panel" : "sem-layout"}>
        <div className="cat-page">
          <About p={p} />
          {p.quality && <Quality p={p} />}
          <Governance workspace={id} p={p} />
          <Lineage workspace={id} p={p} />
          <Review p={p} />
          {p.columns && p.columns.length > 0 && <Columns p={p} />}
          {p.not_yet.length > 0 && (
            <p className="muted">Not built yet: {p.not_yet.join(", ")}.</p>
          )}
        </div>
        {evidence && (
          <ObjectPanel
            key={evidence}
            workspace={id}
            objectId={evidence}
            onClose={() => setEvidence(null)}
            onGoto={(other) => setEvidence(other)}
          />
        )}
      </div>
    </div>
  );
}

function About({ p }: { p: AssetPage }) {
  const facts = Object.entries(p.about);
  return (
    <section className="card" aria-label="about">
      <h2 className="card-label">What it is</h2>
      {p.description.length === 0 ? (
        <p className="muted">No description: no source comment, documentation or generated text says what it is.</p>
      ) : (
        p.description.map((d) => (
          <p key={d.source}>
            {d.text} <span className="chip small">{d.source}</span>
          </p>
        ))
      )}
      {facts.length > 0 && (
        <dl className="cat-facts">
          {facts.map(([k, v]) => (
            <div key={k}>
              <dt>{k.replaceAll("_", " ")}</dt>
              <dd>{typeof v === "string" ? v : JSON.stringify(v)}</dd>
            </div>
          ))}
        </dl>
      )}
      {(p.asset.also ?? []).length > 0 && (
        <p className="muted">
          {p.asset.also?.length} other object(s) claim the same name; they are kept on this page, not dropped.
        </p>
      )}
    </section>
  );
}

function Quality({ p }: { p: AssetPage }) {
  const q = p.quality;
  if (!q) return null;
  const s = q.score;
  const bars = trendShares(q.trend);
  return (
    <section className="card" aria-label="quality">
      <h2 className="card-label">
        Quality <span className={qualityChip(s.state === "unverified" ? "unverified" : s.band)}>{scoreWords(s)}</span>
      </h2>
      <p className="muted">
        {s.passed} of {s.rules} rules passed on the last run{s.failed > 0 && `, ${s.failed} failed`}
        {s.not_run > 0 && `, ${s.not_run} not run`}. Good at {pct(q.thresholds.good)}, warning at{" "}
        {pct(q.thresholds.warning)}.
        {s.state === "unverified" && " A reconciliation failed or its planted control did not fire: the number is not a grade."}
      </p>
      {bars.length > 0 && (
        <div className="cat-trend" role="img" aria-label={`last ${bars.length} runs: ${bars.map(pct).join(", ")}`}>
          {bars.map((b, i) => (
            <span key={i} className={b === 1 ? "ok" : "warn"} style={{ height: `${Math.max(8, b * 100)}%` }} />
          ))}
        </div>
      )}
      <div className="table-scroll">
        <table className="lm-table">
          <thead>
            <tr>
              <th>result</th>
              <th>check</th>
              <th>on</th>
              <th>severity</th>
              <th>failing</th>
              <th>how it is known</th>
            </tr>
          </thead>
          <tbody>
            {q.rules.map(({ rule, result }) => (
              <tr key={rule.id}>
                <td>
                  <span className={result.outcome === "pass" ? "chip ok" : result.outcome === "fail" ? "chip bad" : "chip"}>
                    {result.outcome.replace("_", " ")}
                  </span>
                </td>
                <td>{rule.check.replaceAll("_", " ")}</td>
                <td>{rule.asset.slice(p.asset.qualified_name.length + 1) || "the table"}</td>
                <td>{rule.severity}</td>
                <td>{result.failing ?? ""}</td>
                <td className="muted">{result.basis}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** Columns shown before "show all": a wide table's list would push everything else off the page. */
export const FIRST_COLUMNS = 30;

function Columns({ p }: { p: AssetPage }) {
  const labels = labelsByColumn(p.asset.qualified_name, p.labels);
  const [all, setAll] = useState(false);
  const columns = p.columns ?? [];
  const shown = all ? columns : columns.slice(0, FIRST_COLUMNS);
  return (
    <section className="card" aria-label="columns">
      <h2 className="card-label">Columns ({columns.length})</h2>
      <div className="table-scroll">
        <table className="lm-table">
          <thead>
            <tr>
              <th>column</th>
              <th>type</th>
              <th>description</th>
              <th>labels</th>
              <th>review</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((c) => (
              <tr key={c.name}>
                <td>{c.name}</td>
                <td className="muted">{c.data_type ?? ""}</td>
                <td>{c.description ?? ""}</td>
                <td>
                  {(labels.get(c.name) ?? []).map((l) => (
                    <LabelChip key={l.label} l={l} />
                  ))}
                </td>
                <td className="muted">{(c.review ?? []).map((r) => `${r.subject}: ${r.decision ? "decided" : "undecided"}`).join("; ")}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {columns.length > shown.length && (
        <button type="button" className="btn" onClick={() => setAll(true)}>
          Show all {columns.length} columns
        </button>
      )}
    </section>
  );
}

function LabelChip({ l }: { l: Placed }) {
  const how = l.origin === "own" ? l.basis.replaceAll("_", " ") : `propagated from ${l.path[0] ?? "upstream"}`;
  return (
    <span className={l.state === "downgraded" ? "chip small" : "chip small warn"} title={`${l.level}, ${l.state}; ${how}`}>
      {l.label.replaceAll("_", " ")}
      {l.state === "downgraded" ? " (taken off)" : l.state === "confirmed" ? " ✓" : ""}
    </span>
  );
}

function Lineage({ workspace, p }: { workspace: string; p: AssetPage }) {
  const l = p.lineage;
  const list = (title: string, items: Neighbour[], total: number) => (
    <div>
      <h3 className="card-label">
        {title} ({total})
      </h3>
      {items.length === 0 ? (
        <p className="muted">none recorded</p>
      ) : (
        <ul className="sem-items">
          {items.map((n) => (
            <li key={`${n.via}:${n.name}`} className="sem-item">
              {n.asset ? <Link to={assetHref(workspace, n.asset)}>{n.name}</Link> : <span>{n.name}</span>}{" "}
              <span className="muted">
                {n.kind} · {n.via.replaceAll("_", " ")}
              </span>
            </li>
          ))}
          {total > items.length && <li className="muted">… {total - items.length} more</li>}
        </ul>
      )}
    </div>
  );
  return (
    <section className="card" aria-label="lineage">
      <h2 className="card-label">Where it comes from and goes</h2>
      {p.asset.type !== "system" && (
        <p>
          <Link to={lineageHref(workspace, p.asset.qualified_name)}>Follow its lineage</Link>
          {(p.columns ?? []).length > 0 && (
            <>
              {" · "}
              <Link to={lineageHref(workspace, p.asset.qualified_name, { level: "column" })}>column by column</Link>
            </>
          )}
        </p>
      )}
      <div className="cat-cols">
        {list("Upstream", l.upstream, l.upstream_total)}
        {list("Downstream", l.downstream, l.downstream_total)}
        {l.references_total > 0 && list("References", l.references, l.references_total)}
      </div>
      {(p.elsewhere ?? []).length > 0 && (
        <>
          <h3 className="card-label">The same table elsewhere (by name, unconfirmed)</h3>
          <ul className="sem-items">
            {p.elsewhere?.map((n) => (
              <li key={n.name} className="sem-item">
                {n.asset ? <Link to={assetHref(workspace, n.asset)}>{n.name}</Link> : n.name}{" "}
                <span className="muted">{n.via.replaceAll("_", " ")}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function Governance({ workspace, p }: { workspace: string; p: AssetPage }) {
  return (
    <section className="card" aria-label="governance">
      <h2 className="card-label">Owner, terms and labels</h2>
      {p.domain ? (
        <p>
          Domain <strong>{p.domain.name}</strong> ({p.domain.state}, by rule <code>{p.domain.rule}</code>):{" "}
          {p.domain.owners.length > 0 ? `owned by ${p.domain.owners.join(", ")}` : "no owner yet"}
          {p.domain.stewards.length > 0 && `, stewarded by ${p.domain.stewards.join(", ")}`}.
          {(p.domain.also_matched ?? []).length > 0 && ` Also matched: ${p.domain.also_matched?.join(", ")}.`}
        </p>
      ) : (
        <p className="muted">No governance domain takes this asset, so it has no owner yet.</p>
      )}
      {p.terms.length === 0 ? (
        <p className="muted">No glossary term is linked to it.</p>
      ) : (
        <ul className="sem-items">
          {p.terms.map((t) => (
            <li key={t.term} className="sem-item">
              <Link to={termHref(workspace, t.term)}>
                <strong>{t.term}</strong>
              </Link>{" "}
              <span className={statusChip(t.status)}>{t.status}</span> {t.definition}
            </li>
          ))}
        </ul>
      )}
      {p.labels.length === 0 ? (
        <p className="muted">No sensitivity label.</p>
      ) : (
        <div className="table-scroll">
          <table className="lm-table">
            <thead>
              <tr>
                <th>column</th>
                <th>label</th>
                <th>level</th>
                <th>state</th>
                <th>how</th>
              </tr>
            </thead>
            <tbody>
              {p.labels.map((l) => (
                <tr key={`${l.node}:${l.label}`}>
                  <td>{l.node.slice(p.asset.qualified_name.length + 1) || l.node}</td>
                  <td>{l.label.replaceAll("_", " ")}</td>
                  <td>{l.level}</td>
                  <td>{l.state}</td>
                  <td className="muted">{l.origin === "own" ? l.basis.replaceAll("_", " ") : `from ${l.path.join(" → ")}`}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

function Review({ p }: { p: AssetPage }) {
  return (
    <section className="card" aria-label="review and sign-off">
      <h2 className="card-label">Review and sign-off</h2>
      {p.approvals.length === 0 ? (
        <p className="muted">No review subject covers this asset.</p>
      ) : (
        <ul className="sem-items">
          {p.approvals.map((s) => (
            <li key={s.subject} className="sem-item">
              {s.subject}{" "}
              <span className={s.state === "valid" ? "chip ok" : s.state === "stale" ? "chip warn" : "chip"}>
                {s.state === "none" ? "not signed" : s.state}
              </span>{" "}
              <span className="muted">
                {s.signed_by ? `signed by ${s.signed_by}${s.signed_at ? ` at ${s.signed_at}` : ""} · ` : ""}
                {s.decided} of {s.items} item(s) decided
              </span>
            </li>
          ))}
        </ul>
      )}
      {p.review.length > 0 && (
        <p className="muted">
          {p.review.length} review item(s) about it, {p.review.filter((r) => r.decision).length} decided. Decisions are
          made on the Review page.
        </p>
      )}
      <p className="muted">{p.evidence.length} evidence record(s); open them with Evidence.</p>
    </section>
  );
}
