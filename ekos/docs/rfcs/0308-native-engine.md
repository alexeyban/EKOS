# RFC 0308: the native lakehouse engine — DataFusion and iceberg-rust in place of Trino

**Status:** accepted (2026-12-19, by the owner).
**Program:** RFC 0299 (Data Platform), Phase 4, subtasks P4.5–P4.11. The Phase 4 plan of 2026-12-19 calls
this "RFC 0279"; that number was taken, and RFC 0299 had reserved 0308–0311.
**With:** RFC 0309 (catalog and storage), RFC 0310 (silver runner), RFC 0311 (SQL endpoint).
**Evidence:** the spikes P4.1–P4.3 in `ekos-lakehouse/spikes/native-engine` (README there: how each number
was measured).

## 1. Problem

The lakehouse data plane is Trino, Polaris and SeaweedFS. Phase 4 lets a project choose `engine = "native"`
and build the same tables from the same approved plan with no JVM. The `trino` profile stays. Equality of
table contents is the acceptance test, not code review.

## 2. What the spikes found

1. **iceberg-rust 0.11 can do what we need without a fork, but not through its own actions.** Its public
   transaction has `fast_append`, snapshot expiry, add and drop column. It has no overwrite, row-delta or
   rewrite action, and the traits to add one are private. Its manifest writers, manifest list writer,
   `TableUpdate` and `TableRequirement` are public. A snapshot assembled from those and sent to the catalog's
   commit endpoint works: copy-on-write, position deletes, full replace, compaction, widening and renaming a
   column. Trino 483 and Spark 4.0.1 (Iceberg 1.10.1) read every such table equal, row by row, also with
   filters on keys and partitions; iceberg-rust reads what Trino's `MERGE`, `DELETE` and `optimize` wrote.
2. **The plan's premise about silver was wrong.** It says silver upserts by key with a `MERGE` on Trino. Every
   generated silver and gold model is `materialized='table'`: 857 + 39 of 896 in the iDempiere repository. Row
   changes are needed only for opt-in history (dbt snapshots, RFC 0227) and for models translated from Pentaho
   and Talend (`incremental`, `merge`). So replacing a table's contents is the main path, and it is the simplest one.
3. **The generated SQL gives the same tables.** On iDempiere's 849 bronze tables (183,562 rows): silver 849 of
   849 equal, gold 4 of 4, the load expressions 849 of 849, by `EXCEPT ALL` both ways plus column names and types.
   Row checksums (tier V3) agree on 849 of 849.
4. **That does not mean the engines agree.** Of 53 expressions chosen from the plan's list of risks, 27 differ.
   iDempiere's SQL does not use them in a way that shows. Another estate's will (§5).

## 3. Decisions

1. **Versions are pinned as one set:** iceberg 0.11.0, DataFusion 54.2, Arrow 58, datafusion-postgres 0.18,
   datafusion-flight-sql-server 0.4.18. It is the newest set that agrees: iceberg-datafusion 0.11 needs
   DataFusion 54 while DataFusion is at 56 and datafusion-postgres 0.19 at 55. They move together, when
   iceberg-datafusion does.
2. **Crate `lakehouse-engine` in ekos-lakehouse**, behind our own traits (`Catalog`, `Commit`, `Storage`), so an
   iceberg-rust upgrade touches one crate.
3. **Its own binary, `ekos-lake`** (N4, decided by the owner), with `load`, `run`, `serve`, `maintain` and `query`. The plan preferred
   one binary if its size allows. The spike's is 152 MiB stripped (41 MiB compressed), beside `ekos-lakehouse`'s
   182 MiB, and the endpoint and the loads run where the control plane need not be installed.
4. **`NativeReader` implements `EngineReader`** in a light crate, `lake-client`, that talks to an `ekos-lake`
   process over JSON lines. The control plane links neither DataFusion nor iceberg-rust. The dialect is `Dialect::Registered` (RFC 0255), as for DuckDB:
   no change in EKOS core. The spike's canonical form passes the conformance kit: 31 cases, 4 hashes, buckets.
5. **Iceberg format version 2** (N5).

## 4. Writing

### 4.1 Strategies

| Strategy | For | How |
| --- | --- | --- |
| `append` | bronze | `fast_append` |
| `replace` | full loads, `table` models | one snapshot: every live file removed, new files added |
| `merge_on_read` | `merge` models, history | position deletes plus an append |
| `copy_on_write` | the same, when most files are touched | rewrite the files that hold the keys |

**Equality deletes are never written.** They are the cheapest to write and iceberg-rust cannot read them at
size. 20,000 rows upserted into 2,000,000:

| | Write | Read afterwards, iceberg-rust |
| --- | --- | --- |
| position deletes | 1.16 s | 1.04 s |
| copy-on-write | 2.11 s | 0.97 s |
| full replace (rows already in memory) | 0.86 s | 1.00 s |
| equality deletes | 0.05 s | **34.05 s** |

The plan records the strategy of each table with its reason, like a load mode.

### 4.2 Commit rules

