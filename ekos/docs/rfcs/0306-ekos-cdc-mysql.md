# RFC 0306: ekos-cdc MySQL and MariaDB connectors on the binlog

**Status:** draft, in progress (2026-12-17). The plan "ekos-cdc MySQL, MariaDB and PostgreSQL Phase 3 plan"
calls it "0277": draft number, filed +29 (RFC 0299 §Numbering).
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

## 4. Open

Everything else: the connector, offsets (binlog file / position / GTID set / row and event counters), the type
map in every handling mode, MariaDB, preflight, the lakehouse, conformance and the Dolibarr demo of EKOS RFC
0325.
