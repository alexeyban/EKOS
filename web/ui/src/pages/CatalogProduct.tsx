// RFC 0318 §4 (console P6.14) — data products: the list, and a product's page — what it is with its terms'
// definitions, its contents, its quality, what it reads, its approvals (the mart specification's, bound to its
// digest, and the product's publication), freshness as observed, how to get access and its versions. An operator
// writes the draft or a new version; publishing is the product owner's, a person's (review role, never a token).

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { dashboardPath, useBiStatus, useConsoleLinks } from "./Bi";
import { Link, useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { api, apiPost } from "../api/client";
import { Empty, ErrorNote, PageHead, Skeleton } from "../ui";
import { type Me, mayOperate, mayReview } from "../WorkspaceShell";
import { assetHref, qualityChip, scoreWords } from "./catalog-shared";
import { ReviewerField } from "./decide-kit";
import { splitList, termHref } from "./glossary-shared";
import { type ProductPage, type ProductRow, bandOf, productHref } from "./govern-shared";
import { loadReviewer, saveReviewer } from "./semantics-shared";

export function CatalogProducts() {
  const { id = "" } = useParams();
  const q = useQuery({
    queryKey: ["catalog-products", id],
    queryFn: () => api<{ total: number; products: ProductRow[] }>(`/workspaces/${id}/catalog/products`),
    enabled: id !== "",
  });
  return (
    <div className="sem-page">
      <PageHead
        title="Data products"
        sub="Gold marts packaged for people to use: purpose, owner, terms, contents, quality and how to get access. A product is drafted from a mart whose specification was approved."
      />
      <p>
        <Link to={`/w/${id}/catalog`}>← catalog</Link>
      </p>
      {q.isPending && <Skeleton rows={4} label="loading products" />}
      {q.isError && <ErrorNote error={q.error} what="data products" />}
      {q.data && q.data.products.length === 0 && (
        <Empty title="No data product yet" icon="search">
          A product is drafted from a gold mart whose specification a person approved (<code>lakehouse mart approve</code>).
          No mart has an approved specification here.
        </Empty>
      )}
      {q.data && q.data.products.length > 0 && (
        <ul className="sem-items">
          {q.data.products.map((p) => (
            <li key={p.name} className="sem-item">
              <Link to={productHref(id, p.name)}>{p.name}</Link> <span className="chip small">{p.status}</span>{" "}
              <span className={qualityChip(bandOf(p.quality))}>{scoreWords(p.quality)}</span>
              <div className="muted">
                {p.purpose.split("\n")[0] || "no purpose stated"} · {p.owner ? `owned by ${p.owner}` : "no owner"}
                {p.domain && ` · ${p.domain}`}
              </div>
              {p.missing_for_publication.length > 0 && (
                <div className="muted">To publish it needs: {p.missing_for_publication.join(", ")}.</div>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function CatalogProduct() {
  const { id = "" } = useParams();
  const me = useOutletContext<Me>();
  const [params] = useSearchParams();
  const name = params.get("name") ?? "";
  const q = useQuery({
    queryKey: ["catalog-product", id, name],
    queryFn: () => api<ProductPage>(`/workspaces/${id}/catalog/product?${new URLSearchParams({ name })}`),
    enabled: id !== "" && name !== "",
  });
  return (
    <div className="sem-page">
      <PageHead title={name || "Data product"} sub="A data product: what it is, what it holds, how good it is and who approved it." />
      <p>
        <Link to={`/w/${id}/catalog/products`}>← data products</Link>
      </p>
      {q.isPending && <Skeleton rows={6} label="loading the product" />}
      {q.isError && <ErrorNote error={q.error} what="data product" />}
      {q.data && <Page workspace={id} me={me} p={q.data} />}
    </div>
  );
}

function Page({ workspace, me, p }: { workspace: string; me: Me; p: ProductPage }) {
  const pr = p.product;
  return (
    <>
      <section className="card" aria-label="what it is">
        <h2 className="card-label">What it is</h2>
        <p>
          <span className="chip small">{p.status}</span>{" "}
          <span className={qualityChip(bandOf(p.quality))}>{scoreWords(p.quality)}</span>
        </p>
        <p className="pre-line">{pr.purpose || "No purpose stated yet."}</p>
        <dl className="cat-facts">
          <div>
            <dt>owner</dt>
            <dd>{pr.owner ?? "none yet"}</dd>
          </div>
          <div>
            <dt>domain</dt>
            <dd>{pr.domain ?? "none"}</dd>
          </div>
          <div>
            <dt>access</dt>
            <dd>{pr.access || "not stated by the owner yet"}</dd>
          </div>
        </dl>
        {p.missing_for_publication.length > 0 && (
          <p className="muted">To publish it needs: {p.missing_for_publication.join(", ")}.</p>
        )}
      </section>
      <section className="card" aria-label="terms">
        <h2 className="card-label">Terms ({p.terms.length})</h2>
        {p.terms.length === 0 ? (
          <p className="muted">No glossary term linked yet.</p>
        ) : (
          <ul className="sem-items">
            {p.terms.map((t) => (
              <li key={t.term} className="sem-item">
                <Link to={termHref(workspace, t.term)}>{t.term}</Link>{" "}
                {t.status && <span className="chip small">{t.status}</span>}
                <div className="muted">{t.definition ?? "not in the glossary"}</div>
              </li>
            ))}
          </ul>
        )}
      </section>
      <section className="card" aria-label="contents">
        <h2 className="card-label">Contents</h2>
        <ul className="sem-items">
          {pr.tables.map((t) => (
            <li key={t} className="sem-item">
              <Link to={assetHref(workspace, t)}>{t}</Link>
            </li>
          ))}
        </ul>
        {pr.contents.length > 0 && (
          <table className="lm-table">
            <thead>
              <tr>
                <th>column</th>
                <th>role</th>
              </tr>
            </thead>
            <tbody>
              {pr.contents.map((c) => (
                <tr key={c.asset}>
                  <td>{c.asset}</td>
                  <td>{c.role}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {pr.reads.length > 0 && <p className="muted">Reads: {pr.reads.join(", ")}.</p>}
      </section>
      <section className="card" aria-label="quality and freshness">
        <h2 className="card-label">Quality and freshness</h2>
        <p>
          {p.quality.passed} of {p.quality.rules} rule(s) passed
          {p.quality.failed > 0 && `, ${p.quality.failed} failed`}
          {p.quality.not_run > 0 && `, ${p.quality.not_run} not run`}.
        </p>
        <ul className="sem-items">
          {p.service_levels.freshness_observed.map((f) => (
            <li key={f.table} className="sem-item">
              {f.table}: {f.last_run ? `last gold run ${f.last_run} (${f.status ?? "?"})` : "no gold run observed"}
            </li>
          ))}
        </ul>
        <p className="muted">{p.service_levels.note}</p>
      </section>
      <Approvals p={p} />
      {mayOperate(me) && !me.read_only && <Edit workspace={workspace} me={me} p={pr} />}
      <Publish workspace={workspace} me={me} p={p} />
      <Dashboards workspace={workspace} p={p} />
      {p.history.length > 0 && (
        <section className="card" aria-label="versions">
          <h2 className="card-label">Versions</h2>
          <ul className="sem-items">
            {p.history.map((h) => (
              <li key={h.at} className="sem-item">
                {h.at} · {h.status} · by {h.by}
                {h.published_by && ` · published by ${h.published_by}`}
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

function Approvals({ p }: { p: ProductPage }) {
  const s = p.product.spec;
  const pub = p.product.publication;
  return (
    <section className="card" aria-label="approvals">
      <h2 className="card-label">Approvals</h2>
      {s ? (
        <p>
          Specification <code>{s.path}</code> approved by {s.approved_by} on {s.approved_at}, digest{" "}
          <code>{s.digest.slice(0, 12)}</code>.{" "}
          {s.merged_by ? `Model merged by ${s.merged_by}${s.merged_at ? ` on ${s.merged_at}` : ""}; ` : "Model not merged yet; "}
          {s.model_matches_spec
            ? "it was built from this approved specification."
            : "it was not built from this approved specification."}
        </p>
      ) : (
        <p className="muted">No approved specification recorded.</p>
      )}
      {pub ? (
        <p>
          Published by {pub.by} on {pub.at}, digest <code>{pub.digest.slice(0, 12)}</code>
          {p.status === "changed" && "; edited since, so it reads changed until its owner publishes again"}.
        </p>
      ) : (
        <p className="muted">Not published.</p>
      )}
    </section>
  );
}

function Edit({ workspace, me, p }: { workspace: string; me: Me; p: ProductPage["product"] }) {
  const qc = useQueryClient();
  const [f, setF] = useState({
    purpose: p.purpose,
    owner: p.owner ?? "",
    domain: p.domain ?? "",
    access: p.access,
    terms: "",
  });
  const [reviewer, setReviewer] = useState(loadReviewer());
  const save = useMutation({
    mutationFn: () =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/product`, {
        name: p.name,
        // Only what changed: an unchanged value is not sent, so it is not written as a new value.
        purpose: f.purpose !== p.purpose ? f.purpose : null,
        owner: f.owner !== (p.owner ?? "") ? f.owner : null,
        domain: f.domain !== (p.domain ?? "") ? f.domain : null,
        access: f.access !== p.access ? f.access : null,
        terms: splitList(f.terms),
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      void qc.invalidateQueries({ queryKey: ["catalog-product"] });
      void qc.invalidateQueries({ queryKey: ["catalog-products"] });
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate();
  };
  const field = (k: keyof typeof f, label: string, long = false) => (
    <label>
      <span>{label}</span>
      {long ? (
        <textarea value={f[k]} maxLength={2000} rows={3} onChange={(e) => setF({ ...f, [k]: e.target.value })} />
      ) : (
        <input value={f[k]} maxLength={200} onChange={(e) => setF({ ...f, [k]: e.target.value })} />
      )}
    </label>
  );
  return (
    <section className="card" aria-label="edit">
      <h2 className="card-label">Edit</h2>
      <p className="muted">
        Saving writes a new version. An edit of a published product leaves it changed until its owner publishes again.
      </p>
      <form className="gl-form" onSubmit={submit}>
        {field("purpose", "purpose", true)}
        {field("owner", "owner (an identity)")}
        {field("domain", "domain")}
        {field("access", "how to get access", true)}
        {field("terms", "add terms, one <domain>/<name> per line (terms are added, never taken off here)", true)}
        {me.mode !== "oidc" && <ReviewerField ariaLabel="who edits" value={reviewer} onChange={setReviewer} />}
        <button type="submit" className="btn primary" disabled={save.isPending || (me.mode !== "oidc" && !reviewer.trim())}>
          Save a new version
        </button>
      </form>
      {save.isError && <ErrorNote error={save.error} />}
      {save.isSuccess && <p className="ok-line">Saved as {save.data.by}.</p>}
    </section>
  );
}

function Publish({ workspace, me, p }: { workspace: string; me: Me; p: ProductPage }) {
  const qc = useQueryClient();
  const [reviewer, setReviewer] = useState(loadReviewer());
  const publish = useMutation({
    mutationFn: () =>
      apiPost<{ by: string }>(`/workspaces/${workspace}/catalog/product/publish`, {
        name: p.product.name,
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      void qc.invalidateQueries({ queryKey: ["catalog-product"] });
      void qc.invalidateQueries({ queryKey: ["catalog-products"] });
      void qc.invalidateQueries({ queryKey: ["catalog-home"] });
    },
  });
  const can = mayReview(me) && !me.read_only;
  return (
    <section className="card" aria-label="publication">
      <h2 className="card-label">Publication</h2>
      <p>
        {p.product.owner
          ? `Only ${p.product.owner} may publish it; anyone else is refused.`
          : "Nobody may publish it yet: it has no owner. An edit names one."}
      </p>
      {p.status === "proposal" && (
        <p className="muted">This is a proposal from the approved specification: save it once (Edit) before publishing.</p>
      )}
      {!can && <p className="muted">Publishing needs the review role, and is a person's: an API token never publishes.</p>}
      {can && (
        <>
          {me.mode !== "oidc" && (
            <>
              <p className="muted">
                Nobody is signed in here, so publishing is recorded as {me.mode}:&lt;name&gt;; it is accepted only when
                the owner is named that way.
              </p>
              <ReviewerField ariaLabel="publisher" value={reviewer} onChange={setReviewer} />
            </>
          )}
          <div className="dk-actions">
            <button
              type="button"
              disabled={
                publish.isPending ||
                p.status === "published" ||
                p.missing_for_publication.length > 0 ||
                (me.mode !== "oidc" && !reviewer.trim())
              }
              onClick={() => publish.mutate()}
            >
              Publish as it is now
            </button>
          </div>
          {publish.isError && <ErrorNote error={publish.error} />}
          {publish.isSuccess && <p className="ok-line">Published as {publish.data.by}.</p>}
        </>
      )}
    </section>
  );
}

/** RFC 0320 §4.2 (P7.16): the dashboards that read the product's tables (the catalog's BI assets), each
 * linked to the BI page; the first shown in place when this install has Superset behind the console. */
function Dashboards({ workspace, p }: { workspace: string; p: ProductPage }) {
  const bi = useBiStatus();
  const frameRef = useConsoleLinks();
  const ds = p.dashboards ?? [];
  if (ds.length === 0) return null;
  const first = ds.find((d) => d.bi_id !== null && d.bi_id !== undefined);
  return (
    <section className="card" aria-label="dashboards">
      <h2 className="card-label">Dashboards ({ds.length})</h2>
      <ul>
        {ds.map((d) => (
          <li key={d.qualified_name}>
            {bi.data?.enabled && d.bi_id != null ? (
              <Link to={`/w/${workspace}/bi?path=${encodeURIComponent(dashboardPath(d.bi_id))}`}>{d.name}</Link>
            ) : (
              d.name
            )}{" "}
            <span className="muted small">{d.charts.join(", ")}</span>
          </li>
        ))}
      </ul>
      {bi.data?.enabled && first?.bi_id != null && (
        <iframe className="bi-embed" title={`dashboard ${first.name}`} src={dashboardPath(first.bi_id, true)} ref={frameRef} />
      )}
    </section>
  );
}
