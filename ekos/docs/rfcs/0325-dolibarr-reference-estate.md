# RFC 0325: The Dolibarr reference estate, end to end

**Status:** accepted; in progress (2026-12-18). The plan "RFC 0294 Dolibarr reference estate, end to end, and the
full demo" (provisional number) is filed here as 0325. Closes Phase 3 of the Data Platform program (RFC 0299).
**Builds on:** RFC 0323 (MySQL / MariaDB in EKOS), RFC 0324 (PHP), RFC 0306 (ekos-cdc MySQL), RFC 0303 (the
`cdc` load mode). **Repository:** `ekos-lakehouse-dolibarr`.

## 1. Goal

Take Dolibarr ERP / CRM — a real MySQL / PHP application nobody on the team had read — from source code to
answered business questions with every component built so far, the lakehouse fed by ekos-cdc, and record the
run as a demo. Dolibarr plays for MySQL the part iDempiere played for Oracle and PostgreSQL.

## 2. The estate (P3.C1)

`stack/compose.yaml`: Dolibarr 24.0.4 (official image) on MySQL 8.4 with the binlog prerequisites (row format,
full images, GTIDs). `scripts/up.sh` brings it up from nothing: Dolibarr's own demo company
(`dev/initdemo/mysqldump_dolibarr_24.0.0.sql`, upgraded by the image to 24.0.4 — a real application upgrade in
the schema history), the REST API with an API key set through Dolibarr's own code, the read-only and capture
roles, MySQL joined to ekos-lakehouse's stack network. `scripts/activity.py` makes business activity through
Dolibarr's API, deterministic by seed: customers, suppliers, products in categories, customer invoices
validated (stock leaves a warehouse) and paid or not, drafts deleted (hard deletes), supplier invoices and
payments, edits. The demo's unalterable log module is off: its key was encrypted with the demo's own instance key.

## 3. Results so far (all measured; `docs/results/` in the repository)

| Step | Result |
|---|---|
| 1 Compile | PHP code, install and migration scripts and the live catalog in one ledger: 23,780 objects, 38,313 relationships; 4,025 table reads and 1,124 writes resolved from PHP; 30 migration sets, 4,730 changes (4,589 linked); 92 Dolibarr model tables compared with the database (14 model columns missing, 101 mandatory-but-nullable); 212 tables deleted by the application; 315 open conflicts |
| 2 Documentation | 552 estate pages in 20 s; "Writers and readers" names the PHP components writing each table |
| 5 Extraction | ekos-cdc preflight passed; `cdc` proposed for 431 of 440 tables (3 with a `point` column, 6 keyless stay batch) |
| 6 Bronze | snapshot of 431 tables in 6 s, streaming; **440 of 440 reconciled green** at the exact binlog position, the control fired on all 249 tables with rows |
| 6 Silver | 440 models, 3,206 dbt nodes: 3,190 pass, 13 warn, 3 errors — 2 generator bugs fixed, 1 a real orphan reference in Dolibarr's demo data |
| 4/7 Marts | three marts described, resolved (one question asked and answered), approved, built on DuckDB, every measure equal to silver |
| Change | a custom field added through Dolibarr's API (`ALTER TABLE llx_facture_extrafields ADD sales_channel`) reached ekos-cdc's schema history at its binlog position; `lakehouse sync` classified it `new_nullable_column` and applied it |
| 8 Superset (P3.C10) | the marts file compiled as EKOS database `gold`; Ask on a local model (`qwen2.5-coder:3b`, Ollama): one answer; "sales by customer" refused (EKOS caught an invented column), then a mart change — `customer` added, approved, proposed, merged, published — and answered; one refusal; a dashboard built by Ask, its state first **failing** (stale Trino copies of the marts), then **trusted** and certified in Superset |
| Trace (P3.C12) | `lakehouse trace` (RFC 0326): mart → silver → bronze → source column → PHP writers → migration DDL, each hop with its evidence; `FactureLigne::insert/update/update_total` write `llx_facturedet.total_ht` |
| Snapshot (P3.C13) | 2.2 GB in 53 s; restore in 43 s; after the restore 1,524 Iceberg tables registered again and **440 of 440 green** again, ekos-cdc resumed from the restored offset |
| Recording (P3.C14) | one more measured run on the same day, 16 steps, 13:11: 440 of 440 green (control fired on 249), 6 of 6 mart measures equal, 2,751 tests pass and the same orphan fails; a value dropped by the stream and caught by `reconcile`; Ask right, refused and wrong ([`docs/dolibarr.md`](../../../docs/dolibarr.md)) |

