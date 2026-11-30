// RFC 0270 — a SPARQL query over the workspace's ledger. The query goes to the console's
// `/sparql` route, which asks the project's MCP server (`ekos_sparql`) with the reader's scope:
// someone who sees part of a workspace queries that part. Read-only by construction on the
// server side; this page only sends text and draws the answer.

import { useState } from "react";
import { useOutletContext, useParams, useSearchParams } from "react-router-dom";
import { ApiError } from "../api/client";
import { ErrorNote, PageHead } from "../ui";
import { type Me, seesAll } from "../WorkspaceShell";
import { rdfExportHref } from "./graph-export";
import {
  EXAMPLES,
  sparqlPageHref,
  sparqlPath,
  toAnswer,
  type Answer,
  type ResultDocument,
} from "./sparql-shared";

const MAX_ROWS = 1000;

type Outcome = { answer: Answer; truncated: boolean; seconds: number };

async function ask(workspace: string, query: string, claims: boolean, accept: string): Promise<Response> {
  const res = await fetch(sparqlPath(workspace, { claims, maxRows: MAX_ROWS }), {
    method: "POST",
    credentials: "include",
    headers: { "Content-Type": "application/sparql-query", Accept: accept },
    body: query,
  });
  if (!res.ok) {
    let detail = `${res.status} ${res.statusText}`;
    try {
      const body = (await res.json()) as { detail?: unknown };
      if (typeof body.detail === "string") detail = body.detail;
    } catch {
      /* keep the status line */
    }
    throw new ApiError(res.status, detail);
  }
  return res;
}

async function run(workspace: string, query: string, claims: boolean): Promise<Outcome> {
  const started = performance.now();
  const res = await ask(workspace, query, claims, "application/sparql-results+json");
  const truncated = res.headers.get("X-Ekos-Truncated") === "true";
  const type = res.headers.get("Content-Type") ?? "";
  const answer: Answer = type.includes("json")
    ? toAnswer((await res.json()) as ResultDocument)
    : { kind: "graph", text: await res.text() };
  return { answer, truncated, seconds: (performance.now() - started) / 1000 };
}

