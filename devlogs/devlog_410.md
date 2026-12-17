# Devlog 410 — ekos-cdc's PostgreSQL connector, identical to Debezium, into bronze end to end (RFC 0307)

**Date:** 2026-12-17
**PRs:** — (direct to `main` in three repositories)
**Branch:** main — ekos-cdc `df2d854`, ekos-lakehouse `b223214`, EKOS (this commit)

---

## Summary

Phase 3 lane C of the Data Platform program. ekos-cdc reads PostgreSQL through a logical replication slot with
`pgoutput` and emits what Debezium 3.7.1's PostgreSQL connector emits: **19 of 19 conformance scenarios identical,
live**; 18 of 18 in golden mode in CI. It takes over a running Debezium connector's slot. ekos-lakehouse proposes
`cdc` for PostgreSQL sources. On Pagila (PostgreSQL 18.6) 14 tables streamed into bronze and **16 of 16
reconciled green** after inserts, updates and hard deletes. The plan's RFC numbers "0277/0278" are filed as 0306
(MySQL/MariaDB, next) and 0307 (this).

---

## RFC 0307 — PostgreSQL connector

### Problem / motivation

PostgreSQL is the source ekos-lakehouse already loaded with watermark and key-set-diff batches; CDC makes deletes
arrive as events. The plan released PostgreSQL first because the server decodes its own log.

### What was built

| Component | What it does |
|---|---|
| spike P3.2 | Supabase ETL's events carry only a transaction's commit LSN; Debezium's `source.lsn` is each change's own. Decision G1: the protocol layer, `supabase/rust-postgres` pinned to `ce3e70c0` |
| `cdc-connector-postgres` | slot with exported snapshot, snapshot on a second connection, `START_REPLICATION`, Debezium's source block, offsets, types, truncates, messages, preflight |
| harness | PostgreSQL database seam, `compose/postgres.yaml`, `prepare-postgres.sh`, 13 PostgreSQL scenarios, goldens, CI job `postgres-golden` |
| runtime | `Metrics::offset_stored`: the slot is confirmed only past a stored offset |
| Iceberg sink | PostgreSQL position (`sequence` head), list columns, empty-UUID null |
| ekos-lakehouse | `CdcTarget` for `postgres`, plan / preflight / reconcile, per-table limits |

### Implementation details worth remembering

- **Debezium's `sequence` is `[last commit LSN, lsn]`.** The head is the end of the last transaction that *emitted
  an event*. It is not the transaction's BEGIN: a first reading from single-statement transactions was refuted by
  the interleaved-sessions scenario and by `filters`, where an update removed by `skipped.operations` does not
  advance it. It is `null` until the first emitted transaction of a stream, and a message outside a transaction
  moves it.
- **Snapshot markers**, in precedence: the snapshot's last row is `last` (a one-row snapshot too), its first is
  `first`, then a table's last (`last_in_data_collection`, also for a one-row table between others), then a
  table's first.
- **Decode tuples by the RELATION message, never the catalog's column order.** A column dropped between the
  message and a catalog read shifted every value, and `'two'` was decoded as `numeric`.
- **Debezium's own values**, all recorded:
  - `numeric` NaN / Infinity are null in precise mode and `"NAN"` in string mode;
  - `money` is Decimal with scale 2;
  - bit strings are Java `BitSet` bytes (little-endian, high zero bytes dropped);
  - `timestamptz` fractions are padded to the column's precision;
  - date infinity is `2146033979` / `-2147472691`;
  - timestamp(≤3) infinity uses the JDBC driver's `9223372036825200000` / `-9223372036832400000`;
  - a literal default is converted; a function default is the type's zero;
  - a NOT NULL column an index identity leaves out is `0`;
  - an unchanged TOAST value under `FULL` is filled from the old row.
- **Quiet slots.** A walsender sends keepalives on its own only after half of `wal_sender_timeout` without a reply.
  A client reporting every 10 s never gets one unless it sets `reply`. Without that, the confirmed position never
  reaches `pg_current_wal_lsn()` and `lakehouse reconcile` times out (it did, 320 bytes short).

### Decisions

- **Protocol layer over ETL**: ETL is a pipeline with its own ordering and state; Debezium compatibility needs
  per-change LSNs and our own snapshot hand-over.
- **No schema history** for PostgreSQL: `pgoutput` sends each relation's columns; the `schema.history.internal.*`
  keys are not applicable.
- **pgvector tables stay batch**: ekos-cdc emits the value as text, and Debezium's vector types were not
  recorded, so we don't guess them.
- **Pagila, not iDempiere**, for the end-to-end run: the iDempiere PostgreSQL container no longer exists here.

---

## Knowledge Captured

- **PostgreSQL 18 generated columns are virtual by default** (`attgenerated = 'v'`). They are not in the WAL, so
  no CDC tool carries them, and `publish_generated_columns = stored` changes nothing for them. Preflight now
  reports such a table per table (an optional check), and the plan keeps it batch.
- **A partitioned table** streams under its leaves' names unless the publication has
  `publish_via_partition_root = true`; with it, `pg_publication_tables` lists the root only.
- **Without `REPLICA IDENTITY FULL` or a key, PostgreSQL refuses UPDATE / DELETE** on a published table. The
  `keys` scenario needed it on its keyless tables.
- **A Debezium 3.7.1 PostgreSQL offset mid-stream has no `lsn_commit`**: `lsn_proc`, `lsn_events_processed`,
  `messageType`, `lsn`, `txId`, `ts_usec`.
- **Harness hygiene**: drop every slot (ending the previous run's walsender) before a run, or a reused slot decodes
  from before the new publication and fails with "publication does not exist". Run `cdc-conf` from the repository
  root: record mode writes goldens relative to the working directory.
- **`pgrep -f` / `pkill -f` with a pattern that is in the same command line kills the shell running it.** It
  happened again; use `ps -eo pid,args | grep "[p]attern"`.
- Builds now go to `/mnt/discd/ekos-build/` (`CARGO_TARGET_DIR`) because `/home` is full.

---

## Files Changed

| Repository / file | Change |
|---|---|
| ekos-cdc `crates/cdc-connector-postgres/` | new connector (lib, connector, catalog, types, offset, message, lsn, preflight) |
| ekos-cdc `crates/cdc-conformance/` | PostgreSQL seam, case-insensitive sentinel, snapshot-position masking, golden `sequence` |
| ekos-cdc `crates/cdc-runtime/` | `Metrics::offset_stored` |
| ekos-cdc `crates/cdc-sink-iceberg/` | PostgreSQL position, list columns, empty UUID |
| ekos-cdc `crates/ekos-cdc/` | dispatch, preflight, Debezium import |
| ekos-cdc `conformance/` | compose, prepare script, 13 scenarios, 19 goldens, PostgreSQL blocks in 6 shared scenarios |
| ekos-cdc docs | README, COMPATIBILITY, configuration, migration guide, CHANGELOG, `docs/spikes/p3.2-postgres-reader.md`, CI job |
| ekos-lakehouse | `bronze/src/cdc.rs`, `lakehouse-ext/src/{cdc,settings}.rs`, `docs/cdc.md`, README, devlog_60 |
| EKOS | `ekos/docs/rfcs/0307-ekos-cdc-postgres.md`, TODO, CLAUDE.md, REFERENCE, capabilities page |
