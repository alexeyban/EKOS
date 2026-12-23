// RFC 0318 §2–3 (console P6.14) — quality: every bronze, silver and gold table with its score, worst first, and
// the roll-up per domain. A score is computed from the last results of the checks the pipeline runs, never
// asserted; unverified wins over the number, and a table without a rule has no score. Filters live in the address
// bar. Steward-written rules (the rule editor) are RFC 0318 §2.2's second slice and are said to be missing.

import { useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { assetHref, pct, qualityChip, scoreWords } from "./catalog-shared";
import { type QualityList, bandOf, healthHref } from "./govern-shared";

const STATES = ["scored", "unverified", "no_rules"] as const;
const BANDS = ["good", "warning", "failing"] as const;
const LAYERS = ["bronze", "silver", "gold"] as const;
const FILTERS = ["domain", "state", "band", "layer"] as const;

export function CatalogQuality() {
  const { id = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const f: Record<string, string> = Object.fromEntries(FILTERS.map((k) => [k, params.get(k) ?? ""]));
  const qs = new URLSearchParams(Object.entries(f).filter(([, v]) => v !== "")).toString();
  const q = useQuery({
    queryKey: ["catalog-quality", id, qs],
    queryFn: () => api<QualityList>(`/workspaces/${id}/catalog/quality?${qs}${qs ? "&" : ""}limit=500`),
    enabled: id !== "",
  });
  const set = (k: string, v: string) => {
    const next = new URLSearchParams(params);
    if (v) next.set(k, v);
    else next.delete(k);
    setParams(next);
  };
  const pick = (k: string, options: readonly string[], every: string) => (
    <select aria-label={k} value={f[k]} onChange={(e) => set(k, e.target.value)}>
      <option value="">{every}</option>
      {options.map((o) => (
        <option key={o} value={o}>
          {o.replaceAll("_", " ")}
        </option>
      ))}
    </select>
  );
  return (
    <div className="sem-page">
      <PageHead
        title="Quality"
        sub="How good each table is, from the last results of the checks the pipeline runs. A table without a rule has no score, never 100 %."
      />
      <p>
        <Link to={`/w/${id}/catalog`}>← catalog</Link> · <Link to={healthHref(id)}>estate health</Link>
      </p>
      <div className="sem-views x-filters" role="group" aria-label="quality filters">
        {pick("state", STATES, "every state")}
        {pick("band", BANDS, "any band")}
        {pick("layer", LAYERS, "every layer")}
        {q.data && pick("domain", ["unassigned", ...q.data.domains.map((d) => d.domain).filter((d) => d !== "(unassigned)")], "every domain")}
      </div>
      <Body workspace={id} q={q} />
      <section className="card" aria-label="not built yet">
        <h2 className="card-label">Not built yet</h2>
        <ul className="muted">
          <li>
            Rules a steward writes (pattern, range, freshness, a query) and their owner's approval: the rule editor
            comes with them (RFC 0318 §2.2, second slice). Today every rule is a test or reconciliation the pipeline
            already runs.
          </li>
          <li>Thresholds per domain and for critical data elements; alerts when a band changes.</li>
        </ul>
      </section>
    </div>
  );
}

function Body({ workspace, q }: { workspace: string; q: ReturnType<typeof useQuery<QualityList>> }) {
  if (q.isPending) return <Skeleton rows={8} label="loading quality" />;
  if (q.isError) return <ErrorNote error={q.error} what="quality" />;
  const d = q.data;
  if (d.rules === 0) {
    return (
      <Empty title="No quality rule yet" icon="search">
        Rules are the tests and reconciliations a lakehouse pipeline runs. Generate and run the pipeline, then come
        back.
      </Empty>
    );
  }
  return (
    <>
      <p className="muted">
        {d.rules.toLocaleString()} rules · {d.tables_without_rules.toLocaleString()} table(s) without a rule · bands:
        good from {pct(d.thresholds.good)}, warning from {pct(d.thresholds.warning)}
      </p>
      <section className="card" aria-label="per domain">
        <h2 className="card-label">Per domain</h2>
        <table className="lm-table">
          <thead>
            <tr>
              <th>domain</th>
              <th>score</th>
              <th>rules</th>
              <th>passed</th>
              <th>failed</th>
              <th>not run</th>
            </tr>
          </thead>
          <tbody>
            {d.domains.map((x) => (
              <tr key={x.domain}>
                <td>{x.domain}</td>
                <td>
                  <span className={qualityChip(bandOf(x))}>{scoreWords(x)}</span>
                </td>
                <td>{x.rules}</td>
                <td>{x.passed}</td>
                <td>{x.failed}</td>
                <td>{x.not_run}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <section className="card" aria-label="tables">
        <h2 className="card-label">
          Tables, worst first ({d.total.toLocaleString()}
          {d.assets.length < d.total && `, first ${d.assets.length}`})
        </h2>
        {d.assets.length === 0 ? (
          <p className="muted">No table matches these filters.</p>
        ) : (
          <ul className="sem-items">
            {d.assets.map((a) => (
              <li key={a.asset} className="sem-item">
                <Link to={assetHref(workspace, a.asset)}>{a.asset}</Link> <span className="muted">· {a.layer}</span>{" "}
                <span className={qualityChip(bandOf(a.score))}>{scoreWords(a.score)}</span>
                {a.score.rules > 0 && (
                  <span className="muted">
                    {" "}
                    {a.score.passed} of {a.score.rules} passed
                    {a.score.failed > 0 && `, ${a.score.failed} failed`}
                    {a.score.not_run > 0 && `, ${a.score.not_run} not run`}
                  </span>
                )}
                {a.score.worst.slice(0, 2).map((w) => (
                  <div key={`${w.check}:${w.asset}`} className="muted">
                    {w.result.outcome.replaceAll("_", " ")}: {w.check} on {w.asset} — {w.result.basis}
                  </div>
                ))}
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
