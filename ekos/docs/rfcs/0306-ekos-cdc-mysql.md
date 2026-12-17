# RFC 0306: ekos-cdc MySQL and MariaDB connectors on the binlog

**Status:** accepted and implemented (2026-12-18). The plan "ekos-cdc MySQL, MariaDB and PostgreSQL Phase 3
plan" calls it "0277": draft number, filed +29 (RFC 0299 §Numbering). ekos-cdc `f008acc`, ekos-lakehouse
`4832b52`, EKOS `52cc2dc8` / `2fc0d6ea` (the table model fixes).
**Program:** RFC 0299, Phase 3, lanes A and B. **Builds on:** RFC 0300, 0301, 0303, 0307 (the PostgreSQL
connector, released first), and EKOS RFC 0323 (`ekos-ddl-replay`, the MySQL table model rebuilt from DDL).
**Code:** repository `ekos-cdc`, crate `cdc-connector-mysql`.

## 1. Problem

MySQL and MariaDB write row changes to the binlog as binary row images keyed by column position. A connector
registers as a replica, reads the binlog over the replication protocol, and must know each table's structure
at each binlog position to decode a row — so it follows DDL. Debezium has two connectors (MySQL and, since
2.x, MariaDB); ekos-cdc must emit what each emits, event by event.

## 2. Spike P3.1 — the reader

`mysql_common` 0.37.3 (the crate the synchronous `mysql` 28 client EKOS already uses is built on) parses the
MySQL binlog: format description, rotate, query, table map, write / update / delete rows (v1 and v2),
partial JSON updates, GTID and anonymous GTID, previous GTIDs, XID, rows-query, transaction payload
(compressed transactions), heartbeat; binary JSON (`jsonb.rs`) and packed decimals. MariaDB's own events
(annotate rows 160, binlog checkpoint 161, GTID 162, GTID list 163, start-encryption 164, compressed query /
rows 165–171) return `None` from `read_data` but keep their raw bytes (`event_type_raw`, `data`): the
connector parses them itself. **Decision: go** with `mysql` 28 (`get_binlog_stream`), MariaDB events parsed
in the connector. DDL: `ekos-ddl-replay` (EKOS RFC 0323 §7, decision M1), with the table-map cross-check.

## 3. What Debezium emits (recorded, `conformance/golden/3.7.1.Final/mysql/`)

MySQL 8.4.13 (`compose/mysql.yaml`: row format, full images, GTIDs on, `binlog_row_metadata=MINIMAL`), each
tool registered with its own `database.server.id`.

