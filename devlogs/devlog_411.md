# Devlog 411 — ekos-cdc's MySQL and MariaDB connectors: 16/16 identical to Debezium on each, Sakila 16/16 green (RFC 0306)

**Date:** 2026-12-18
**PRs:** — (direct to `main` in three repositories)
**Branch:** main — ekos-cdc `1a03183`, `f008acc`; ekos-lakehouse `4832b52`; EKOS `52cc2dc8`, `2fc0d6ea`, this commit

---

## Summary

Phase 3 lanes A and B of the Data Platform program, the last connector lanes. ekos-cdc reads the MySQL and
MariaDB binlog as a replica and emits what Debezium 3.7.1's MySQL and MariaDB connectors emit: **16 of 16
conformance scenarios identical live on MySQL 8.4, and 16 of 16 on MariaDB 11.4**, golden mode for both in
CI. Binlog rows carry columns by position only, so the table structure comes from EKOS's own
`ekos-ddl-replay` (RFC 0323), pinned by commit — the first time ekos-cdc depends on EKOS code. Two model
fixes came back to EKOS. ekos-lakehouse streams MySQL-engine sources: Sakila reconciled 16 of 16 green on
both servers. PostgreSQL's CI golden job also had a timing flake, fixed.

---

## RFC 0306 — MySQL and MariaDB connectors

### Problem / motivation

MySQL and MariaDB are the sources behind Dolibarr (RFC 0325) and most web applications. Their binlog rows
name columns by position only: a connector must know each table's structure at each position.

### What was built

| Component | What it does |
|---|---|
| spike P3.1 | `mysql` 28 / `mysql_common` 0.37 read the binlog; MariaDB's own events (160–171) parsed by the connector |
| `cdc-connector-mysql` | snapshot under a brief global read lock, binlog stream, DDL replay with a schema history, Debezium's type map, offsets, heartbeats, preflight; MySQL and MariaDB flavours |
| harness | MySQL / MariaDB seams (`compose/mysql.yaml`, `compose/mariadb.yaml`, `prepare-mysql.sh`), ten MySQL scenarios run on both servers, golden CI jobs, MySQL position classes |
| Iceberg sink | MySQL / MariaDB position (file sequence, `pos`), `db` as the schema |
| `ekos-ddl-replay` (EKOS) | introduced-literal defaults (`b'101'`), `ColumnDef.display_width` |
| ekos-lakehouse | MySQL CDC target (flavour, replica id, precise `bigint unsigned`), binlog-end reconcile, spatial types batch |

### Implementation details worth remembering

- **Debezium's MySQL offset is resumable inside a transaction.** `pos` is the open transaction's GTID event,
  `gtids` the executed set before it, `event` the events of that transaction done before the current rows
  event (`BEGIN` and table maps count), `row` the rows done. After a one-row transaction Debezium's offset is
  `event 2, row 1`. ekos-cdc writes and reads the same fields, so an imported offset needs no translation.
- **`pos` differs by connector.** MySQL's is each rows event's own start; MariaDB's is the transaction's start
  for every row of it. A DDL's is its query event's.
- **Two JSON renderings.** The snapshot reads MySQL's own JSON text (`{"k": [1, 2.5]}`, spaced); the binlog's
  binary JSON is written compactly with members in stored order (shorter keys first). Debezium does the same.
- **The artificial rotate event** at a stream's start precedes the format description, so its checksum reads
  as part of the file name — sometimes printable (`mysql-bin.000003.q`). It names the requested file anyway.
- **Savepoints arrive as query events inside a transaction.** Treating them as DDL committed the transaction
  early and stalled the stream. MariaDB has no `BEGIN` query, so "inside a transaction" is a flag set by
  `BEGIN` or by a non-standalone MariaDB GTID event.
- **The snapshot's schema-change events are marked `true`** without an `op`; the harness's marker rules now
  count data events only, and masking follows the source's marker.

### Decisions

- **Resume by file and position, not GTID.** One server is the tested case; a failover needs a new snapshot
  (RFC 0306 §8). GTIDs are tracked for the offset.
- **The model stays in EKOS** and is pinned: a fix lands there with its live test, then the pin moves.
- **MariaDB is a flag on the MySQL engine** in the lakehouse (`flavor = "mariadb"`): EKOS's `[[databases]]`
  `kind` makes `mariadb` an alias of `mysql`; ekos-cdc's preflight reports a mismatch with the server.

---

## Knowledge Captured

- **InnoDB foreign-key cascades are not in the binlog.** `ON DELETE CASCADE` / `SET NULL` change child rows
  inside the engine with no row event — for every binlog reader. Sakila's `rental` → `payment` is one.
- **MariaDB shows `REPLICATION CLIENT` as `BINLOG MONITOR`** in `SHOW GRANTS`, and the lakehouse's reconcile
  role needs it (or MySQL's `REPLICATION CLIENT`) to read the binlog's end; it grants no write.
- **A prepared statement on `information_schema.TABLE_CONSTRAINTS` returned no primary key on MariaDB** for
  tables that have one (only those with foreign keys); `STATISTICS` with literal values works on both.
- **The golden `ts_ms` numbering is timing-dependent** wherever two commits can share a millisecond: PostgreSQL's
  `toast` failed in CI once; its transactions now commit 50 ms apart, MySQL's source times are presence-only.
- **A stale release binary** silently dropped every MySQL event in the sink (no `source.schema`), while the
  progress file counted them: rebuild the release binary after changing a crate it links.
- **`SHOW BINLOG EVENTS … FROM <pos>`** fails with "Event too big" unless `pos` is an event boundary.
- MySQL's empty hex literal is `X''`, not `0x`; MariaDB's recursion limit is `max_recursive_iterations`, not
  `cte_max_recursion_depth`.

---

## Files Changed

| Repository / file | Change |
|---|---|
| ekos-cdc `crates/cdc-connector-mysql/` | new connector (lib, connector, history, offset, types, json, schema_change, preflight) |
| ekos-cdc `crates/cdc-conformance/` | MySQL / MariaDB seams, `runs_on`, MySQL statements on MariaDB, position classes, snapshot rules, perf |
| ekos-cdc `crates/cdc-sink-iceberg/src/event.rs` | MySQL position, `db` as schema |
| ekos-cdc `crates/ekos-cdc/` | dispatch, preflight, Debezium import for MySQL |
| ekos-cdc `conformance/` | two compose files, prepare script, ten scenarios, 32 goldens, `toast` pauses |
| ekos-cdc docs | README, COMPATIBILITY, CHANGELOG, configuration, migration guide, `docs/spikes/p3.1-mysql-reader.md`, CI jobs |
| ekos-lakehouse | `bronze/src/cdc.rs`, `lakehouse-ext/src/{cdc,settings}.rs`, `docs/cdc.md`, README, devlog_61 |
| EKOS `ekos/crates/ddl-replay/` | introduced-literal defaults, `display_width`, tests |
| EKOS | `ekos/docs/rfcs/0306-ekos-cdc-mysql.md`, TODO, CLAUDE.md, REFERENCE, capabilities page |
