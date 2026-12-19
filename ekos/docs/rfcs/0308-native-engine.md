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

## 5. SQL

`Dialect::DataFusion` for the generators. Statements are explicit where the engines differ:

| Topic | Trino | DataFusion | Rule |
| --- | --- | --- | --- |
| Quoted identifiers | folded to lower case | kept | rendered in lower case; every generated statement fails otherwise |
| `timestamp with time zone` | keeps the zone | a plain timestamp when the session has no zone | session zone `+00:00`; pinned by a test |
| Cast to integer of 2.5 | 3 | **2** | `round` first |
| `bigint` overflow | error | **wraps** | checked arithmetic where a sum can reach it |
| `concat('a', NULL)` | NULL | `a` | `\|\|` |
| `greatest(1, NULL, 3)` | NULL | 3 | explicit `CASE` |
| `LIKE` backslash | a plain character | an escape | explicit `ESCAPE` |
| `'1' = 1` | error | true | explicit cast |
| Decimal division, `avg` | other scale and digits | | explicit result type |
| `regexp_replace` | all matches | the first | flag `g` |
| Timestamp or double as text | `2024-01-02 03:04:05.120000`, `1.2E6` | `…T…`, `1234567.5` | never cast for storage; `to_char` with a format |
| `NULL` order | last | last ascending, first descending by default | session setting |
| `hmac_sha256`, `to_utf8`, `to_hex` | built in | missing | functions of the engine |
| `date_diff`, `year`, `if`, `try` | built in | missing | rewritten, or refused by name |

The generator refuses a construct that has no rule. Hand-written and translated SQL (marts, Pentaho, Talend)
goes through the same whitelist, as `etl-dbt::source_sql` does for sources. The 53 probes become a live test.

## 6. Loading

`load` replaces `INSERT … SELECT` from a Trino source connector.

- ekos-cdc has snapshot code for Oracle, SQL Server, MySQL / MariaDB and PostgreSQL, but it is private to each
  connector and emits Debezium JSON events. First step, in ekos-cdc: a public `TableReader` per connector — a
  query with a projection and a predicate, returning typed rows in chunks — used by the connector's own snapshot
  too. Conformance must stay green.
- Types come from the approved plan, as today. The load expressions run in DataFusion over the batches.
- Watermark, key-set diff and tombstones (RFC 0225) and the mass-delete guard keep their rules and run facts.

## 7. Limits and order

Single node, with a memory limit and spill to disk. The measured table sizes go in the docs.

Release in two steps (N2): loads, dialect, `query` and the endpoint; then silver and maintenance. Because
silver is `replace`, the second step is smaller than planned. Merge and history follow it, gated by the Pentaho
and Talend verification runs, which are the only estates that use them.

## 8. Not verified yet

Sources other than iDempiere on Oracle; the loader itself; partitioned tables larger than the spike's;
commits from two machines; spill; orphan removal; gold on more than 13 rows. Peak memory and a fair time
comparison are P4.23: the spike ran Trino in its 2 GB sandbox, one statement at a time.
