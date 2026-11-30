# Devlog 364 — RDF follow-ups: a kept SPARQL store, the console page, the vocabulary online

**Date:** 2026-11-30
**PRs:** none (pushed to `main`; site repository `alexeyban/ekos-webpage` 7280d3c)
**Branch:** main

---

## Summary

The open items of RFC 0270 after its four phases. An iDempiere-scale ledger was measured (5.16
million quads, 881 MB, 2 min 20 s, 3.2 GB), which showed that a SPARQL query rebuilding the
export each time is not usable at that size; so the MCP server now keeps the loaded store and
answers `ekos_sparql` from it (139 s once, then 0.01–0.17 s). The console's SPARQL endpoint
moved onto that tool, which also opened it to readers who see part of a workspace, and the
console got a SPARQL page. The vocabulary is served at `https://ekos.dev/ns`, and the article is
drafted.

---

## The kept store — MCP tool `ekos_sparql`

### Problem / motivation

`ekos sparql` builds the export for every query. On EKOS's own ledger that is 12 s; on
iDempiere it is 2 min 24 s and 3.2 GB, for any query. The console's endpoint ran that command.

### What was built

| Component | What it is |
|---|---|
| `ekos_sparql` (MCP) | `query`, `format`, `include`, `as_of`, `max_rows`, `timeout`; JSON results in `results`, other formats in `text` |
| `StoreCache::sparql` | The engine for (scope, graphs, point in time): built on first use, reused, cleared with the other derived caches when the store changes |
| `sparql::EngineCache` | At most two engines, least recently used out |
| `Engine::MAX_RUNNING`, `SparqlError::Busy` | An engine refuses a new query while four are running |
| `Engine::len` | A count kept from the load |

### Implementation details worth remembering

- **The cache key holds the scope.** `StoreCache::scope_key()` is part of it, as for the Ossie
  model cache: one reader's store is never another's. The leak suite (`read_scope.rs`) now asks
  `ekos_sparql` for every statement in every graph and `ekos_rdf_export` for the whole export
  under each restricted scope.
- **`Store::len()` is a scan.** The tool reported `quads_loaded` from it and every call on the
  iDempiere store took 0.86 s, whatever the query. With the count kept, the same calls take
  0.01 s.
