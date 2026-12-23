// RFC 0315–0318 (console P6.11) — the governance catalog's home: one search over assets, glossary terms and data
// products, and what the catalog holds — domains, quality, products, labels. Everything here is read from
// `ekos govern home|search --json`; nothing is decided on this page. The search lives in the address bar, so a
// search can be linked to.

import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { Link, useParams, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import {
  type Home,
  LAYERS,
  QUALITY,
  type SearchItem,
  type SearchResult,
  TYPES,
  assetHref,
  qualityChip,
  resultHref,
  scoreWords,
  searchQuery,
} from "./catalog-shared";
import { productHref } from "./govern-shared";

const FILTERS = ["q", "type", "layer", "quality", "domain", "label", "owner"] as const;

export function Catalog() {
  const { id = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const current: Record<string, string> = Object.fromEntries(FILTERS.map((k) => [k, params.get(k) ?? ""]));
  const searching = FILTERS.some((k) => current[k] !== "");
  const home = useQuery({
    queryKey: ["catalog-home", id],
    queryFn: () => api<Home>(`/workspaces/${id}/catalog`),
    enabled: id !== "",
  });
  const qs = searchQuery(current);
  const results = useQuery({
    queryKey: ["catalog-search", id, qs],
    queryFn: () => api<SearchResult>(`/workspaces/${id}/catalog/search?${qs}&limit=100`),
    enabled: id !== "" && searching,
  });

  return (
    <div className="sem-page">
      <PageHead
        title="Catalog"
        sub="Every data asset, glossary term and data product, with where it comes from, who owns it, how good it is and who approved it."
      />
      <SearchBar
        initial={current}
        labels={home.data?.labels.per_label.map((l) => l.label) ?? []}
        domains={home.data?.domains.domains.map((d) => d.name) ?? []}
        onSearch={(f) => setParams(new URLSearchParams(searchQuery(f)))}
      />
      {searching ? (
        <Results workspace={id} query={results} onClear={() => setParams(new URLSearchParams())} />
      ) : (
        <Overview workspace={id} home={home} />
      )}
    </div>
  );
}

function SearchBar({
  initial,
  labels,
  domains,
  onSearch,
}: {
  initial: Record<string, string>;
  labels: string[];
  domains: string[];
  onSearch: (f: Record<string, string>) => void;
}) {
  const [f, setF] = useState(initial);
  const set = (k: string, v: string) => setF((x) => ({ ...x, [k]: v }));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onSearch(f);
  };
  const pick = (k: string, label: string, options: readonly string[], every: string) => (
    <select aria-label={label} value={f[k] ?? ""} onChange={(e) => set(k, e.target.value)}>
      <option value="">{every}</option>
      {options.map((o) => (
        <option key={o} value={o}>
          {o.replaceAll("_", " ")}
        </option>
      ))}
    </select>
  );
  return (
    <form className="sem-views x-filters" role="search" aria-label="catalog search" onSubmit={submit}>
      <input
        aria-label="search text"
        placeholder="a table, column, term or product…"
        value={f.q ?? ""}
        onChange={(e) => set("q", e.target.value)}
        maxLength={400}
      />
      {pick("type", "type", TYPES, "every type")}
      {pick("layer", "layer", LAYERS, "every layer")}
      {pick("quality", "quality", QUALITY, "any quality")}
      {labels.length > 0 && pick("label", "label", labels, "any label")}
      {domains.length > 0 && pick("domain", "domain", ["unassigned", ...domains], "any domain")}
      <button type="submit" className="btn primary">
        Search
      </button>
    </form>
  );
}

function Results({
  workspace,
  query,
  onClear,
}: {
  workspace: string;
  query: ReturnType<typeof useQuery<SearchResult>>;
  onClear: () => void;
}) {
  if (query.isPending) return <Skeleton rows={8} label="searching the catalog" />;
  if (query.isError) return <ErrorNote error={query.error} what="catalog search" />;
  const { total, items, current_compile } = query.data;
  return (
    <section className="card" aria-label="results">
      <p className="muted">
        {total} result(s){items.length < total && `, first ${items.length}`} ·{" "}
        <button type="button" className="btn link" onClick={onClear}>
          back to the catalog
        </button>
      </p>
      {!current_compile && (
        <p className="muted">No compiled model was found: objects from earlier compiles may be listed.</p>
      )}
      {items.length === 0 ? (
        <Empty title="Nothing found" icon="search">
          Try fewer filters, another word, or the name of a column. Names in another language are found through a
          glossary term's synonyms.
        </Empty>
      ) : (
        <ul className="sem-items">
          {items.map((it) => (
            <ResultRow key={`${it.type}:${it.qualified_name ?? it.key}`} workspace={workspace} item={it} />
          ))}
        </ul>
      )}
    </section>
  );
}

function ResultRow({ workspace, item }: { workspace: string; item: SearchItem }) {
  const href = resultHref(workspace, item);
  const name = item.qualified_name ?? item.key ?? item.name;
  return (
    <li className="sem-item">
      <span className="chip small">{item.type}</span>{" "}
      {href ? <Link to={href}>{name}</Link> : <span>{name}</span>}
      {item.layer && <span className="muted"> · {item.layer}</span>}
      {item.domain && <span className="muted"> · {item.domain}</span>}
      {item.state && <span className="chip small"> {item.state}</span>}
      {item.quality && <span className={qualityChip(item.quality)}>{item.quality}</span>}
      {(item.labels ?? []).map((l) => (
        <span key={l} className="chip small warn">
          {l.replaceAll("_", " ")}
        </span>
      ))}
    </li>
  );
}

function Overview({ workspace, home }: { workspace: string; home: ReturnType<typeof useQuery<Home>> }) {
  if (home.isPending) return <Skeleton tiles={4} label="loading the catalog" />;
  if (home.isError) {
    return (
      <>
        <ErrorNote error={home.error} what="catalog" />
        <Empty title="No catalog yet" icon="search">
          The catalog is built from the compiled ledger. Run the pipeline (<code>ekos build</code> to{" "}
          <code>ekos commit</code>), then come back.
        </Empty>
      </>
    );
  }
  const h = home.data;
  const search = (f: Record<string, string>) => `/w/${workspace}/catalog?${searchQuery(f)}`;
  return (
    <>
      <section className="tiles" aria-label="what the catalog holds">
        <Tile label="assets" value={h.assets.total} />
        <Tile label="tables" value={h.assets.by_type.table ?? 0} to={search({ type: "table" })} />
        <Tile label="columns" value={h.assets.by_type.column ?? 0} />
        <Tile label="quality rules" value={h.quality.rules} to={`/w/${workspace}/catalog/quality`} />
        <Tile label="products" value={h.products.length} to={`/w/${workspace}/catalog/products`} />
        <Tile label="glossary terms" value={h.terms.total} to={`/w/${workspace}/catalog/glossary`} />
      </section>
      {!h.current_compile && (
        <p className="muted">No compiled model was found: objects from earlier compiles may be listed.</p>
      )}
      <p>
        <Link to={`/w/${workspace}/catalog/health`}>Estate health</Link>: what is still unowned, undescribed,
        unchecked or undecided, per domain, with what clears each item. Access:{" "}
        <Link to={`/w/${workspace}/catalog/policies`}>policies</Link>,{" "}
        <Link to={`/w/${workspace}/catalog/requests`}>requests</Link> and the{" "}
        <Link to={`/w/${workspace}/catalog/audit`}>audit trail</Link>. Lineage other tools reported:{" "}
        <Link to={`/w/${workspace}/catalog/openlineage`}>OpenLineage runs</Link>.
      </p>
      <div className="cat-grid">
        <Domains workspace={workspace} h={h} />
        <Quality workspace={workspace} h={h} />
        <Products workspace={workspace} h={h} />
        <Labels workspace={workspace} h={h} />
      </div>
    </>
  );
}

function Domains({ workspace, h }: { workspace: string; h: Home }) {
  const ds = h.domains.domains;
  return (
    <section className="card" aria-label="domains">
      <h2 className="card-label">Domains</h2>
      {ds.length === 0 ? (
        <p className="muted">
          No governance domain yet: every asset is unassigned. An admin proposes them with{" "}
          <code>ekos govern domain suggest</code> and an owner confirms them.
        </p>
      ) : (
        <ul className="sem-items">
          {ds.map((d) => (
            <li key={d.name} className="sem-item">
              <Link to={`/w/${workspace}/catalog?${searchQuery({ domain: d.name })}`}>{d.name}</Link>{" "}
              <span className="chip small">{d.state}</span>{" "}
              <span className="muted">
                {d.assets} asset(s){d.owners.length > 0 ? ` · owned by ${d.owners.join(", ")}` : " · no owner"}
              </span>
            </li>
          ))}
          <li className="sem-item muted">
            <Link to={`/w/${workspace}/catalog?${searchQuery({ domain: "unassigned" })}`}>unassigned</Link>:{" "}
            {h.domains.unassigned} asset(s)
          </li>
        </ul>
      )}
    </section>
  );
}

function Quality({ workspace, h }: { workspace: string; h: Home }) {
  const q = h.quality;
  return (
    <section className="card" aria-label="quality">
      <h2 className="card-label">Quality</h2>
      {q.rules === 0 ? (
        <p className="muted">
          No quality rule yet: rules are the tests and reconciliations a lakehouse pipeline runs. A table without
          rules has no score, never 100 %.
        </p>
      ) : (
        <>
          <ul className="sem-items">
            {q.domains.map((d) => (
              <li key={d.domain} className="sem-item">
                {d.domain} <span className={qualityChip(d.state === "unverified" ? "unverified" : d.band)}>{scoreWords(d)}</span>{" "}
                <span className="muted">
                  {d.passed} of {d.rules} rules passed{d.failed > 0 && `, ${d.failed} failed`}
                  {d.not_run > 0 && `, ${d.not_run} not run`}
                </span>
              </li>
            ))}
          </ul>
          {(q.worst ?? []).length > 0 && <h3 className="card-label">Lowest scores</h3>}
          <ul className="sem-items">
            {(q.worst ?? []).map((w) => (
              <li key={w.asset} className="sem-item">
                <Link to={assetHref(workspace, w.asset)}>{w.asset}</Link>{" "}
                <span className={qualityChip(w.score.state === "unverified" ? "unverified" : w.score.band)}>
                  {scoreWords(w.score)}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function Products({ workspace, h }: { workspace: string; h: Home }) {
  return (
    <section className="card" aria-label="data products">
      <h2 className="card-label">Data products</h2>
      {h.products.length === 0 ? (
        <p className="muted">
          No data product yet: a product is drafted from a gold mart whose specification was approved.
        </p>
      ) : (
        <ul className="sem-items">
          {h.products.map((p) => (
            <li key={p.name} className="sem-item">
              <Link to={productHref(workspace, p.name)}>{p.name}</Link> <span className="chip small">{p.status}</span>{" "}
              <span className={qualityChip(p.quality.state === "unverified" ? "unverified" : p.quality.band)}>
                {scoreWords(p.quality)}
              </span>
              <div className="muted">{p.purpose.split("\n")[0]}</div>
              {p.missing_for_publication.length > 0 && (
                <div className="muted">To publish it needs: {p.missing_for_publication.join(", ")}.</div>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Labels({ workspace, h }: { workspace: string; h: Home }) {
  const l = h.labels;
  return (
    <section className="card" aria-label="sensitivity labels">
      <h2 className="card-label">Sensitivity labels</h2>
      {!l.review_state && (
        <p className="muted">No review state yet: labels come from the review's personal-data items.</p>
      )}
      {l.per_label.length === 0 ? (
        <p className="muted">No labelled column.</p>
      ) : (
        <table className="lm-table">
          <thead>
            <tr>
              <th>label</th>
              <th>own</th>
              <th>propagated</th>
            </tr>
          </thead>
          <tbody>
            {l.per_label.map((x) => (
              <tr key={x.label}>
                <td>
                  <Link to={`/w/${workspace}/catalog?${searchQuery({ label: x.label })}`}>
                    {x.label.replaceAll("_", " ")}
                  </Link>
                </td>
                <td>{x.own}</td>
                <td>{x.propagated}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {l.exceptions > 0 && <p className="muted">{l.exceptions} place(s) where propagation stopped, with the reason.</p>}
    </section>
  );
}

function Tile({ label, value, to }: { label: string; value: number | string; to?: string }) {
  const body = (
    <>
      <div className="tile-value">{typeof value === "number" ? value.toLocaleString() : value}</div>
      <div className="tile-label">{label}</div>
    </>
  );
  return to ? (
    <Link className="tile tile-link" to={to}>
      {body}
    </Link>
  ) : (
    <div className="tile">{body}</div>
  );
}
