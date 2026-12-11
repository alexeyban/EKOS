# RFC 0295: Solution architecture and operations documentation

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0284, renumbered — 0281–0286 were taken by the ETL-verify series)
**Status of the work:** built 2026-12-11 (EKOS devlog_395, ekos-lakehouse devlog_52): all 17 artifacts generated on
iDempiere + the Pagila fixture, Must 20 of 20; on the local iDempiere demo the containers page draws all 8 services of
its stack's compose file with versions. Its ledger holds no recorded run, so measured run times and freshness there
wait for a run (see the notes).
**Umbrella:** RFC 0292. **Builds on:** RFC 0208 (architecture, runbook, SLA pages), RFC 0255 (source engines), the
cloud-deployment work (VM / serverless container / Kubernetes targets), `render_system_context_svg` and
`render_system_decomposition_svg` in `docs-gen`.
**Code:** ekos-lakehouse `tools/lakehouse-docs`. EKOS `docs-gen` (C4 rendering shared with the curated layout).

## Problem

The architecture and operations pages describe one pipeline well, but miss what a solution architect
hands over:

- no **source systems inventory** (today a single `source-system` string);
- no **C4 container view** of the platform (Trino, Iceberg, Polaris, MinIO, Dagster, dbt, DuckDB, Superset,
  EKOS), and no technology stack with versions;
- no **NFR** page, only SLAs;
- no catalogue of **integration patterns**, and no **data lifecycle** page;
- one generic runbook instead of one per pipeline; no backup, recovery or CI/CD page.

## Artifacts

| doc_id | Path | Pri. |
|---|---|---|
| DA-SRC | `source/systems.md` | must |
| DA-FLOW | `architecture/data-flow.md` (logical, technology-free) | must |
| DA-INT | `architecture/integration-patterns.md` | should |
| DA-LIFE | `architecture/data-lifecycle.md` | should |
| DA-CONS | `architecture/consumers.md` | should |
| SA-C4-1 | `architecture/system-context.md` | must |
| SA-C4-2 | `architecture/containers.md` | must |
| SA-C4-3 | `architecture/components.md` | must |
| SA-DEPL | `architecture/deployment.md` | should |
| SA-SEC | `architecture/security.md` | must |
| SA-STACK | `architecture/technology-stack.md` | should |
| SA-NFR | `architecture/nfr.md` | must |
| SA-CAP | `architecture/capacity.md` | should |
| OPS-MON | `operations/monitoring.md` | should |
| OPS-RB | `operations/runbooks/<pipeline>.md` | should |
| OPS-BR | `operations/backup-recovery.md` | should (DR part: enterprise) |
| OPS-CICD | `operations/ci-cd.md` | should |

## Design

### Source systems inventory

One row per source: technology, type (database, file, API), data (functional areas), connection method (JDBC
via Trino, file read, CDC), refresh frequency (load schedule), volume (row counts from profiles; counts only),
format, security class (the highest class of its columns, RFC 0296), known limitations (engine capability gaps,
RFC 0255). Owner and availability are manual sections.

### Data flow and patterns

- **Logical data flow:** sources → bronze → silver → gold → consumers, with no product names. The physical
  flowchart stays on `lineage/index.md`.
- **Integration patterns:** only the patterns the project uses (full refresh, incremental, CDC, snapshot, file).
  For each: tables, delivery guarantee, error handling, rerun behaviour, handling of hard-deleted rows.
- **Data lifecycle:** per layer, the retention, history kept, Iceberg snapshot expiry and deletion handling,
  from lock settings.
- **Consumers:** toml consumers, plus the Superset dashboards and charts ekos-lakehouse knows, with the marts they
  read.

### C4

- **L1 context:** the data product, people (owners and consumers), external systems (sources, wiki, LLM
  provider).
- **L2 containers:** from the deployment the project declares (compose file, Terraform, Container Apps, Helm
  values). Each container shows technology, version and purpose. Containers EKOS cannot see in a declared
  deployment are not drawn: the page says the deployment is not declared.
- **L3 components:** the ekos-lakehouse crates and their responsibilities, and, when the ledger holds application
  code, the existing decomposition diagram.
- Mermaid C4 syntax, with the same SVG fallback the curated layout uses.

### Security

Split out of `governance/pii-and-security.md`: identity and access (OIDC, roles), secrets (vault, environment
variable names, never values), encryption and masking, agent write limits (the MCP tools that refuse merge,
approve and production writes).

### NFR and capacity

ISO/IEC 25010 characteristics as rows: performance, availability, reliability, scalability, security,
maintainability, observability, cost, recoverability. Two columns:

- **Target:** manual, or from `[sla]`.
- **Measured:** from evidence. Run durations, freshness and failure rate come from health and run history. Load
  correctness comes from reconciliation, and code quality from `lakehouse check`.