## 4. Defects the estate found, fixed

| Where | Defect | Fix |
|---|---|---|
| EKOS build | the `php` observer came without a `PIPELINE_LOGIC_VERSION` bump: a workspace built earlier never observed PHP | v12 (`32e78202`) |
| EKOS interaction map | only `JavaMethod`s were components: PHP writers missing from "Writers and readers" | `PhpSymbol` too (`c9245769`) |
| ekos-lakehouse silver | a `not_null` test on a column named `end`; a key test between text and integer | reserved words quoted; types compared (`e62708c`) |
| ekos-lakehouse gold | exact comparison of `DOUBLE` sums refused to publish | relative 1e-9 for sums (`ef0b52b`) |
| ekos-lakehouse Dagster | 1 GB was too little for `lakehouse sync` over this ledger; the project's variables missing | the repository's `stack/dagster.override.yaml` |
| ekos-cdc Iceberg sink | Polaris's token expired after an hour and streaming stopped | sign in again on 401/403 (`cd03dca`) |
| EKOS name resolution | compiling the pipeline repository made 4,524 of 4,730 schema-history links ambiguous: silver's `sources.yml` declares every bronze table under the source's name | a dbt `source` is a reference, resolved only for names nothing else defines (`fccd6641`) |
| ekos-lakehouse marts | after the gold engine switched to DuckDB, the Trino copies of the marts stayed in the dbt project and failed every silver run | `marts merge` removes the other engine's copy (`e96756d`) |
| ekos-lakehouse dashboards | the dashboard path compared floating-point totals exactly (`3.684669700000001E5` ≠ `3.6846697E5`) | one rule with the dbt tests, relative 1e-9 (`26cba18`) |
| the demo's snapshot | stopping the sandbox's Polaris emptied its in-memory catalog, orphaning every table | `scripts/catalog-register.py` registers each table again at its newest metadata file |
| the demo's snapshot | after a restart the catalog was registered before the object store answered, leaving every table orphaned | `state.sh` retries until it succeeds |
| the demo's Dagster service | the container had no ekos-cdc binary: its `sync` recorded a plan with all 440 tables `full` (the lock file was right) | the binary is mounted (`EKOS_CDC_BIN`) |
| EKOS identity | 245 of 246 review identity candidates were the generated pipeline's dbt models and source declarations | a dbt object is never a candidate (`a5db84c5`) |
| EKOS Dolibarr model | `nameintable` ignored: four `llx_adherent` columns falsely missing | the model column is `nameintable` (`a5db84c5`) |
| EKOS write behaviour | every table `no_updated_column`; 264 have a MySQL `ON UPDATE CURRENT_TIMESTAMP` column | `db_maintained` (`c7ec9f6d`) |

## 5. Open

- Review and sign-off of the source model (P3.C4) by a person: every decision is drafted with its evidence in
  the repository's `review/decisions.md` (303 conflicts — the live database counted where claims disagree —, 139
  PII, 443 scope, 437 write behaviours, 16 identity pairs); `review/apply.sh <name>` records them and signs off,
  rehearsed on a copy of the workspace. Not yet run on the real ledger.
- A new column's first values: ekos-cdc leaves out a column bronze does not hold (RFC 0303 §4), and bronze gets it
  only when `cdc run` starts again or the table's Dagster asset runs. `reconcile` reports the loss as `diverged`; the
  order to follow is in ekos-lakehouse's `docs/cdc.md`. Closing the gap in the product is open.
- MySQL has no single-table re-read (incremental snapshots); `lakehouse reload` accepts a `cdc` table but nothing runs it.
- `lakehouse dashboards publish` (dashboards from terms, RFC 0258) compiles and reconciles charts for Trino gold
  only; on DuckDB gold the dashboard is built by Ask and chart-level reconciliation is not evaluated.
- The sandbox stack's Polaris keeps its catalog in memory; a persistent catalog would make the register step
  unnecessary.
- A float-tolerant reconciliation for `DOUBLE` columns in bronze (today their rows and keys are compared, not
  their values).
- The gold proposal branch is named by the description only: after switching `[extensions.lakehouse.gold]
  engine`, the old engine's proposal is reused until its branch is deleted (its merged copy is now removed).
- A join through a key only Dolibarr's application model declares (invoice line → product) is asked about
  instead of used.
