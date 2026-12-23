# Devlog 429 — ekos-govern P6.16 slice 1: OpenLineage in

**Date:** 2026-12-23
**PRs:** none (pushed to main)
**Branch:** main

---

## Summary

Other tools' OpenLineage run events now reach the catalog (RFC 0317 §5). They arrive through
`ekos import openlineage` or the console's `POST /api/openlineage/<tenant>/<project>`, which needs a caller that
may operate; an API token qualifies. The endpoint is rate-limited per caller and takes at most 1 MiB.

Only names and counts are kept: every other facet is dropped and named. Each run becomes one `OpenLineageRun`
record. Each dataset matches the single catalog asset it names, or becomes an external asset. The edges the runs
report appear on the lineage page as imported proposals, dotted, at table and column level. They never replace a
compiled edge, and one that runs against a compiled edge is listed as a contradiction.

OpenLineage out is the second slice: ekos-flow's step events and ekos-cdc's snapshots live in ekos-lakehouse and
ekos-cdc.

---

## What was built

| Component | What |
| --- | --- |
| `crates/govern/src/openlineage.rs` | `parse` (run events only; required job, run, time, producer; at most 500 datasets per side, 2,000 fields), `Dataset` (fields, column lineage, counts), `Run` (`with` merges, `state`, `id`, objects), `latest`, `match_dataset`, `import` → `Imported` (externals, table and column edges with their runs, matched keys) |
| `assets::Layer::External` | an OpenLineage dataset no asset stands for; kept out of estate health and domain coverage |
| `lineage.rs` | `tables`/`columns` take `&Imported`; imported edges `via: openlineage`, `origin: imported`, evidence the runs; `Graph.contradictions`; `NOT_YET` now names only EKOS's own run events |
| `ekos-read::govern` | runs and imported edges in the cached index (`INDEX_VERSION` 18), external assets added to the index, `openlineage_runs` |
| CLI | `ekos import openlineage <file> [--dry-run] [--json]` (class write; JSON object, array or JSON lines; redacted before parsing); `ekos govern openlineage` (read); registry row `OpenLineageRun` (keyed), `ekos.ttl` regenerated |
| Console | `routes/openlineage.py` (`POST /api/openlineage/<tenant>/<project>`; the handler resolves the workspace and checks `operate`, added to the authz test's `DYNAMIC`); `openlineage_ingest.py` (body and event limits, the per-caller limiter, a 0600 temp file deleted afterwards); `GET …/catalog/openlineage`; `pages/CatalogOpenLineage.tsx`; the lineage page draws imported edges dotted and lists contradictions |

## Tests

- **Pure module (`tests/openlineage.rs`):**
  - a planted sample, a job's SQL with a value, and a quality facet's `max` never reach the record, and each is
    named as dropped;
  - each kind of match works; two candidates are no match. This was mutation-checked: the "first of several"
    mutant survived until the ambiguity test was added;
  - events merge, and a repeated event changes nothing;
  - an imported edge against a compiled one is a contradiction and the compiled edge stays;
  - column edges are imported.
- **Through the binary (`govern_e2e.rs`):**
  - a dry run writes nothing;
  - two events make one run, and a re-post is unchanged;
  - neither the planted value nor an access key placed in a namespace reaches the ledger;
  - the script table is matched and the external output is shown;
  - the lineage page has one imported edge;
  - estate health does not count the external asset.
- **API:** a writer posts and the temp file is gone. A reader gets 403; an unknown project or the wrong tenant
  gets 404. A body that is not JSON, an empty list or non-objects gets 400, more than 1 MiB gets 413. The limiter
  counts per caller and within its window, and an extra post gets 429.
- **Live, on the scratch workspace:**
  - posting through the real endpoint: a reader got 403, two events made one run, a second post changed nothing,
    and the planted maximum appeared nowhere;
  - the lineage page drew one imported table edge and one imported column edge, with no console error.

## Implementation details worth remembering

- **Matching happens when the index is built, not at import.** Runs are stored as reported, so a later compile or
  a new live catalog re-matches them; an import never rewrites a run because of a match.
- **A database event matches a script table only as a fallback.** That happens when no live table exists and the
  script's dialect belongs to that engine. A live table always wins. A MySQL event's name `db.table` matches a live
  table by its schema, which is the database's name in MySQL.
- **External assets take their object id from the first run that reported them.** Their qualified name is
  `openlineage/<namespace>/<name>`, so the same dataset from two runs is one asset.
- **Contradictions are computed in the drawn graph.** An imported edge is a contradiction when the reverse
  compiled or by-name edge is in the same graph. Writing them as RFC 0172 conflict objects is slice 2.

## Decisions

- **Only counts and names, by whitelist.** The kept facets are `schema` (names and types), `columnLineage` (fields
  only, never transformation text), and the integer counts of `dataQualityMetrics` and `outputStatistics`.
  Anything not on the list is dropped, so a new facet kind can't carry values in by default.
- **The rate limit lives in memory, per caller.** It protects the ledger from a tool that posts in a loop; it
  isn't an audit record and resets on restart.
- **The endpoint is under `/api`,** as RFC 0317 §5 names it. Unlike the MCP gateway it writes, so it checks
  `operate` explicitly.

---

## Knowledge Captured

- **OpenLineage 2.0 makes `eventType` optional.** An event without it is recorded as `OTHER`, and the run's state
  is its newest event by time, whatever order the events arrive in.
- **Run and job facets are dropped whole.** `job.sql` is the common one: it carries query text, which can hold
  literal values.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/openlineage.rs`, `lib.rs`, `assets.rs`, `lineage.rs`, `health.rs`, `domains.rs` | OpenLineage in, the external layer, imported edges in the walk |
| `ekos/crates/govern/tests/openlineage.rs`, `tests/lineage.rs` | tests; existing calls take `&Imported::default()` |
| `ekos/crates/read/src/govern.rs` | runs in the index, externals, `openlineage_runs`, `INDEX_VERSION` 18 |
| `ekos/crates/cli/src/commands/openlineage.rs`, `mod.rs`, `app.rs`, `catalogue.rs` | commands |
| `ekos/crates/cli/tests/govern_e2e.rs` | end to end |
| `ekos/crates/kir/src/custom_kinds.rs`, `ekos/crates/rdf-gen/ekos.ttl` | `OpenLineageRun` row, vocabulary |
| `web/api/app/openlineage_ingest.py`, `routes/openlineage.py`, `readproc.py`, `main.py`, `tests/test_openlineage.py`, `tests/test_authz_routes.py` | console endpoint and read |
| `web/ui/src/pages/CatalogOpenLineage.tsx` (+ test), `CatalogLineage.tsx`, `lineage-shared.ts`, `Catalog.tsx`, `main.tsx`, `styles/explore.css` | pages |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | docs |