Capacity: row counts per table and growth per run from profiles and load history. Compute and storage are
manual.

### Operations

- **Runbook per pipeline:** expected run time (median and p95 of recorded runs), freshness SLA, retry policy (from
  the orchestrator config), idempotency (from the load mode), recovery procedure (the commands per health state,
  as today), alert recipients (manual).
- **Monitoring:** what is monitored (health states, freshness, reconciliation, tests), thresholds and where alerts
  go.
- **Backup and recovery:** Iceberg snapshots and time travel as the recovery mechanism that exists, with the
  restore commands. RTO, RPO and DR scenarios are manual (enterprise level).
- **CI/CD:** the workflows found in the pipeline repository (GitHub Actions, Azure Pipelines). Manual otherwise.

## Done when

On the local iDempiere demo, `containers.md` draws every service of its compose file with versions. Every
pipeline has a runbook with a measured run time. NFR shows measured freshness and reconciliation for every
bronze table.

## Implementation notes (2026-12-11)

Decisions taken while building it, against the text above:

- **All of it is lakehouse-docs** (`lakehouse_docs/solution.py`). EKOS switches the 17 profile entries to
  `generator: lakehouse-docs`. DA-SRC and SA-C4-3 keep no `requires`: without lakehouse-docs, the estate's source
  overview and the curated application decomposition they cover keep them *partial* (the RFC 0296 composer rule).
- **Run history.** The runbooks need a median and p95, which one run per table cannot give. ekos-lakehouse gained
  `lakehouse runs --json` (class read): every recorded run fact per table and layer. `lakehouse_docs collect` stores
  it as `runs.json`. A pipeline run's time is wall clock: from the earliest start (report time minus duration) to the
  latest report among its facts. Percentiles are nearest-rank.
- **Deployment files.** Compose files, Helm `values.yaml` beside a `Chart.yaml` and Terraform `image = "…"` are found
  in the pipeline repository (four levels deep), plus any file `deployment = [...]` in `lakehouse-docs.toml` names
  (relative to the pipeline repository). Technology and purpose come from the image name, then the build context, then
  the service name, through a fixed table. A service that is built locally shows "built from <context>" as its
  version. Environment variables are listed **by name only**; names that look like secrets also go to the security page.
- **C4** is Mermaid's C4 syntax (`C4Context`, `C4Container`, `C4Component`), each followed by a table of the same
  elements. The table is the fallback: lakehouse-docs is Python and cannot call `render_system_context_svg`. All four
  diagrams render with mermaid-cli 11.16. Labels drop commas and backticks, because C4 arguments are split on commas.
- **L3** shows the pipeline repository's parts that exist and the ekos-lakehouse commands acting on them. The source
  application's own decomposition stays the curated layout's page under `architecture/application/`.
- **Context diagram:** people from `[[owners]]`, consumers from `[[consumers]]` and the collected Superset dashboards
  (`lakehouse dashboards status --json`), other systems from `external-systems`. EKOS itself is shown as an external
  system. No LLM provider is drawn unless `external-systems` names one: lakehouse-docs does not know the model settings.
- **NFR** rows are ISO/IEC 25010 characteristics plus freshness and correctness. A target comes from `[nfr]` or a
  matching `[sla]` entry; availability and cost are "not measured" (no uptime probe, no cost data). The per-bronze-table
  section gives age at collection, health, reconciliation verdict and the planted control.
- **Capacity:** a full load reports the table's size, so growth is the change between runs. An incremental load
  reports the rows it appended, which is the growth itself.
- **Runbooks** are `operations/runbooks/bronze.md` (the load-and-build job) and `maintenance.md`. Maintenance writes no
  run report, so it says "not measured". The retry policy is read from `dagster/definitions.py`: the generated
  project has no `RetryPolicy`, so a failed asset waits for the next scheduled run. `operations/runbook.md` stays as a
  pointer page, like `architecture/decisions.md` in RFC 0296.
- **Security** moved out of `governance/pii-and-security.md` (its credentials table) and the architecture page's
  paragraph; both now link to `architecture/security.md`.
- **Backup and recovery:** Iceberg snapshots and time travel, the Trino statements to list, read and roll back
  snapshots, the retention read from the generated `maintenance.sql` (`expire_snapshots`), and `lakehouse reload`.
  RTO, RPO and DR are manual.
- **On the local iDempiere demo** (`idemsales`), the ledger holds no run fact (`lakehouse runs` and `status` are
  empty). Its runbook says "no run recorded in the evidence" and its NFR shows no measured freshness, until the
  pipeline runs with run reports and `collect` is run. The fixture's run history covers this part of "Done when".

