# Devlog 383 — RFC 0285: run-time values and orchestration (S9)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Slice S9 of the Talend/Pentaho completion plan (RFC 0278). A value a job reads only at run time is now a dbt var.
That covers every Talend context variable a model reads, a Kettle `${VARIABLE}`, and a Get variables field. The
`ekos_var` macro prints it as a typed literal, never as SQL text. Run-time plumbing counts as `orchestrated`. A
folder named by the run's day is a daily Dagster partition, and an iteration that starts a child job is a dynamic
one. Exit check met: fixture B's daily load ran as two partitions of one Dagster asset, built by real dbt on
Iceberg in the lakehouse stack. Both runs match `talend verify` model for model. Pentaho went from 3 562 to 5 611
translated steps on the corpus. Running the real stack found five defects the verifier had hidden; all are fixed.
All code is in ekos-lakehouse (devlog_40); EKOS carries the RFC and the docs.

---

## RFC 0285 — orchestration and run-time values

### Problem / motivation

On 9 December, 764 Pentaho steps were gaps reading «run-time values are not translated yet (RFC 0285)». So were
90 Talend `tContextLoad`s, 46 `tFlowToIterate`s, and every query holding a variable with no static value. Each one
also blocked every step after it: transmart translated 290 steps and had 1 437 root causes.

### What was built

| Piece | Where (ekos-lakehouse) |
|---|---|
| `Expr::Var` and the `ekos_var` macro (typed literal; refuses a value not of its kind) | `etl-expr/src/var.rs`, `etl-dbt/src/orchestration.rs` |
| Holes `{{context.x}}` / `{{${X}}}` in source SQL placed as vars where they are values | `etl-dbt/src/source_sql.rs` |
| `orchestration/<package>.yml`, fidelity `orchestrated`, `Op::Orchestration` | `etl-dbt`, `etl-expr`, `etl-rel` |
| Talend context vars, `tContextLoad`, daily and dynamic partitions | `talend-rel`, `talend-dbt` |
| Kettle Get variables, System info / Block until with no input, `${VAR}` in Table input | `kettle-rel` |
| Partitioned Dagster assets, loaded by the pipeline template | `etl-dbt/src/etl.py`, `bronze/src/dagster.py` |
| `lakehouse talend land` / `check-built` | `lakehouse-ext` |
| Demo | `scripts/etl-orchestration/fixture-b-daily.sh` |

### Results

| | Before | After |
|---|---|---|
| Pentaho translated / (translated + root causes) | 3 562 / 6 802 (52 %) | 5 611 / 8 902 (63 %) |
| Talend translated / components | 2 368 / 3 521 | 2 458 / 3 521 |
| Fixture B as a Dagster daily partition, run 1 / run 2 | — | 3 equal / 1 equal + 2 differ (the jobs' own errors), each identical to `talend verify` |
| `talend verify` fixture B; Pentaho S6 SICONV, TPC-DI | — | unchanged, byte-identical |
| Pentaho samples report | 161 built, 38 failed | 162 built, 38 failed, same verdicts |

### Decisions

- The owner decided that every Talend context variable a model reads becomes a dbt var. One that names a schema
  or a table stays folded; this is decided per occurrence.
- Orchestrated components count in `translated` (owner).
- The demo ran on fixture B's daily load (owner). No corpus `tFlowToIterate` over files can run: each reads
  NetCDF, a REST API or a fetched file. TSUNAMI_BUOYS's dynamic partition is generated and validated, not run.
- Files are landed by the `ekos-lakehouse` binary from Dagster, so production and verification use one parser.

---

## Knowledge Captured

- **Iceberg reserves the column name `$path`.** Talend file sources have used it since RFC 0267; they now use
  `ekos_file`.
- **dbt `check` snapshots version every row when `check_cols` are upper case** on Trino. Trino stores names in
  lower case, so dbt treats the check column as new. The verifier's emulation of dbt could not show this; only a
  real dbt run did.
- **A blocking Trino client on the CLI's async runtime stalls** (debug builds panic). Lakehouse commands that open
  one run under `block_in_place`.
- A var with no default must print a typed `NULL`.
- Dagster daily partitions need `end_offset=1` for a job that reads today's folder.
- A fixture test S8 left failing (pattern recognition of a typed `NULL`) was fixed here. The fixture tests are
  gated by environment variables, so run them before closing a slice.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0285-orchestration-run-time-values.md` | new RFC, Accepted, with the owner's decisions and the result |
| `devlogs/devlog_383.md` | this file |
| `TODO.md` | S9 done; follow-ups (join mapping, rows from result, computed globals, Kettle file-name partitions) |
| `CLAUDE.md` | highest RFC 0285; the `ekos_var` / `ekos_file` / `check_cols` rules |
| `docs/generated/ekos-self-documentation.html` | run-time values and partitions paragraph |
