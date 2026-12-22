# RFC 0299: EKOS Data Platform program — CDC to a unified end-to-end product

> Filed in `ekos/docs/rfcs` on 2026-12-15 as RFC 0299 (drafted as 0270). The program's provisional
> numbers 0270–0291 were already taken in EKOS, so every provisional number in this document was
> shifted by +29 (0270 → 0299 … 0291 → 0320). References to other RFCs are unchanged.


Dec 15, 2026 · @Alexey · Draft for review, RFC numbers provisional

## Goal and end state

The program turns EKOS and ekos-lakehouse into one end-to-end data product: capture changes from operational databases, land them in an Iceberg lakehouse, transform and schedule them, govern and document everything, and serve it in Superset. EKOS stays the knowledge compiler in the middle: every component reads from and writes facts to the ledger.

The product ships as seven tools, built one at a time. Each tool is released with its RFC, documentation, a conformance or test suite, and a recorded demo before the next one is released. RFCs and spikes for the next tool run in parallel with the build of the current one.

| # | Tool | Replaces or matches | Core language |
| --- | --- | --- | --- |
| 1 | **ekos-cdc** with Oracle LogMiner | Debezium Oracle connector | Rust |
| 2 | ekos-cdc SQL Server | Debezium SQL Server connector | Rust |
| 3 | ekos-cdc MySQL / MariaDB, plus PostgreSQL adapter | Debezium MySQL and PostgreSQL connectors | Rust |
| 4 | **ekos-lakehouse, Rust-native stack** | Trino, Polaris, MinIO/SeaweedFS in the current stack | Rust |
| 5 | **ekos-flow** | Airflow / Dagster | Rust core, Python SDK kept |
| 6 | **ekos-govern** | Microsoft Purview | Rust, on the EKOS ledger |
| 7 | **EKOS Studio**: Superset integrated with all of the above | One product shell | Superset (Python) + EKOS console |

**In scope:** batch and log-based CDC, Iceberg medallion storage, SQL transformations (dbt-compatible), scheduling, lineage, catalog, glossary, classification, data quality, access policy, BI.

**Out of scope for this program:** streaming analytics (Flink-class), ML training and feature stores, a Rust rewrite of Superset itself, managed SaaS hosting. Once a source's connector is released, the lakehouse plan proposes CDC first where the source meets the prerequisites; the existing scheduled incremental loads (watermark and key-set diff, RFC 0192/0225) are the fallback and stay fully supported.

## Target architecture and principles

The rule is "Rust inside, standards outside": every component is Rust, and every boundary is an open protocol, so any piece can be swapped for its JVM or Python original and existing tools keep connecting.

1. **Control plane and data plane stay separate.** EKOS core never moves rows (RFC 0154, RFC 0190). ekos-cdc and the query engine are data-plane binaries; they report runs, offsets and checks to the ledger as facts.
2. **Compatibility is tested, not claimed.** Each tool has a conformance harness that runs the reference implementation (Debezium, Trino, Dagster) side by side on the same input and diffs the output. A tool is not released while the diff is non-empty, apart from listed, accepted differences.
3. **Every tool works alone and better with EKOS.** ekos-cdc must be useful to a team that never installs EKOS; with EKOS it gets source analysis, plans and lineage for free. This is the adoption path.
4. **Open protocols at every boundary:** S3 API, Iceberg table spec and REST catalog, Debezium event envelope on Kafka/NATS/HTTP, PostgreSQL wire protocol, Arrow Flight SQL, dbt `manifest.json`, OpenLineage, OpenTelemetry.
5. **Licences:** Apache 2.0 or MIT for everything shipped; no AGPL or source-available dependencies in the default bundle.
6. **Git stays the source of truth** for generated pipelines, workflows and policies, as in RFC 0190; byte-identical output for the same inputs.