- **Topics** `<prefix>.<database>.<table>`; schema changes on `<prefix>`.
- **`source`** (`io.debezium.connector.mysql.Source`): `version`, `connector` (`mysql`), `name`, `ts_ms`,
  `snapshot`, `db`, `sequence` (null), `ts_us`, `ts_ns`, `table`, `server_id`, `gtid`, `file`, `pos`, `row`,
  `thread`, `query` (null unless `include.query`). A streamed change: `server_id` 1 (the primary's), the
  transaction's GTID, the binlog file and the position of its transaction, `row` its index in the rows event,
  `thread` the session id. A snapshot row: `server_id` 0, `gtid` null, the position read under the lock,
  `ts_ms` the snapshot time truncated to the second.
- **Schema-change events** on `<prefix>`: key `{databaseName}`, value `{source, ts_ms, databaseName,
  schemaName (null), ddl, tableChanges: [{type, id: "\"db\".\"table\"", table}]}`. The snapshot writes, in
  order: `SET character_set_server=…, collation_server=…` (database `""`), `DROP TABLE IF EXISTS` per captured
  table, `DROP DATABASE IF EXISTS`, `CREATE DATABASE … CHARSET … COLLATE …`, `USE`, then each table's `SHOW
  CREATE TABLE` text with its `tableChanges` entry.

## 4. What Debezium's MariaDB connector does differently (recorded, `golden/3.7.1.Final/mariadb/`)

MariaDB 11.4 (`compose/mariadb.yaml`). The same envelope, with: `connector` `mariadb` and the
`io.debezium.connector.mariadb.*` schema names (also the source schema inside schema-change events); `gtid`
as `domain-server-seq`; `thread` null; streamed `ts_ms` from the event header (whole seconds); `pos` the
transaction's start (its GTID event) for every row of it; integer and `YEAR` display widths in
`tableChanges` as `SHOW CREATE TABLE` writes them (`int(11)`). MariaDB writes no `BEGIN` query: its GTID
event opens a transaction unless flagged standalone (DDL).

## 5. Contract findings (RFC 0300)

1. **The table model is a dependency, not a copy** (decision M1): ekos-cdc depends on `ekos-ddl-replay` by git
   commit. Two model fixes came from the connector: a default written as an introduced literal (`b'101'`,
   read as `b`), and `ColumnDef.display_width` (MySQL 8 keeps only `tinyint(1)`'s width; MariaDB writes every
   integer's, and Debezium reports it). Both are tested against live servers by the model's own suite.
2. **Snapshot markers count data events only.** MySQL's snapshot writes schema-change events marked `true`;
   the harness's marker rules now require an `op`, and masking goes by the source block's marker.
3. **Golden positions for MySQL**: `file`, `pos`, `gtid`, `thread` are ordinal classes; streamed `ts_ms` is
   presence-only (two commits share a millisecond in one run and not another, as with SQL Server).
4. **The Iceberg sink's position** for MySQL / MariaDB is (binlog file sequence, `pos`), and `db` is the
   schema.

## 6. Design as built (crate `cdc-connector-mysql`)

- **Reader.** `mysql` 28's `get_binlog_stream` from the offset's file and position (`COM_BINLOG_DUMP`),
  checksum negotiated (`@source_binlog_checksum` / `@master_binlog_checksum`), heartbeats every second
  (`@source_heartbeat_period`), `@mariadb_slave_capability = 4` for MariaDB. Synchronous, on a blocking thread
  (like Oracle's).
- **Structure.** Every DDL statement is recorded in the schema history (file, position, default database,
  text) before it is applied to the model; a snapshot starts the history with a `reset` record carrying the
  server's defaults. A restart replays the records up to the offset. With no history (an offset imported from
  Debezium) the current `SHOW CREATE TABLE` is recorded at the offset. A statement the model does not
  understand marks its tables unknown; their rows stop the connector instead of being decoded with a stale
  structure. `CREATE TABLE … SELECT` reads the server's `SHOW CREATE TABLE`.
- **Snapshot.** `FLUSH TABLES WITH READ LOCK` (without `RELOAD`: no lock, a warning), `START TRANSACTION WITH
  CONSISTENT SNAPSHOT`, binlog position and GTID set (`SHOW BINARY LOG STATUS`, `SHOW MASTER STATUS`,
  `@@gtid_binlog_pos`), each table's `SHOW CREATE TABLE`, `UNLOCK TABLES`, then rows with the text protocol in
  the order of `table.include.list`. Debezium's snapshot schema-change sequence is rebuilt as recorded.
- **Values.** One decoder for text (snapshot, defaults) and one for binlog values, ending in the same encoders:
  signedness from the model, `BINARY(n)` padded, `CHAR` trailing spaces cut, `latin1` as Windows-1252, binary
  JSON rendered compactly in stored key order, `FLOAT` printed as Java prints a float.
- **Offsets** are Debezium's MySQL offset: `file`, `pos` (the open transaction's GTID event, or after a whole
  transaction the next event), `gtids` (executed before `pos`), `event` (events of that transaction done before
  the current rows event, `BEGIN` and table maps counted), `row`. Resume skips what they say was delivered. A
  heartbeat outside a transaction stores the binlog's end.
- **Preflight**: `log_bin`, `binlog_format=ROW`, `binlog_row_image=FULL`, no partial JSON, no transaction
  compression, GTIDs (optional), `REPLICATION SLAVE` / `REPLICATION CLIENT` (MariaDB `BINLOG MONITOR`), `RELOAD`
  (optional), `SELECT`, per table `column types of … (optional)` and `primary key of … (optional)`, the
  connector class against the server.

## 7. Results

- **Conformance**, live: **16 of 16 scenarios identical** to Debezium 3.7.1's MySQL connector on MySQL 8.4.13,
  and **16 of 16** to its MariaDB connector on MariaDB 11.4 — the six shared and ten MySQL scenarios
  (`types-numeric`, `-text`, `-time`, `-binary`, `-modes`, `defaults`, `schema-change`, `large-transaction`,
  `truncate`, `kill-streaming`). Golden mode 15 of 15 on each (CI jobs `mysql-golden`, `mariadb-golden`).
- **Take-over from Debezium**: Debezium's offset imported as written; after three changes ekos-cdc emitted
  exactly those three.
- **Performance** (MySQL, one run each): 100,000 one-row transactions — all events in Kafka 644.9 s vs
  Debezium's 663.9 s, peak memory 21 MiB vs 1,184 MiB; 2,000 transactions of 100 rows — 9,486 vs 8,284
  events/s, 60 vs 1,156 MiB. Both loads were limited by MySQL's commit rate.
- **End to end**: Sakila into ekos-lakehouse bronze — MySQL 8.4: `cdc` for 15 of 16 tables (`address` keeps
  `full` for its geometry column); MariaDB 11.4: all 16. After the snapshot and streamed inserts, updates, hard
  deletes, a multi-statement transaction and a rolled-back savepoint, `lakehouse reconcile` found **16 of 16
  green** with the planted control fired on each, bronze at the exact binlog position. Dolibarr (RFC 0325)
  is the next estate on this path.

## 8. Not done

Compressed transactions; partial JSON updates; spatial and `VECTOR` columns (left out, reported); MySQL 8.4
tagged GTIDs and heartbeat v2 (positions above 4 GiB); resuming by GTID (ekos-cdc resumes by file and position,
so a failover to another server needs a new snapshot); heartbeat action queries; incremental snapshots;
`database.ssl.mode` beyond `preferred`; MySQL 5.7 and 8.0 and MariaDB 10.x runs; managed services (RDS,
Azure). InnoDB foreign-key cascades are not in the binlog (true of every binlog reader).