- **Why a limit on running queries.** A query stopped by its time limit is not waited for, and
  its thread ends at its next read of the store (devlog_362). In a process that exits that is
  nothing; in a server it could pile up. The count is taken before the thread starts and given
  back when the thread ends (`Running`'s `Drop`), so a refused query is not counted.
- **The limit is tested by setting the count**, not by making queries hang: whether a stopped
  query's thread is still alive depends on what Oxigraph was doing at that moment, and a test
  written on it failed at once (the "heavy" product had already ended).
- **A build without the engine keeps the tool**, which says it has no engine — the same choice
  as for the command, so the tool lists and the console's policy need no build condition.

### Decisions

- **In the MCP server, not on disk.** The server already is the per-project process that holds
  read caches and knows when the store changed. A file cache would need its own staleness rule.
- **Two engines, not one.** The console page loads claims on request; with one slot a reader
  switching the checkbox would rebuild each time. More than two is more memory than it is worth.

---

## The console: scoped endpoint and a page

- `routes/sparql.py`: `/sparql` calls `ekos_sparql` through `mcp_for_workspace`, so the caller's
  scope goes with it; the routes are `scoped`. `/rdf` (the file) still runs the CLI and stays
  closed to a restricted reader. `readproc` lost its `sparql` shape; a test holds that the
  console runs no `sparql` command.
- `pages/Sparql.tsx` + `sparql-shared.ts`: query box (Ctrl+Enter), seven examples, a checkbox for
  the claims graph, table / yes-no / text answers, CSV download, the cut-off note. The page is
  in `nav.ts::RESTRICTED_TABS` and in `WorkspaceShell`'s list of scoped pages.
- A live test (`test_mcp_client_live.py`) runs `ekos_sparql` over a real socket.

---

## The vocabulary at https://ekos.dev/ns

`ekos.ttl` is served as `text/turtle` at the namespace address and its three sub-namespaces; a
browser gets a generated page of the terms. Site repository: `tools/sync_vocabulary.py`, `ns/`,
`deploy.sh`; nginx rule on the server, backed up first. The guide is on the site as
`/docs/usage/rdf.html`, copied from `docs/rdf.md`.

## The article

`marketing/drafts/2026-11-30-rdf-sparql-article.md` (about 1,450 words) and a short post. Every
number is from a run: the Jena summary of `rdf.yml` on LedgerSMB, and the iDempiere
measurements. Wording follows the RFC's §5: no "RDF-compliant", not a triple store, the engine
is Oxigraph's.

---

## Knowledge Captured

- **iDempiere as RDF:** 156,487 objects → 5,164,712 quads, 881 MB of N-Quads, 2 min 20 s,
  3.2 GB peak; 25.2% of property values are `rdf:JSON` (the R0 ledgers had 2.5% and 7.7%); no
  random id. The console's file route refuses it (256 MB cap).
- **Oxigraph holds about 0.5 GB per million quads in memory** (2.65 GB resident for 5.16
  million), and loading the store is seconds; building the export is the cost.
- **`Store::len()` in Oxigraph's in-memory store is O(n).** Never call it per request.
- **nginx content negotiation without a module:** `if ($http_accept ~* "text/html") { rewrite ^
  /ns/index.html last; }` followed by `rewrite ^ /ns/ekos.ttl last;` in a regex location; the
  Turtle file's own location sets `types { } default_type text/turtle; charset_types
  text/turtle;` because nginx's `mime.types` has no `.ttl`. An `add_header` in a location
  replaces the server's, so HSTS is repeated there.
- **A request with no `Accept` gets Turtle**, which is what `curl` and an RDF loader send.
- **The site build needs a new docs page listed in `SECTIONS`** of `tools/build_docs.py`; it
  stops with "UNLISTED pages" otherwise.
- **The post-push hook fires for a push made from another repository's directory too.** The
  Sonar step it asks for is for EKOS `main` only.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/rdf-gen/src/sparql.rs` | Running-query limit, `Busy`, kept quad count, unit tests |
| `ekos/crates/cli/src/commands/sparql.rs` | `EngineCache`, `agent_engine`, `agent_query`, `engine_key` |
| `ekos/crates/cli/src/commands/mcp.rs` | Tool `ekos_sparql`, `StoreCache::sparql`, cache clearing, test |
| `ekos/crates/cli/tests/read_scope.rs` | The leak suite asks the two RDF tools |
| `web/api/app/routes/sparql.py`, `readproc.py`, `mcp_policy.py` | `/sparql` through the scoped MCP tool; no `sparql` argv |
| `web/api/tests/test_sparql.py`, `test_authz_routes.py`, `test_mcp_client_live.py` | Recorder tests, the scoped list, a live call |
| `web/ui/src/pages/Sparql.tsx`, `sparql-shared.ts`, tests; `nav.ts`, `main.tsx`, `Icon.tsx`, `WorkspaceShell.tsx`, `styles/decide.css` | The SPARQL page |
| `docs/rdf.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CHANGELOG.md` | Kept store, the page, measurements, the vocabulary's address |
| `marketing/drafts/2026-11-30-rdf-sparql-article.md`, `2026-11-30-rdf-sparql.md` | The article and a short post |
| `ekos/docs/rfcs/0270-rdf-export.md`, `TODO.md`, `CLAUDE.md` | §14 and §15, items ticked |
| Site repository | `tools/sync_vocabulary.py`, `ns/`, `usage/rdf` page, `deploy.sh`, `DEPLOY.md` |