| Layer | Today (RFC 0190 stack) | Target | Status of the Rust option |
| --- | --- | --- | --- |
| Change capture | Watermark + key-set diff via Trino | ekos-cdc (log-based) proposed first, scheduled loads as fallback | To build |
| Object storage | SeaweedFS | RustFS or any S3 | RustFS 1.0 GA (Sep 2026) |
| Iceberg catalog | Polaris | Lakekeeper, or a catalog embedded in ekos-lakehouse | Lakekeeper in production use |
| Load and query engine | Trino | DataFusion + iceberg-rust (Sail when a Spark API is needed) | iceberg-rust 0.10: writes, schema evolution |
| Gold marts | DuckDB file | DuckDB kept, or DataFusion: decision D4 | Both available |
| Transformations | dbt-trino, dbt-duckdb | dbt-compatible runner on DataFusion: decision D3 | To build or adopt |
| Orchestration | Dagster (generated) | ekos-flow | To build |
| Governance | EKOS docs, lineage, sign-off | ekos-govern | To build on the ledger |
| BI | Superset fork with EKOS Ask | EKOS Studio: Superset over Postgres wire / Flight SQL | Integration work |

*Diagram: Rust inside, open protocols at every boundary (target architecture · data plane and control plane)*

Rows move only down the left column. EKOS on the right never touches them: it plans, configures and records what each data-plane component did.