- A change is staged on a loaded table. After a conflict an **append** is staged again on the new state. A
  **compaction** is staged again only when every snapshot since its base is an append; otherwise it would bring
  back rows another writer deleted. **Every other change** (replace, merge, copy-on-write) is not retried: its
  step runs again from the read, because rows appended meanwhile may hold the same keys.
- Compacted files keep the data sequence number of the snapshot they were read from, so a later delete still
  applies to them (tested).
- An unknown outcome (timeout, 5xx) is not a failure: load the table and look for the snapshot id before retrying.
- Files of a refused commit are deleted.

### 4.3 Reading after a schema change

iceberg-rust scans with the schema the current snapshot was written with; Trino and Spark use the table's
current one. A column added by `lakehouse sync` would be missing until the next load. The engine loads a table
with its current snapshot naming the current schema (in memory). A test fails when upstream changes this.

### 4.4 Maintenance

Expiry is upstream's action, and it only edits metadata. `maintain` deletes the files that are no longer
reachable, compacts by a target size, and removes orphans older than the retention. `FileIO` cannot list a
prefix, so orphan removal needs its own listing through the storage layer: the one part of maintenance the
spike has not proven.

**As built (2026-12-20).** A change of rows is one query that gives each new row with the file and place of the version
it replaces, or with none (`rewrite.rs`). The table is written anew when a third or more of its rows change. `ekos-lake
maintain` compacts, expires and removes orphans; the listing it needs is `opendal`'s. It was run on S3 and on 1,698 tables,
Trino's among them, where it found the one file planted and no other.

## 5. SQL

Two parts, because the text of a statement does not show its types (amended 2026-12-19, P4.6):

- **The dialect** (`lake-sql`) rewrites a Trino query by a whitelist and refuses a construct without a rule, by
  name. Hand-written and translated SQL goes through it too.
- **The engine's functions** (`ekos_add`, `ekos_to_bigint`, `ekos_text`, `ekos_sum`, …) see the types and give
  Trino's value, Trino's result type and Trino's errors.

Trino's answers to 199 expressions, with their types, and its result types for 1,445 pairs of numbers are
recorded in the repository, and a test without Trino holds the engine to them. One of the 199 fails where Trino
answers (an exponent in a text cast to a decimal); none gives another answer.

| Topic | Trino | DataFusion | Rule |
| --- | --- | --- | --- |
| Quoted identifiers | folded to lower case | kept | rendered in lower case |
| `timestamp with time zone` | keeps the zone | a plain timestamp when the session has no zone | session zone `+00:00` |
| Literals `1`, `1.50` | `integer`, `decimal(3, 2)` | `bigint`, double | typed where the type can reach a column |
| Arithmetic | own decimal scales, an error on overflow | other scales, integers **wrap** | `ekos_add` … `ekos_mod` |
| `sum`, `avg` | `bigint` or `decimal(38, s)`; `decimal(p, s)` | other types, `sum` wraps | `ekos_sum`, `ekos_avg` |
| Cast to an integer of 2.5 | 3 | **2** | `ekos_to_bigint`, `ekos_to_integer` |
| A double cast to a decimal | from its shortest text: 1.005 → 1.01 | from its binary value: 1.00 | `ekos_exact` first |
| Cast to text | `2024-01-02 03:04:05.120000`, `1.2E6` | `…T…`, `1200000.0` | `ekos_text` |
| `concat`, `greatest` with NULL | NULL | the NULL is skipped | `ekos_concat`, a `CASE` |
| `trim`, `upper`, `lower` | 25 blank characters; one character for one | the space only; `ß` → `SS` | `ekos_trim`, … |
| `LIKE` backslash | a plain character | an escape | doubled in the pattern |
| `regexp_replace` | all matches; `\d` is ASCII | the first; Unicode | flag `g`, classes spelled out |
| `date_trunc` of a date | a date | a timestamp | `ekos_date_trunc` |
| `NULL` order | last | first when descending | written on every `ORDER BY` |
| `row_number` | `bigint` | unsigned | cast |

**A table's schema comes from the planned query.** A DataFusion `DataFrame`'s own schema is the one before types
are coerced, and says `integer` for `CASE WHEN … THEN 1 ELSE 2.5 END`.

Coverage: 5,450 of the 5,452 queries generated for iDempiere and Dolibarr (the two others load Oracle's own
`…$…` tables), and 8,077 of 11,772 in the Pentaho and Talend corpora. What those lack — `UNNEST`, `sequence`,
`parse_datetime`, arrays, snapshots — is the second release step.

**Casts in conditions (2026-12-20).** iceberg-datafusion 0.11 drops a cast, and half of an `AND` under a `NOT`, from
the condition it gives the scan; DataFusion 54.2 moves a cast that loses digits to the literal. Either way rows that
match are not read. The scan gets only columns compared with literals, and a cast that loses something is a function.

**`IS DISTINCT FROM` (2026-12-20).** sqlparser 0.62 takes all that follows for its right side, `AND` and `OR` too. Each
statement is put right after it is parsed.

## 6. Loading

`load` replaces `INSERT … SELECT` from a Trino source connector.

