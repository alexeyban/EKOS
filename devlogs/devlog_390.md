# Devlog 390 — Pentaho models built by dbt on Iceberg (RFC 0291)

**Date:** 2026-12-10
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

The Pentaho → dbt → Iceberg demo needed one missing piece: no Pentaho model had ever been built on Iceberg.
Verification built every model in Trino's memory catalog, and only a Talend project had run through dbt and
Dagster in the lakehouse. Three new commands close that: `pentaho repo`, `pentaho land` and
`pentaho check-built`. On CCAFS, dbt built the package on Iceberg through Dagster, and every one of the 151
target tables gave the same result as the in-memory verification. Code: ekos-lakehouse `e99182e`
(devlog_47).

---

## RFC 0291 — Pentaho on Iceberg

### Problem / motivation
A verified translation was proven only as SQL that EKOS built itself. Nothing yet showed that the repository
EKOS hands over (dbt project, Dagster definitions) builds the same tables when dbt runs it on Iceberg.

### What was built

| Component | Where |
|---|---|
| `pentaho repo`, `land`, `check-built` and one shared set-up (`run_setup`) | lakehouse `pentaho_verify.rs` |
| `compare_built`: a target dbt did not build is "not verified", with why | lakehouse `verify_run.rs` |
| The chain on the lakehouse stack | lakehouse `scripts/etl-orchestration/ccafs-iceberg.sh` |
| RFC | `ekos/docs/rfcs/0291-pentaho-models-built-on-iceberg.md` |

### Results (CCAFS)

| Check | Result |
|---|---|
| Sources landed in Iceberg | 117 tables in 30 s |
| Dagster `dbt build` on Iceberg | 132 models built, 20 errors, the same as in memory |
| `check-built` | 23 equal, 15 order-dependent, 2 differ, 111 not verified; matches `verify` table by table |
| Lakehouse tests | 587 pass; clippy, fmt clean |

### Decisions
- **What is deployed comes from the same set-up as what is verified.** `run_setup` is called by `verify`,
  `repo`, `land` and `check-built`.
- **Dagster builds only the package's models.** The landed source tables stand in for the silver models.

---

## Knowledge Captured

- **A Pentaho package builds only in part.** The comparer must report a table dbt did not build, not stop
  on it. With Talend every model had built, so this never came up.
- **`PentahoLander::land(replace = true)` lands run 2's inputs.** Ask for run 1 explicitly.
- **Memory catalog and Iceberg gave the same result on CCAFS.** For Talend, RFC 0285 found five
  Iceberg-only defects. CCAFS has no `$path` columns and no snapshot `check_cols` that hit them.

---

## Files Changed

| File | Change |
|---|---|
| `ekos/docs/rfcs/0291-pentaho-models-built-on-iceberg.md` | new RFC with result |
| `devlogs/devlog_390.md` | this |
| `TODO.md` | RFC 0291 ticked; the demo item added |
| `CLAUDE.md` | highest RFC 0291; crate-map note |
| `docs/generated/ekos-self-documentation.html` | new paragraph |