function save(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

function AnswerView({ outcome }: { outcome: Outcome }) {
  const { answer } = outcome;
  if (answer.kind === "boolean") {
    return (
      <p className="sq-boolean" data-testid="sparql-boolean">
        {answer.value ? "yes" : "no"}
      </p>
    );
  }
  if (answer.kind === "graph") {
    return (
      <pre className="sq-graph" aria-label="graph answer">
        {answer.text}
      </pre>
    );
  }
  if (answer.rows.length === 0) return <p className="muted">No rows.</p>;
  return (
    <div className="sq-scroll">
      <table className="lm-table x-table" aria-label="query answer">
        <thead>
          <tr>
            {answer.columns.map((c) => (
              <th key={c} scope="col">
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {answer.rows.map((row) => (
            <tr key={row.key}>
              {answer.columns.map((name) => {
                const cell = row.cells[name];
                return (
                  <td key={name} title={cell.iri} className={cell.iri ? "mono" : undefined}>
                    {cell.text}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

type RdfFormat = "nquads" | "trig" | "jsonld" | "turtle";
const RDF_FORMATS: [RdfFormat, string][] = [
  ["nquads", "N-Quads (.nq)"],
  ["trig", "TriG (.trig)"],
  ["jsonld", "JSON-LD (.jsonld)"],
  ["turtle", "Turtle (.ttl), facts only"],
];

/** The whole ledger as a file. Shown to a reader who sees all of the workspace: the file route
 * runs without a read scope and refuses anyone else. */
function RdfDownload({ workspace, claims }: { workspace: string; claims: boolean }) {
  const [format, setFormat] = useState<RdfFormat>("nquads");
  return (
    <section className="card sq-export" aria-label="RDF export">
      <h2 className="card-label">The whole ledger as RDF</h2>
      <p className="muted small">
        For your own triple store (Apache Jena, GraphDB, Stardog, Oxigraph). Evidence is included; what is pending
        review only when the box above is ticked, in its own graph. A very large project is refused here: run{" "}
        <code>ekos export rdf --out</code> on the machine.
      </p>
      <p className="muted small">
        <a href="https://ekos.dev/ns" target="_blank" rel="noreferrer">
          The vocabulary (ekos.dev/ns)
        </a>
      </p>
      <div className="dk-toolbar">
        <select aria-label="RDF format" value={format} onChange={(e) => setFormat(e.target.value as RdfFormat)}>
          {RDF_FORMATS.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
        <a
          className="pill"
          download
          href={rdfExportHref(workspace, format, claims ? "claims,provenance" : "provenance")}
        >
          Download
        </a>
      </div>
    </section>
  );
}

export function Sparql() {
  const { id = "" } = useParams();
  const [params] = useSearchParams();
  const whole = seesAll(useOutletContext<Me | undefined>());
  // A link can carry a query (the object panel's does; "copy link" makes one).
  const [query, setQuery] = useState(() => params.get("query") ?? EXAMPLES[0].query);
  const [claims, setClaims] = useState(() => params.get("claims") === "1");
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [error, setError] = useState<unknown>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      setOutcome(await run(id, query, claims));
    } catch (e) {
      setOutcome(null);
      setError(e);
    } finally {
      setBusy(false);
    }
  };
  const csv = async () => {
    setError(null);
    try {
      const res = await ask(id, query, claims, "text/csv");
      save(`${id}-query.csv`, await res.text(), "text/csv");
    } catch (e) {
      setError(e);
    }
  };
  const rows = outcome?.answer.kind === "rows" ? outcome.answer.rows.length : null;
  const copyLink = async () => {
    const link = new URL(sparqlPageHref(id, query, claims), window.location.origin).toString();
    try {
      await navigator.clipboard.writeText(link);
      setCopied(true);
    } catch {
      // No clipboard (an insecure origin): the address bar gets the link instead.
      window.history.replaceState(null, "", link);
    }
  };

  return (
    <div className="dk-page sq-page">
      <PageHead
        title="SPARQL"
        sub="A SPARQL 1.1 query over this project's knowledge, as the RDF export writes it. Read-only. A plain pattern matches accepted facts; evidence and what is pending review are in their own graphs."
      />
      <div className="dk-toolbar">
        <select
          aria-label="example queries"
          value=""
          onChange={(e) => {
            const example = EXAMPLES[Number(e.target.value)];
            if (!example) return;
            setQuery(example.query);
            if (example.claims) setClaims(true);
          }}
        >
          <option value="">Examples…</option>
          {EXAMPLES.map((example, i) => (
            <option key={example.title} value={i}>
              {example.title}
            </option>
          ))}
        </select>
        <label className="sq-check">
          <input type="checkbox" checked={claims} onChange={(e) => setClaims(e.target.checked)} />
          <span>load what is pending review (the claims graph)</span>
        </label>
      </div>
      <textarea
        className="toml sq-query"
        aria-label="SPARQL query"
        spellCheck={false}
        rows={12}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setCopied(false);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !busy) void submit();
        }}
      />
      <div className="dk-toolbar">
        <button type="button" className="primary" onClick={() => void submit()} disabled={busy || query.trim() === ""}>
          {busy ? "Running…" : "Run"}
        </button>
        <button type="button" onClick={() => void csv()} disabled={busy || rows === null}>
          Download CSV
        </button>
        <button type="button" onClick={() => void copyLink()} title="a link that opens this page with this query">
          {copied ? "Link copied" : "Copy link"}
        </button>
        <span className="muted small">
          Ctrl+Enter runs. Prefixes <code>ekos:</code> <code>ekosr:</code> <code>ekosp:</code> <code>rdfs:</code>{" "}
          <code>prov:</code> need no PREFIX line. The first query after the project changes waits while its data is
          loaded.
        </span>
        {outcome && (
          <span className="dk-count muted small" data-testid="sparql-count">
            {rows !== null ? `${rows} row${rows === 1 ? "" : "s"} · ` : ""}
            {outcome.seconds.toFixed(1)} s
          </span>
        )}
      </div>
      {error !== null && <ErrorNote error={error} what="query" />}
      {outcome?.truncated && (
        <p className="chip warn" role="status">
          The answer was cut at {MAX_ROWS} rows. Add a LIMIT or narrow the query; Download CSV has the same cut.
        </p>
      )}
      {outcome && <AnswerView outcome={outcome} />}
      {whole && <RdfDownload workspace={id} claims={claims} />}
    </div>
  );
}
