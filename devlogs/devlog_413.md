# Devlog 413 — Dolibarr estate: Superset and Ask, the measure trace, snapshot and restore (RFC 0325 C10–C13, RFC 0326)

**Date:** 2026-12-18
**PRs:** — (direct to `main`)
**Branch:** main — EKOS `fccd6641` and this commit; ekos-lakehouse `caf7234`, `e96756d`, `26cba18`, `743e580`,
`7dc82bb`; ekos-lakehouse-dolibarr `eb60229` (local)

---

## Summary

The Dolibarr estate gained its consumer end: Superset with Ask on a local model (no metered call), a dashboard
whose trust state comes from the pipeline's facts, a `lakehouse trace` that follows one measure from the mart to
the PHP method that writes it (RFC 0326), and a snapshot/restore of the whole state, rehearsed until 440 of 440
tables reconciled green after a restore. The work found five defects across EKOS, ekos-lakehouse and the demo
scripts; four are fixed in code, one (the sandbox's in-memory catalog) is worked around and recorded.

---

## RFC 0325 P3.C10 — Superset and Ask

### What was built

| Component | What |
|---|---|
| `stack/bi.yaml`, `stack/superset/superset_config.py` | Superset 4.1.1 + EKOS module on the marts file, read-only; Ask on Ollama `qwen2.5-coder:3b` |
| `scripts/mcp.sh` | EKOS's MCP server for Ask, warmed; the server writes its own pid (the first version recorded a wrapper's) |
| `scripts/ask.py`, `superset-init.sh`, `dagster-schedules-{off,on}.sh` | from the DuckDB demo, this stack's ports |
| project `[[databases]] gold` (duckdb) | EKOS compiles the marts' schema; Ask reads it through MCP |

Prompts: an answer; "sales by customer" refused (EKOS caught the invented `customer` column) → `customer` added to
the mart → approved, proposed, merged, published → answered (114 customers); a refusal; a dashboard built by Ask.
Its state was **failing** (silver's run had failed), then **trusted** after the fixes below.

### Decisions

- **Ask builds the dashboard, not `dashboards publish`.** RFC 0258's publish path compiles chart SQL for Trino
  gold and reconciles chart totals in Trino; on DuckDB gold it produced Trino SQL (Superset: `Catalog "iceberg"
  does not exist`) and, worse, reconciled against stale Iceberg gold tables. Extending it to DuckDB is a feature
  of its own (open).

## RFC 0326 — `lakehouse trace`

One measure, hop by hop: chart (bundle) → mart (the resolved term, filters, mart reconciliation) → silver (the
ledger's dbt `column_lineage`) → bronze (plan mapping, load mode, latest reconciliation fact) → source column (live
catalog, install script) → writers (code objects whose recorded SQL sets or inserts the column; deletes; "table
only" when a statement does not name it) → schema history (migration DDL naming the column, renames followed by
their new name). Each hop is `verified`, `stated` or `missing`; nothing is filled in. Reads only.

## Defects found and fixed

| Where | Defect | Fix |
|---|---|---|
| EKOS `semantic::procedure_lineage::NameIndex`, `data_lineage` | a compiled pipeline's `sources.yml` declares each bronze table under the source's name: 4,524 of 4,730 schema-history links and 337 procedure-link names became ambiguous | dbt `source` declarations in a third layer after files and the live catalog (`fccd6641`) |
| ekos-lakehouse `marts merge` | after switching the gold engine, the old engine's model/YAML/tests stayed and ran in every silver build | the merge removes the other engine's copy (`e96756d`) |
| ekos-lakehouse `totals_equal` (marts + dashboards) | exact comparison of floating-point totals | one rule: integers exact, else relative 1e-9 (`26cba18`) |
| ekos-lakehouse `trace` | first version listed statement variants eight times, a dbt source as a source table, missed renames | `743e580`, `7dc82bb` |
| demo snapshot | stopping the sandbox Polaris empties its in-memory catalog | `scripts/catalog-register.py`, run by snapshot and restore |

## RFC 0325 P3.C13 — snapshot and restore

Five volumes + the workspace; restore moves what it replaces to `trash/`. Rehearsal: snapshot 2.2 GB / 53 s →
one round of activity (400 → 409 invoices) → restore 43 s → source identical, 1,524 tables registered again,
ekos-cdc resumed from the restored offset → **440 of 440 green**, control fired on 249.

---

## Knowledge Captured

- **Compiling the pipeline repository into the same ledger changes name resolution.** Its dbt `sources.yml` names
  every source table again. Anything that matches by unique name must treat declarations as references.
- **ekos-lakehouse's sandbox Polaris is in-memory** (its compose file says so): `docker stop` of the container
  orphans every Iceberg table. Re-registering from the newest `*.metadata.json` per `<table>-<32 hex>` directory
  (skipping `__dbt_tmp`) restored 1,524 tables, and reconciliation proved them current.
- **A bind-mounted binary is pinned to its inode**: after `cargo build` replaces the file, a running container
  still sees the old binary until it restarts. And `docker restart` of the Dagster container turns its schedules
  back on; a scheduled run then takes the ledger's write lock for 30 minutes.
- **The MCP server (`mcp serve`) holds the ledger's write lock** (it hosts review tools): stop it before
  `build`…`commit`, or before a run whose steps write `run-report` facts.
- **Superset's Ask fork refuses an empty model key** even for Ollama: set any placeholder.
- **Ollama 0.17 speaks the Anthropic Messages API** (`/v1/messages`): the fork's `EKOS_AI_BASE_URL` can point at it.
- **`/home` was full** (EKOS `target/` was 545 GB): link errors, not code errors. The gates ran with
  `CARGO_TARGET_DIR` on another disk; the cache was left for its owner to clean.
- **A local 3B model writes plausible but wrong chart SQL** ("per month" as the oldest 12 months); EKOS's check
  catches invented columns, not intent.

---

## Files Changed

| Repository / file | Change |
|---|---|
| EKOS `ekos/crates/semantic/src/procedure_lineage.rs`, `data_lineage.rs` | dbt-source layer, test |
| EKOS `ekos/docs/rfcs/0326-measure-trace.md` | RFC 0326 |
| EKOS `ekos/docs/rfcs/0325-…`, `TODO.md`, this devlog | results, defects, open items |
| ekos-lakehouse `crates/lakehouse-ext/src/trace.rs`, `lib.rs` | `lakehouse trace` |
| ekos-lakehouse `crates/lakehouse-ext/src/marts.rs`, `lib.rs` | other engine's copy removed at merge |
| ekos-lakehouse `crates/gold/src/dashboard.rs`, `dashboard_tests.rs`, `lakehouse-ext/src/marts.rs` | `totals_equal` |
| ekos-lakehouse-dolibarr `stack/bi.yaml`, `stack/superset/`, `scripts/*`, `pipeline/dashboards/`, `docs/results/c10,c12,c13` | C10, C12, C13 |
