# RFC 0303: CDC into bronze — the Iceberg sink, progress facts and the `cdc` load mode

**Status:** accepted (2026-12-16, the user's instruction to continue Phase 1 end to end)
**Program:** RFC 0299 (Data Platform), Phase 1, subtasks P1.10 and P1.11. Drafted in the program as
"RFC 0274". **Builds on:** RFC 0300 (ekos-cdc architecture, §Sinks and §EKOS integration), RFC 0302 (Oracle
connector), RFC 0190/0192 (lakehouse bronze), RFC 0216 (Oracle source), RFC 0226 (extraction plan).
**Code:** `ekos-cdc` crate `cdc-sink-iceberg`; `ekos-lakehouse` (`lakehouse cdc …`, the `cdc` load mode);
EKOS core: one registry row.

## 1. Problem

ekos-cdc delivers Debezium events to Kafka, HTTP or files. The lakehouse loads bronze by scheduled `SELECT`s
through Trino (full, or incremental by a watermark with a key-set diff for deletes). Phase 1's exit asks for
an iDempiere invoice, created, changed and deleted, to appear in bronze through CDC, with reconciliation
V1–V3 green and the resume tests passing with no lost event and no duplicate in bronze.

## 2. Decisions

1. **The sink is in ekos-cdc, the table is the lakehouse's.** `ekos.sink.type=iceberg` writes Parquet data
   files and commits them to an Iceberg REST catalog (Polaris in the lakehouse stack) with iceberg-rust 0.11.
   The bronze table is created by the lakehouse from its own type map (RFC 0192/0216), so a table loads the
   same way in `full`, `incremental` and `cdc` mode and silver is unchanged. Standalone, the sink can create
   the table from the event's Connect schema (`ekos.sink.iceberg.create.tables=true`, §4).
2. **Bronze stays append-only, in its existing shape.** Source columns plus `_ekos_loaded_at`,
   `_ekos_run_id`, `_ekos_source_lsn`, `_ekos_op`. No row-level deletes, no `MERGE`: silver keeps the latest
   row per key by `_ekos_loaded_at` and drops deletes, as today.
3. **Idempotent by position, not exactly-once delivery.** Each table's commit records how far that table
   got, in the same Iceberg commit as the data (§5). After a crash ekos-cdc resumes from its offset, which may
   be behind some tables, and the sink drops every event a table already holds.
4. **Offsets follow durable data.** The pipeline asks the sink to commit before it stores an offset
   (`Sink::flush`), so an offset never points past data that is not in Iceberg.
5. **EKOS core moves no rows.** ekos-cdc writes progress lines; the lakehouse turns them into ledger facts.

## 3. Rows

| Event | `_ekos_op` | Columns from | `_ekos_source_lsn` |
| --- | --- | --- | --- |
| snapshot `r` | `load` | `after` | the snapshot SCN |
| `c`, `u` | `upsert` | `after` | `commit_scn` of the event's transaction |
| `d` | `delete` | `before` (the key at least) | `commit_scn` |
| tombstone, truncate, schema change, heartbeat | — | not written | — |

A primary-key update arrives as `d` for the old key and `c` for the new one (RFC 0302), so silver ends with
the new key only. `_ekos_loaded_at` is the commit time, made strictly increasing per sink by at least one
microsecond per row: silver orders by it, and two changes of one row inside one transaction must not tie.
`_ekos_run_id` is `ekos.sink.iceberg.run.id`, else the connector's run id.

Column names are matched case-insensitively (Trino folds Oracle's upper-case names). A value is converted to
the column's Iceberg type from its Connect type and logical name: integers, `Decimal` and
`VariableScaleDecimal` into `decimal(p,s)` (rescaled half-up, an error if the integer digits do not fit),
`io.debezium.time.*` into `date`, `time`, `timestamp` and `timestamptz` (micro-, nano- and millisecond
variants), `ZonedTimestamp` into `timestamptz`, text into `string`, bytes into `binary`, floats into
`float`/`double`. A pair the sink cannot convert stops the table with the column and both types named.

## 4. Schema changes

- A field the table lacks: `ekos.sink.iceberg.evolve` decides.
  - `add` (the default, standalone use): added as a nullable column in its own commit, typed from the
    Connect schema. RFC 0194 classifies an added nullable column as safe.
  - `ignore` (what the lakehouse generates): left out. The lakehouse owns bronze's columns: `generate`
    creates the table and `sync` adds approved columns. The sink reads the table's schema again at most
    once a minute, so an added column starts filling without a restart. An excluded column never reaches
    bronze.
  - `stop`: the table stops.
- A column the event lacks (dropped, excluded): written as `NULL`.
- A type the column cannot hold: the table stops; the error names the column and both types.
- `create.tables=true` and no table: created from the Connect schema with the four `_ekos_*` columns, in the
  namespace `ekos.sink.iceberg.namespace` (default `bronze_{schema}`, lower case).

## 5. Progress and idempotence

Each commit sets the table property `ekos-cdc.progress` in the same Iceberg transaction as its data files:

```json
{"snapshot_scn":"4219021","snapshot_done":true,"commit_scn":"4220470","txs":{"0a001b00c4030000":3}}
```

`commit_scn` is the highest transaction commit the table holds, `txs` how many events of each transaction
committed at that SCN it holds. An event is dropped when its `commit_scn` is lower, or equal and its
transaction's count is not yet passed. Events of one transaction reach a table in the same order on every
replay (the transaction buffer's order), so counting is exact. A table property survives other writers'
snapshots (Trino maintenance, `lakehouse sync`), unlike a snapshot summary.

**Snapshots.** A table's snapshot rows are written to data files as they come and committed once, when its
last row (`last_in_data_collection` or `last`) arrives, with `snapshot_done` and the SCN. A crash leaves no
partial snapshot in bronze (unreferenced files are removed by Iceberg's orphan-file maintenance).

**The connector side (RFC 0302 change).** The snapshot now stores an offset when it starts
(`snapshot_completed: false`, its SCN). A restart with such an offset snapshots again **at the same SCN**
(`AS OF SCN`), so tables already committed are dropped by the sink rather than loaded twice. If the database
can no longer read that SCN (ORA-01555, ORA-08180/08181, ORA-01466), it takes a new one, as Debezium does,
and the tables are loaded again as `load` rows; silver keeps the latest, and the run says so in its log.
Debezium restarts an interrupted snapshot at a new SCN; Kafka consumers see the same duplicates either way.

**Offsets at transaction boundaries.** With this sink the connector stores no offset inside a transaction
(`ekos.offset.mid.transaction=false`, the default when `ekos.sink.type=iceberg`). A restart therefore replays
a transaction from its first event, which the per-transaction count above needs. Without it a resume in
the middle of a transaction would count from the wrong event.

**Commits.** Rows are buffered per table and committed on `Sink::flush` (before each offset store, so every
`offset.flush.interval.ms`, default 10 s with this sink) or when `ekos.sink.iceberg.max.buffered.records`
(default 100 000) is reached. One Iceberg commit per table touched; a commit conflict is retried after
reloading the table.

## 6. Progress lines and ledger facts

`ekos.progress.file=<path>` (any sink) appends one JSON line per stored offset: time, the offset, events
written since the last line per table, and `milliseconds_behind_source`. Never a row value.

`lakehouse cdc run` starts ekos-cdc with the generated configuration, reads those lines and appends a
`LakehouseCdcProgress` fact (EKOS `custom_kinds::REGISTRY`, keyed by source and minute) at most once a
minute: position, events per table, lag. `lakehouse cdc status` reads every bronze table's
`ekos-cdc.progress` through Trino's `$properties` table and the last fact.

## 7. The `cdc` load mode (P1.11)

- **Settings.** `[extensions.lakehouse.cdc]` holds the capture user, the variable holding its password
  (default `ORACLE_CDC_PASSWORD`), the container database's service (`cdb-service`), the PDB (default: the
  `[[databases]]` service), the binary, and the reconcile wait. The plan records the resolved,
  secret-free target in `lakehouse.lock.json` (`settings.cdc`). That field is written only when it is
  set, so existing lock files are unchanged.
- **Plan.** For an Oracle source with those settings, `lakehouse plan` runs `ekos-cdc preflight --json`
  for the tables it could stream. If the preflight passes, every table with a primary key and no LOB
  column is proposed as `cdc`; the evidence says which mode it replaces. A LOB column is excluded because
  ekos-cdc 0.1 has no `lob.enabled`, so an update would land the column as `NULL`. If the preflight fails,
  each table keeps its batch mode and the plan notes the failed checks. `lakehouse cdc preflight` prints
  the checks and the DBA script; before a plan exists it checks the whole schema. In the extraction plan
  (RFC 0226) the operator can move a table to `cdc` (`--cdc`, under the same conditions) or back to
  `--full` / `--incremental`.
- **Generate.** `lakehouse generate` writes `cdc/<source>.properties`: Debezium keys for the source, the
  table list of the signed scope, `column.exclude.list` for excluded columns, and the Iceberg sink pointing
  at the lakehouse catalog, `create.tables=false`, secrets as `${env:…}`. The bronze `create.sql` is the
  same as for batch loads; no `load.sql` is written for a `cdc` table and Dagster schedules none.
- **Run.** `lakehouse cdc run` creates each CDC table's namespace and table and brings its columns to the
  plan, using the same `create.sql` and `schema.sql` as an incremental table. It then runs ekos-cdc on the
  generated file plus the run's state paths (offsets, schema history, progress lines under the project's
  state directory) until ekos-cdc stops. `lakehouse cdc status` reads every CDC table's
  `ekos-cdc.progress` through Trino. The Dagster asset of a CDC table creates and evolves the table,
  loads nothing, and still reports and reconciles.
- **Reconcile.** Before comparing a `cdc` table, `lakehouse reconcile` reads the source's current SCN
  (`V$DATABASE`, else `TIMESTAMP_TO_SCN(SYSTIMESTAMP)`). It then waits until ekos-cdc's stored offset
  reaches it, which is written only after the sink committed: `[extensions.lakehouse.cdc]
  quiesce-timeout-secs`, default 120. It then runs V1–V3 on the table's current view, unchanged. A
  table's `commit_scn` would not do, because it moves only when that table changes.

## 8. Tests

- Pure: value conversion per type pair, the drop rule (property test: any crash point, replay, no
  duplicate and no gap), progress JSON round trip, row shape per op.
- Live (`EKOS_CDC_ICEBERG_LIVE=1`, the lakehouse stack): create through Trino, stream, kill -9 at random
  points during snapshot and streaming, restart, then compare bronze's current view with Oracle and count
  duplicates per (key, `_ekos_source_lsn`, op).
- Conformance: unchanged (the Kafka sink); the 16 scenarios must stay green.
- Lakehouse: plan proposes `cdc` only when preflight passes; generated properties are deterministic;
  reconcile quiesces.

## 9. Not in this RFC

Writing silver directly from CDC (merge-on-read); compaction scheduling; partitioned bronze; equality
deletes; exactly-once into Kafka.