- ekos-cdc's `cdc-read` reads one table of Oracle, SQL Server, MySQL / MariaDB or PostgreSQL, with a projection and a
  predicate, streamed. The connectors' own snapshots use the same decoding, so a table has the same types
  whether it is loaded or captured.
- Types come from the approved plan. Values are converted straight to them by the code the CDC sink uses
  (`cdc-arrow`); the plan's Trino load expressions are not run.
- A full load's new columns and rows are one snapshot. An incremental load first adds, widens and renames columns
  as approved, and refuses a type the loaded rows cannot take.
- A read that fails, or ends without saying so, commits nothing.
- Deletes: `lakehouse deletes` decides (bucketed key diff, mass-delete guard, facts, RFC 0225) with either engine,
  and `ekos-lake tombstone` writes the marks, its keys on standard input. A key-set table, which the Trino profile
  diffs unguarded in `deletes.sql`, takes the guarded diff here.

## 6a. Steps and orchestration (as built, 2026-12-20, P4.18)

- `lakehouse load`, `build` and `maintain` are the steps. The control plane decides what runs, starts `ekos-lake`, looks
  for deletes, compares with the source and records; a table that fails leaves the others done. They have exit codes and
  JSON lines, so any scheduler can call them.
- The generated Dagster code for a project with native silver calls them and nothing else. Bronze is one step and silver
  another, with one asset a table and the Trino profile's asset keys. The Trino profile's code is unchanged.
- **Nothing in a run asks Trino.** The plan needs the type a Trino connector gives each column; that is a rule for each
  engine now, held to Trino's recorded answers. A plan made without Trino is the same file as one made with it.
- A step holds a shared lock of the pipeline repository, and maintenance holds it alone.
- Oracle's client corrupts memory when threads connect together: connections are made one at a time.

**The profile (P4.19).** `engine = "native"` in `[extensions.lakehouse]` stands for the native bronze and silver and
DuckDB marts. `lakehouse switch native|trino` changes a built project: the deployed plan is rendered for the other engine,
SQL that people wrote is translated (and taken from git on the way back), Trino's marts are proposed again for DuckDB.
Without `--apply` it is done and checked on a clone. `generate` and `sync` refuse a project whose setting and repository
disagree. The tables are not touched: the next run goes on from them.

**Packaging (P4.20).** One image (`deploy/image`), a Helm chart (`deploy/helm/ekos-lakehouse`), static programs for x86_64
Linux, and `lakehouse install --engine native`. The Azure Marketplace offer is RFC 0320's and does not exist yet.

## 7. Limits and order

Single node, with a memory limit and spill to disk. The measured table sizes go in the docs.

Release in two steps (N2): loads, dialect, `query` and the endpoint; then silver and maintenance. Because
silver is `replace`, the second step is smaller than planned. Merge and history follow it, gated by the Pentaho
and Talend verification runs, which are the only estates that use them.

## 7a. Equivalence (as built, 2026-12-21, P4.21–P4.22)

`tools/equivalence` in ekos-lakehouse compares what the two profiles built from one source by one plan: definitions,
V1–V3 with each engine on its own build and crossed, every column row by row, a planted change, and the marts. Pagila,
LedgerSMB, iDempiere on PostgreSQL (full, and incremental by the application's `updated`) and on Oracle, and Dolibarr with
ekos-cdc: every table equal, apart from load times, run ids, the source's log position, and the history of a table with no
column that says when a row changed. Each difference is listed with its reason, awaiting a reviewer. The runs found that
PostgreSQL's `YYYY` writes 1 BC as AD 1 (fixed in `migrate-validate`, with `GROUP BY 1` for a table that has a column
`bucket`), and gaps in ekos-cdc's and ekos-lake's readers, all fixed (lakehouse devlog_74).

## 7b. Measured (2026-12-21, P4.23)

One machine (12 threads, 62 GB), each profile with the other's services stopped, iDempiere's 900 tables: a first build
in 7 min 34 s at 3.8 GB peak and 1,136 CPU-seconds, against 2 h 53 min, 6.8 GB and 38,718 CPU-seconds on the trino
profile, whose cost is one Dagster process per table; at rest 0.8 against 3.6 GB; a first table scan 1.0 s after the
services start, against 18.5 s. Dashboard queries through the endpoint are within a factor of 2.4 of Trino's either
way; TPC-H SF1 returns the same rows for all 22 queries (lakehouse devlog_75).

## 7c. Phase 4 closed (2026-12-21, P4.24)

The migration guide is ekos-lakehouse `docs/migrating-to-native.md`. The Dolibarr estate of Phase 3 was switched on
camera from Trino to the native profile and run end to end (lakehouse devlog_76). Exit criteria: the reference estates
build on the native profile (devlog 74); equivalence apart from listed differences that await a reviewer; reconciliation
green with the control on every native project; no JVM, measured and written up (devlog 75); the endpoint read by psql,
Superset and DBeaver's queries, not yet by DBeaver itself; maintenance on its schedule; documentation, guide and demo.

## 8. Not verified yet

The loader on sources other than the five estates of §7a; partitioned tables larger than the spike's;
commits from two machines; spill; orphan removal; gold on more than 13 rows. Peak memory and times: §7b.
