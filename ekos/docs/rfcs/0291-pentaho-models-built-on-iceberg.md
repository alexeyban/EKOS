# RFC 0291 — Pentaho models built on Iceberg

**Status:** Accepted (2026-12-10, owner: "Build it, then film", for the Pentaho → dbt → Iceberg demo)
**Plan:** follow-up of RFC 0285 (S9) and RFC 0288 (S12), for the CCAFS end-to-end demo
**Repository:** ekos-lakehouse (`lakehouse-ext`, `scripts/etl-orchestration`)

## 1. Problem

`pentaho verify` (RFC 0282) builds every translated model in **Trino's memory catalog**:
`verify_run.rs` rewrites the models' `"iceberg".` to `"memory".` and builds them itself, one
`CREATE TABLE … AS` at a time. That proves the SQL. It does not prove that the pipeline repository
EKOS hands over (dbt project, Dagster definitions, orchestration manifest) builds the same tables
in the lakehouse when **dbt itself** runs it on Iceberg.

For Talend this was closed by RFC 0285: `talend land` puts a partition's inputs into the lakehouse,
Dagster runs `dbt build` on Iceberg, `talend check-built` compares what dbt built with the legacy
run. That run found five defects the memory catalog had hidden (Iceberg reserves `$path`, upper-case
`check_cols` version every row, …).

No Pentaho model has ever been built on Iceberg. There is also no command that writes the pipeline
repository `verify` checks: `pentaho translate --out` translates without the sandbox run's catalog,
so its models can differ from the verified ones (a `SELECT *` source with no columns, text types).

## 2. Design

Three commands, the Pentaho counterparts of RFC 0285's, all reading one sandbox run (`--run`):

| Command | Does |
|---|---|
| `lakehouse pentaho repo <pkg> --run <dir> --out <dir>` | the pipeline repository `verify` checks: the translation made with the run's catalog and probes (`prepare_with`), with the bronze lock, Dagster definitions and the silver dbt project of its sources, as `corpus-eval` assembles one |
| `lakehouse pentaho land <pkg> --run <dir> --trino-url <url> [--catalog iceberg]` | the run's inputs into the lakehouse, each replaced: source tables from the run's dump under their silver models' names, files as `pentaho_files.<name>` — `verify`'s lander, writing to the named catalog |
| `lakehouse pentaho check-built <pkg> --run <dir> --trino-url <url> [--catalog iceberg]` | the tables dbt built compared with the tables the PDI run left (`verify_run::compare_built`, RFC 0289's `order_dependent` included); nothing is built, no mutation check |

`verify`'s set-up (plan, manifest, probes, catalog, the plan sources a model writes) becomes one
function the three commands and `verify` share, so they cannot drift apart.

`scripts/etl-orchestration/ccafs-iceberg.sh` runs the chain on the lakehouse stack
(`deploy/docker-compose.lakehouse.yml`: SeaweedFS, Polaris, Trino, Dagster): repo → land → Dagster
materialises the package's models (`dbt build` with dbt-trino on Iceberg) → `check-built`.

## 3. Expected result and tests

- The CCAFS memory-catalog verify stays at 23 equal / 15 order-dependent / 2 differ.
- On Iceberg, `check-built` should give the same per-table results. Every difference is either a
  defect of the repository or the lakehouse (fixed, with a test) or recorded here with why.
- Unit tests for the shared set-up; the corpus scoreboard shows no regression (the translation does
  not change).

## 4. Result (2026-12-10)

Built in ekos-lakehouse `e99182e` (devlog_47). CCAFS, sandbox run `run-all7`, lakehouse stack
(SeaweedFS, Polaris, Trino 483, Dagster 1.13.26 with dbt-trino 1.10.6):

| Step | Result |
|---|---|
| `pentaho repo` | 1,157 files, 212 models enabled of 404 |
| `pentaho land` | 117 source tables into Iceberg in 30 s (`information_schema.tables` is not in the run's dump) |
| Dagster: `dbt build` on Iceberg | the same models as the in-memory build: 132 built, 20 errors, the rest skipped behind them |
| `pentaho check-built` | 23 equal, 15 order-dependent, 2 differ, 111 not verified, control passed — **all 151 tables match `verify`, table by table** |
| The whole chain (`ccafs-iceberg.sh`) | about 2 minutes |

**Found by running:**
- **`compare_built` assumed every target was built.** That held for Talend; a Pentaho package
  builds only in part, and the first `check-built` stopped on a missing table. A table dbt did not
  build is now "not verified", with the engine's reason.
- **The lander's `replace` means run 2's inputs.** It is used that way by `verify`'s second run.
  The first `land` therefore read `sources/r2` and landed nothing; `land` now asks for run 1's
  inputs explicitly.

No difference between the memory catalog and Iceberg was found on CCAFS: the five defects RFC 0285
found for Talend (`$path`, upper-case `check_cols`, …) do not occur in this package.