Sources: [RustFS overview](https://sealos.io/blog/what-is-rustfs/) (1.0 GA reported by Linuxiac, Sep 2026), [iceberg-rust 0.10](https://iceberg.apache.org/blog/apache-iceberg-rust-0.10.0-release/), [Lakekeeper](https://github.com/lakekeeper/lakekeeper), [Sail](https://github.com/lakehq/sail), [Supabase ETL](https://supabase.github.io/etl/).

## Roadmap and RFC index

Eight phases, one tool released per phase, about 12 to 15 months of calendar time with the overlap below. Durations are first estimates for Claude Code agents directed and reviewed by one person; Phase 1 will calibrate them.

The pipeline rule: while tool N is built, tool N+1 gets its RFC and a spike. A tool is released only when its definition of done is met (see that section).

RFC numbers start at 0299, the next free number in `ekos/docs/rfcs` on 15 Dec 2026; the range 0299–0320 is reserved for this program.

| Phase | RFC | Title | Repo | Estimate |
| --- | --- | --- | --- | --- |
| 0 | 0299 | Program charter, conformance policy, agent workflow | EKOS | 1–2 weeks |
| 0 | 0300 | ekos-cdc architecture: event model, Debezium envelope, offsets, sinks | ekos-cdc | in Phase 0 |
| 0 | 0301 | CDC conformance harness: Debezium side by side, event diff | ekos-cdc | in Phase 0 |
| 1 | 0302 | Oracle connector on LogMiner | ekos-cdc | 6–8 weeks |
| 1 | 0303 | CDC into bronze: Iceberg sink, ledger facts, lakehouse plan integration | ekos-lakehouse | in Phase 1 |
| 1 | 0304 | Incremental snapshots and signalling (Debezium signal table) | ekos-cdc | in Phase 1 |
| 2 | 0305 | SQL Server connector on CDC tables | ekos-cdc | 3–4 weeks |
| 3 | 0306 | MySQL and MariaDB connector on the binlog | ekos-cdc | 3–4 weeks |
| 3 | 0307 | PostgreSQL adapter on Supabase ETL | ekos-cdc | in Phase 3 |
| 4 | 0308 | Engine swap: Trino to DataFusion + iceberg-rust | ekos-lakehouse | 8–10 weeks |
| 4 | 0309 | Storage and catalog: RustFS, Lakekeeper or embedded catalog | ekos-lakehouse | in Phase 4 |
| 4 | 0310 | dbt-compatible model runner | ekos-lakehouse | in Phase 4 |
| 4 | 0311 | SQL endpoint: PostgreSQL wire and Arrow Flight SQL | ekos-lakehouse | in Phase 4 |
| 5 | 0312 | ekos-flow core: asset graph from the ledger, scheduler, runs | ekos-flow | 8–10 weeks |
| 5 | 0313 | ekos-flow workflows and editor (extends the YAML / React Flow decisions of 15 Dec 2026) | ekos-flow | in Phase 5 |
| 5 | 0314 | ekos-flow Python SDK, Dagster and Airflow DAG import | ekos-flow | in Phase 5 |
| 6 | 0315 | ekos-govern data map: sources, scans, estate inventory | ekos-govern | 8–10 weeks |
| 6 | 0316 | Catalog, business glossary, classification and sensitivity labels | ekos-govern | in Phase 6 |
| 6 | 0317 | Lineage: OpenLineage in and out, column level, impact | ekos-govern | in Phase 6 |
| 6 | 0318 | Data quality scores and access policies | ekos-govern | in Phase 6 |
| 7 | 0319 | EKOS Studio: Superset integration (auth, datasets, Ask, lineage) | ekos-studio | 6–8 weeks |
| 7 | 0320 | One console, one install: packaging, auth, upgrade | ekos-studio | in Phase 7 |

*Chart: One tool released every 4 to 10 weeks, about 54 weeks in all (program roadmap · 8 phases, estimated weeks)*

Phases 2 and 3 are built side by side and released one after the other; from Phase 4 on, each tool's RFC starts about four weeks before its build.

## Phase 1: ekos-cdc core and Oracle (RFC 0300–0304)

Phase 1 ships a single Rust binary, `ekos-cdc`, that reads Oracle changes through LogMiner and emits events a Debezium consumer cannot tell apart from Debezium's own. iDempiere on Oracle is the test bed and the demo.

### What "Debezium-compatible" means here

- **Configuration:** accepts Debezium connector property names (`topic.prefix`, `database.*`, `table.include.list`, `snapshot.mode`, `log.mining.strategy`, `decimal.handling.mode`, `message.key.columns`), so an existing Debezium config runs unchanged. The Debezium version to match is pinned in RFC 0300.
- **Events:** the same envelope (`before`, `after`, `source`, `op` = c/u/d/r, `ts_ms`, `transaction`), the same keys and tombstones, the same topic names (`<prefix>.<schema>.<table>`), the same logical types (`io.debezium.time.*`, `VariableScaleDecimal`, `ZonedTimestamp`), JSON with and without schemas. Avro with a schema registry comes later.
- **Oracle `source` block and offsets:** `scn`, `commit_scn`, `txId`, `user_name`, `redo_thread`, snapshot markers, schema history for DDL.
- **Metrics:** Debezium's metric names (for example `MilliSecondsBehindSource`) exported over OpenTelemetry / Prometheus instead of JMX.
- **Not in v1:** the Kafka Connect REST API, XStream (needs a GoldenGate licence), direct redo-log parsing.

### Subtasks

| ID | Subtask | Lane | Depends on |
| --- | --- | --- | --- |
| P1.1 | Spike: LogMiner from Rust (`oracle` crate on ODPI-C + Instant Client), test container, go / no-go in 3 days | VPS2 | — |
| P1.2 | `cdc-core`: event model, envelope and JSON serializers, golden tests against recorded Debezium events | A | RFC 0300 |
| P1.3 | Offsets and state store (file, PostgreSQL, ledger); restart and resume semantics | A | P1.2 |
| P1.4 | Transaction buffer: in memory with spill to disk, rollback discard, long transactions | B | P1.2 |
| P1.5 | Oracle snapshot: `AS OF SCN`, chunked and parallel per table, snapshot modes | B | P1.1 |
| P1.6 | Oracle streaming: LogMiner session loop, log switches, archived logs, RAC redo threads, DDL into schema history | B | P1.4, P1.5 |
| P1.7 | Oracle type mapping to Debezium logical types, LOBs opt-in, decimal handling modes | C | P1.2 |
| P1.8 | Sinks: JSON lines, Kafka, HTTP (Debezium Server compatible), NATS | C | P1.2 |
| P1.9 | Conformance harness (RFC 0301): Debezium and ekos-cdc on the same database, event-by-event diff; scenario library | VPS2 | P1.2 |
| P1.10 | Iceberg bronze sink and ledger facts (RFC 0303); `_ekos_op` and `_ekos_source_lsn` = `commit_scn` | D | P1.3 |
| P1.11 | EKOS integration: the plan proposes CDC first when the prerequisite check passes, incremental otherwise, with the evidence; load mode `cdc` in the lakehouse plan, generated ekos-cdc config, prerequisite checker that writes a DBA script (supplemental logging, ARCHIVELOG, grants) for the operator to run | D | P1.10 |
| P1.12 | Incremental snapshots and signal table (RFC 0304) | B | P1.6 |
| P1.13 | Performance run: events per second, lag, memory, against Debezium on the same host | VPS2 | P1.6, P1.9 |
| P1.14 | Documentation, migration guide from Debezium, demo video | Docs | P1.13 |

### Conformance scenarios (minimum)

Insert, update, delete per Oracle type; a 50-statement transaction; rollback; a transaction open across a log switch; a long transaction over the buffer limit; NULLs and Unicode; a table without a primary key using `message.key.columns`; `ALTER TABLE ADD COLUMN` mid-stream; a 10-million-row snapshot; kill -9 during streaming and during snapshot, then resume with no lost event and no duplicate in bronze.

### Exit

On iDempiere: an invoice created, changed and deleted in the iDempiere UI appears in Kafka and in bronze, the conformance diff is empty apart from listed differences, reconciliation V1–V3 against Oracle is green, and the resume tests pass.

## Phases 2 and 3: SQL Server, MySQL and PostgreSQL (RFC 0305–0307)

Once `cdc-core` is stable, each new database is a connector: a snapshot reader, a change reader, a type map, an offset shape and a conformance run. Phases 2 and 3 can be built side by side by two lanes and released one after the other.

|  | SQL Server (Phase 2) | MySQL / MariaDB (Phase 3) | PostgreSQL (Phase 3) |
| --- | --- | --- | --- |
| Change source | SQL Server CDC change tables (`sp_cdc_enable_db`, `sp_cdc_enable_table`, SQL Server Agent) | Row-based binlog (`binlog_format=ROW`, `binlog_row_image=FULL`), GTID when on | Logical replication, `pgoutput`, publication and slot |
| Rust building block | `tiberius` driver | `mysql_async` binlog stream; DDL parsed with `sqlparser-rs` | Supabase ETL crates |
| Offset shape (Debezium) | `change_lsn`, `commit_lsn`, `event_serial_no` | binlog file and position, GTID set, `server_id` | `lsn`, `txId` |
| Snapshot | Snapshot isolation or locking modes | Consistent read with a short global or table lock, `snapshot.locking.mode` | Exported snapshot of the slot |
| Hard parts | A schema change needs a new capture instance; Agent must run; Azure SQL tiers | MariaDB GTID differs from MySQL; DDL from query events builds the schema history | Before images need `REPLICA IDENTITY FULL`; slot growth when the consumer stops |
| Test bed | SQL Server 2022 Linux container + AdventureWorks | MySQL 8.4 and MariaDB 11 containers + Sakila | iDempiere PostgreSQL (existing) |

### Subtasks per connector

1. Spike on the change source and the driver, go / no-go in 2–3 days (VPS2).
2. Snapshot reader on the shared snapshot framework from P1.5.
3. Change reader into the shared transaction buffer from P1.4.
4. Type map to Debezium logical types, golden tests.
5. Prerequisite checker in EKOS that writes the DBA script (enable CDC, binlog settings, publication, grants).
6. Conformance run with the Phase 1 scenario library plus the database's own cases.
7. Performance run against Debezium on the same host.
8. Documentation page, migration guide from Debezium, demo.

### Exit

The same end-to-end demo as Phase 1, one per database, each with an empty conformance diff. After Phase 3, EKOS offers `cdc` as a load mode for all four databases in the lakehouse plan.

## Phase 4: Rust-native ekos-lakehouse (RFC 0308–0311)

Phase 4 swaps the JVM and Go components under the existing pipeline for Rust ones, behind the engine seam that already exists (`EngineReader`, the dialect registry, three-engine agreement tests). The pipeline repository a user owns does not change; the same plan runs on either stack until the old one is retired.

### Subtasks

| ID | Subtask | Depends on |
| --- | --- | --- |
| P4.1 | Spike: Iceberg row-level deletes, `MERGE` and compaction in iceberg-rust; list what is missing and decide: contribute upstream, or copy-on-write overwrite in v1 | — |
| P4.2 | `DataFusionReader` and guarded executor; `Dialect::DataFusion` in sqlgen and migrate-validate with golden and live agreement tests (PostgreSQL / Trino / DataFusion / Rust) | P4.1 |
| P4.3 | Bronze and silver generators emit DataFusion SQL; reconciliation V1–V3 through the new reader | P4.2 |
| P4.4 | Storage on RustFS (any S3 stays supported); catalog on Lakekeeper or embedded (decision D2) | — |
| P4.5 | dbt-compatible runner: reads a dbt project (models, `ref`, `source`, tests, a macro subset through `minijinja`), runs on DataFusion, writes `manifest.json` and `run_results.json` that EKOS's dbt analyzer already reads (decision D3) | P4.2 |
| P4.6 | SQL endpoint: PostgreSQL wire (`pgwire`) and Arrow Flight SQL, read-only roles, so Superset, DBeaver and BI tools connect with standard drivers | P4.2 |
| P4.7 | Table maintenance: snapshot expiry, compaction, orphan-file removal on a schedule | P4.1 |
| P4.8 | Packaging: one `ekos-lakehouse` binary plus an optional compose file with RustFS and Lakekeeper; footprint measured against today's stack | P4.3–P4.7 |
| P4.9 | Demo and docs: iDempiere end to end on the Rust stack, reconciliation green, RAM / start-up / run time side by side with the Trino stack | P4.8 |

### Exit

The iDempiere pipeline (bronze, silver, gold, Superset) runs with no JVM in the stack, and the same commit runs green on the Trino stack too.

## Phase 5: ekos-flow, the orchestrator (RFC 0312–0314)

ekos-flow replaces the generated Dagster project. It differs from Airflow and Dagster in one way: nobody writes the asset graph. EKOS derives it from the ledger (sources, bronze, silver, marts, dashboards and their lineage), and people add only schedules, sensors and policies.

**Amended by the Phase 5 plan (2026-12-20) and RFC 0312:** the graph is derived from the approved plan and the
generated pipeline repository at a commit; the ledger's lineage cross-checks and explains the edges, it does not
define them. Time partitions are not in v1. The plan's subtasks P5.1–P5.23 replace the list below; RFC 0312–0314
hold the design.

### Scope v1

- **Assets and runs:** an asset per table or mart from the ledger; materialisation, partitions, backfills, retries, concurrency pools, a run queue.
- **Triggers:** cron schedules, freshness policies ("this mart at most 1 hour old"), sensors on CDC lag, file arrival and upstream materialisation.
- **Executors:** local process first; container and Kubernetes job later (reusing the cloud targets already decided for EKOS core).
- **Workflows:** the YAML workflow files and React Flow editor decided on 15 Dec 2026 ("all of" and "any of" joins, free SQL step, several workflows per pipeline, approval off by default) become ekos-flow's authoring layer.
- **Facts and signals:** every run is a ledger fact (RFC 0190 run facts); OpenLineage events out; alerts through the RFC 0253 channels; OpenTelemetry metrics.
- **Python:** a small Python SDK for custom steps (run as subprocesses); import of Dagster asset definitions and of serialised Airflow DAGs, so teams can move in steps.

### Subtasks

| ID | Subtask | Depends on |
| --- | --- | --- |
| P5.1 | RFC 0312: state model (assets, runs, events), state store on PostgreSQL or SQLite, scheduler loop, crash recovery | Phase 4 RFCs |
| P5.2 | Asset graph from the ledger; diff against the deployed graph on every `generate` | P5.1 |
| P5.3 | Schedules, freshness policies, sensors (CDC lag reads ekos-cdc metrics) | P5.1 |
| P5.4 | Local executor, logs, retries, pools; container executor | P5.1 |
| P5.5 | YAML workflows and the editor in the console | P5.2 |
| P5.6 | Conformance against Dagster: the iDempiere pipeline run by both, same materialisations, same order constraints, same failures on planted defects | P5.4 |
| P5.7 | Python SDK; Dagster and Airflow import | P5.4 |
| P5.8 | Docs, migration guide from Dagster, demo | P5.6 |

### Exit

The iDempiere pipeline, CDC sources included, runs on ekos-flow with Dagster removed, and a planted source change pauses only the affected assets as RFC 0260 requires.

## Phase 6: ekos-govern, a Purview analogue (RFC 0315–0318)

**Amended by the Phase 6 plan (2026-12-21) and RFC 0315 (2026-12-22):**
- Microsoft is retiring Purview's data governance: no new accounts, and support ends 12 Nov 2027
  (`docs/plans/ekos-govern-purview.md`). Purview is therefore a checklist, not a product to resemble, and the phase
  is framed as a governance catalog generated from evidence, with a one-time import from Purview.
- The P6.1 inventory (`docs/plans/ekos-govern-inventory.md`) found the glossary empty, no owner named and no review
  decided on either estate, and found much governance content in lakehouse-docs pages rather than in the ledger.
  RFC 0315–0318 plan for that. The plan's subtasks P6.1–P6.24 replace the list below.

Most of what Microsoft Purview does, EKOS already compiles: sources, meanings, lineage, sign-offs, PII decisions and documentation. Phase 6 turns that into a governance product with Purview's main surfaces, and with one thing Purview lacks: every catalog entry carries its evidence (code, documentation, data) and who approved it.

| Purview area | ekos-govern | Built from |
| --- | --- | --- |
| Data Map, scans | Estate inventory of databases, lakehouse tables, pipelines, dashboards, code repos; scheduled rescans | EKOS compile, source plugins, data profiling |
| Unified Catalog, search | Search and asset pages with owners, descriptions, freshness, usage | Ledger, generated docs (source passports) |
| Business glossary | Terms with definitions, owners, approval and history; terms linked to columns and measures | Resolved terms from requirements, sign-off |
| Classification, sensitivity labels | PII and sensitivity detection, labels per column, masking rules | Profiling + code evidence, existing silver masking |
| Lineage | Column-level lineage from source column to chart, OpenLineage in and out | Ledger lineage, sqlgen, dbt analyzer, ekos-flow runs |
| Data quality | Rules, scores per asset and domain, trends | dbt tests, reconciliation V1–V3, planted controls |
| Data products | Marts published as products with a spec, SLA, owner and approvals | Specification page, gold approvals |
| Access policies | Policies authored once, enforced in the catalog and the SQL endpoint | Lakekeeper or embedded catalog, ekos-lakehouse SQL endpoint |
| Estate health | Coverage, unowned assets, stale docs, open questions | Ledger queries, Superset dashboards |

### Subtasks

1. RFC 0315 data map: what an "asset" is across code, database, lakehouse and BI; scan scheduling on ekos-flow.
2. RFC 0316 catalog, glossary and classification: data model in the ledger, review flow reusing sign-off, label propagation along lineage.
3. RFC 0317 lineage: OpenLineage producer and consumer, column level, impact view shared with RFC 0260 proposals.
4. RFC 0318 quality and policies: score model, policy language, enforcement in the SQL endpoint, audit facts.
5. Console pages: Catalog, Glossary, Lineage, Quality, Policies, Estate health.
6. Exports: the existing docs pipeline (Confluence, Azure DevOps Wiki, GitHub Wiki), RDF/SPARQL and Apache Ossie stay the machine-readable outputs.
7. Demo on iDempiere: find "revenue", see its definition, approver, lineage to the dashboard, its PII-free status and quality score; change the definition and watch the impact.

### Exit

A data steward can answer "what is this, where does it come from, who approved it, is it good, who may see it" for every iDempiere mart from one screen, with the evidence one click away.

## Phase 7: EKOS Studio, the unified product (RFC 0319–0320)

EKOS Studio is the EKOS console (web and the EKOS.DEV desktop app) as the one shell, with CDC, lakehouse, flow and governance as its modules and Superset embedded as the BI module. Superset stays Python; the fork stays as small as possible, using Superset's own extension points (security manager, Jinja context, embedded SDK with guest tokens, REST API) rather than patches, and is rebased on each Superset release.

### Integration points

| Area | What the user gets | Mechanism |
| --- | --- | --- |
| Sign-in | One sign-in for console and Superset | OIDC for both; roles mapped from ekos-govern |
| Datasets | Gold marts appear as Superset datasets with descriptions, metrics and owners | Generated from the ledger through Superset's API |
| Ask (AI) | Natural-language questions checked by EKOS before they run (exists) | EKOS MCP, SQL checks L001–L014 |
| "Where does this number come from" | A lineage and definition panel on every chart | ekos-govern lineage and glossary |
| Dashboard state | Healthy, late or change-pending shown on the dashboard (RFC 0258) | ekos-flow and RFC 0260 states |
| Charts in lineage | Charts and dashboards are assets in the catalog and in impact lists | Superset metadata read back into the ledger |
| Row-level security | Policies written once in ekos-govern apply in Superset | Synced to Superset RLS and enforced in the SQL endpoint |
| Navigation | Sources → CDC → Lakehouse → Flow → Govern → BI in one menu | Console shell, Superset embedded |

### Subtasks

1. RFC 0319: list every change in the current Superset fork; move each to an extension point or upstream PR; define the rebase policy.
2. OIDC sign-in and role mapping.
3. Dataset and metric sync from the ledger; chart metadata back into the ledger.
4. Lineage panel and dashboard state in Superset.
5. RLS sync from ekos-govern policies.
6. RFC 0320: one install (compose, Helm, the Azure Marketplace customer-managed offer), versioned together, one upgrade command.
7. The end-to-end demo below.

### Exit: the end-to-end demo

Oracle iDempiere: a CFO's question becomes a spec; EKOS analyses the source; ekos-cdc streams changes; the Rust lakehouse builds bronze, silver and gold; ekos-flow keeps it fresh; ekos-govern shows definitions, lineage, quality and access; Superset answers the question. An ERP change then flows through as a reviewed proposal. No JVM in the data path, one install.

## Parallel execution: agents, machines, coordination

Work runs in up to four implementation lanes plus a conformance lane, each a Claude Code session in its own git worktree, coordinated by one main session that owns the plan. Lanes never share a crate at the same time, and interfaces are frozen in the RFC before lanes start.

### Machines

| Machine | Role | Suggested size |
| --- | --- | --- |
| Workstation (existing) | Human review and approval, RFC sign-off, console UI checks, demo recording | — |
| VPS-A (build) | Implementation lanes A–D, `cargo` builds and unit / golden tests, headless Claude Code sessions as `demo/headless.sh` already runs them | 8+ vCPU, 32 GB RAM, NVMe |
| VPS-B (database farm) | Oracle, SQL Server, MySQL, MariaDB, PostgreSQL, Kafka and reference Debezium; conformance and performance runs, nightly | 8 vCPU, 32 GB RAM (Oracle and SQL Server need several GB each) |

### Agent roles (`.claude/agents`)

| Role | Does | Model tier |
| --- | --- | --- |
| Coordinator (main session) | Splits RFC subtasks into issues, assigns lanes, merges, writes the daily status | Strongest |
| RFC writer | Drafts RFCs from this plan and the code; English, RFC-first as in the repo | Strongest |
| Implementer A–D | One subtask at a time in its worktree; tests first from the RFC's test list | Mid |
| Conformance runner | Drives VPS-B: starts databases and Debezium, runs scenarios, posts the diff to the PR | Small |
| Reviewer | Fresh-context review of each PR against the RFC; has not seen the implementation session | Strongest |
| Docs writer | Docs pages, migration guides, devlog entries | Mid |
| Demo producer | Script, screenshots and the narrated video with the existing demo-video skill | Mid |

### Rules

1. No implementation before the user approves the RFC; spikes are time-boxed (2–3 days) and end in a written go / no-go.
2. Each subtask = one GitHub issue (`P1.6` style IDs from this plan) = one branch and worktree = one PR.
3. Shared crates change additively only, and existing suites stay green (the rule already in RFC 0190).
4. Merge gate: fmt, clippy, unit and golden tests, the reviewer agent's approval, and the user's approval for public interfaces (event format, config keys, CLI, MCP tools).
5. Conformance runs nightly on VPS-B and on demand from a PR; a red diff blocks release, not merge.
6. Every merged PR adds a devlog line; the coordinator's daily status lists done, in progress, blocked and the decisions waiting for the user.

### Repositories

A new public repo `alexeyban/ekos-cdc` (MIT, like EKOS and ekos-lakehouse) holds the CDC crates and binary; ekos-lakehouse consumes them as crates. ekos-flow, ekos-govern and ekos-studio start as workspaces inside ekos-lakehouse and split out only if they get their own users (decision D6).

## Definition of done per tool

A tool is released when every item below holds; the coordinator checks the list and the user signs it off.

- [ ] RFCs merged with their open questions closed or listed
- [ ] Unit, golden and live tests green in CI
- [ ] Conformance diff against the reference implementation empty, apart from listed, accepted differences
- [ ] Performance numbers measured on VPS-B and published next to the reference's
- [ ] Works standalone (without EKOS) and inside EKOS, both shown in the docs
- [ ] Documentation: quick start, configuration reference, migration guide from the tool it replaces, troubleshooting
- [ ] Demo: real runs only, screenshots plus a narrated video in the established style, published on YouTube and in the repo
- [ ] Release: tagged binary and container image, changelog, devlog, ekos.dev page, LinkedIn / X post with accurate claims only
- [ ] Ledger: the tool's runs and state are visible as facts in the EKOS console

## Risks and open decisions

### Decisions for the user

| ID | Decision | Options | Proposed default |
| --- | --- | --- | --- |
| D1 | Oracle access from Rust | `oracle` crate on ODPI-C with Oracle Instant Client installed by the user; or a container image that bundles Instant Client (check Oracle's redistribution terms) | Decided 15 Dec 2026: Oracle Instant Client, installed by the user; a bundled image only if Oracle's terms allow |
| D2 | Iceberg catalog | Lakekeeper as a separate service; or a catalog embedded in ekos-lakehouse (iceberg-rust SQL catalog) | Lakekeeper in Phase 4, embedded as a later "single binary" mode |
| D3 | Transformation runner | Own dbt-compatible runner on DataFusion; dbt Fusion (check its licence); keep dbt-core in Python | Own runner for EKOS-generated models, dbt-core kept as fallback |
| D4 | Gold marts | DuckDB file (C++, works today); DataFusion + Iceberg | Keep DuckDB in Phase 4; revisit after |
| D5 | Kafka client | `rdkafka` (wraps librdkafka, mature); pure-Rust `rskafka` (simpler build, fewer features) | `rdkafka` |
| D6 | Repositories | ekos-flow, ekos-govern, ekos-studio as separate repos or workspaces in ekos-lakehouse | Workspaces first |
| D7 | Default load mode | CDC by default where prerequisites are met; scheduled incremental by default, CDC opt-in | Decided 15 Dec 2026: EKOS proposes CDC first where the prerequisites are met; scheduled incremental is the fallback. The operator still approves the mode in the extraction plan |

### Risks

| Risk | Effect | Mitigation |
| --- | --- | --- |
| Scope: each tool matches a product that a full team maintains | Phases slip, quality drops | Narrow v1 scopes, iDempiere as the one reference estate, conformance as the bar |
| Oracle edge cases (RAC, LOBs, long transactions, log switches) | Phase 1 runs long | Spike first; scenario library from day one; RAC and LOBs can move to v1.1 |
| iceberg-rust gaps in row deletes, `MERGE`, compaction | Silver merge and maintenance blocked on DataFusion | P4.1 spike; copy-on-write fallback; contribute upstream |
| Superset fork drift | Upgrades get expensive | Extension points over patches; rebase every release |
| Agent-written code nobody fully read | Hidden defects | Reviewer agent with fresh context, conformance diffs, the user approves public interfaces |
| Market buys compatibility, not Rust | Little interest | Lead with "drop-in for Debezium, one binary, a fraction of the RAM", measured numbers only |
| Public claims ahead of facts | Reputation | Benchmarks and comparisons published only from recorded runs, per the existing accuracy rules |
