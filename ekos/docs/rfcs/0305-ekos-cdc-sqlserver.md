# RFC 0305: ekos-cdc SQL Server connector on SQL Server CDC

**Status:** accepted (2026-12-16, the user's instruction to start Phase 2 from the plan "ekos-cdc SQL
Server: Phase 2 plan")
**Program:** RFC 0299 (Data Platform), Phase 2. **Builds on:** RFC 0300 (ekos-cdc architecture), RFC 0301
(conformance harness), RFC 0303 (bronze sink), RFC 0304 (incremental snapshots). The plan calls this RFC
"0276" and the architecture and harness RFCs "0271"/"0272": those are the program's draft numbers, filed
here +29 (RFC 0299 §Numbering).
**Inputs:** spike P2.1 (§3): Debezium 3.7.1.Final's SQL Server connector run against SQL Server 2022 CU in
`ekos-cdc/conformance/compose/sqlserver.yaml`, its output recorded, its source read for the behaviours the
output does not show, and the `tiberius` driver read against every type in §7.
**Code:** repository `ekos-cdc`, crate `cdc-connector-sqlserver`.

## 1. Problem

Phase 2 adds ekos-cdc's second connector. SQL Server's own CDC feature reads the transaction log: a capture
job writes each committed change into a change table per *capture instance* (`cdc.<instance>_CT`), and a
connector polls those tables by LSN. Debezium's SQL Server connector works this way; ekos-cdc must emit what
it emits, byte for byte, measured by the RFC 0301 harness. Being the second connector, it is also the test of
RFC 0300's contract: what had to change outside the connector is recorded in §11, not patched quietly.

## 2. Scope of v1

| In | Out (listed, later) |
| --- | --- |
| SQL Server 2019 and 2022 (tested: 2022 Developer); Azure SQL Managed Instance and Database "expected to work", marked untested (decision S1/S2) | SQL Server 2017 and older |
| SQL logins (decision S3) | Entra ID (needs `tiberius`'s AAD token flow; P2.9 follow-up), Windows / Kerberos |
| `data.query.mode` `direct` (Debezium 3.7.1's default — the plan assumed `function`; S4 is "Debezium's default") and `function` | — |
| `snapshot.mode` `initial`, `initial_only`, `no_data`/`schema_only`, `when_needed`, `never` | `always`, `recovery`, `configuration_based` |
| `snapshot.isolation.mode` all five, with Debezium's locking (§6) | — |
| `database.names` with one or more databases (§9) | `tasks.max` > 1 (one task reads every database, as Debezium does with one task) |
| Capture-instance switching and schema-change events (§8) | Reading the log without CDC, Change Tracking (decision S5: out) |
| Types in §7 with `decimal.handling.mode`, `time.precision.mode` adaptive/connect, `binary.handling.mode` | CLR types (`geography`, `geometry`, `hierarchyid`), `sql_variant`: refused at preflight by name |
| — | Incremental snapshots and the signal table (RFC 0304's design applies; the chunk reads and watermarks are the Oracle connector's code today), heartbeats, transaction metadata topic, read-only Always On secondaries (`database.applicationIntent`, untested) |

## 3. What the spike measured

Debezium 3.7.1.Final against a 36-column table holding every type in §7, then insert, update, delete,
primary-key update and LOB updates. Recordings: `ekos-cdc/conformance/golden/3.7.1.Final/sqlserver/`.

| Area | Debezium 3.7.1 behaviour |
| --- | --- |
| Topics | `<prefix>.<database>.<schema>.<table>` (`spk.conf.app.spike`); Connect schema names likewise (`spk.conf.app.spike.Envelope`, `.Key`, `.Value`) |
| `source` | Common fields, then `schema`, `table`, `change_lsn`, `commit_lsn`, `event_serial_no` (`io.debezium.connector.sqlserver.Source`). LSNs as `0000002b:00000900:0010` (8:8:4 hex digits, lower case) |
| `source.ts_ms` | Streaming: `cdc.lsn_time_mapping.tran_end_time` of the commit LSN, turned into an instant with the server's *current* UTC offset (`TODATETIMEOFFSET(…, DATEPART(TZOFFSET, SYSDATETIMEOFFSET()))`); millisecond precision, `ts_us`/`ts_ns` are `ts_ms` × 1,000 / 1,000,000. Snapshot: processing time |
| Update | Change-table rows 3 (before) and 4 (after) become one `u` event with `event_serial_no` 2 |
| Primary-key update | SQL Server records delete + insert under one `__$seqval`: `d` (serial 1), tombstone, `c` (serial 2). **No** `__debezium.oldkey` / `newkey` headers (Oracle's update becomes them; here the database already split it) |
| `event_serial_no` | Per event: 1 for insert/delete, 2 for an update; adds up while consecutive events share (commit LSN, change LSN) — `SqlServerOffsetContext.setChangePosition` |
| LOB columns in an update's before image | `varchar(max)`, `nvarchar(max)`, `varbinary(max)`, `text`, `ntext`, `image`, `xml`: NULL in the row 3 *and* bit not set in `__$update_mask` → `unavailable.value.placeholder` (bytes for binary columns). A NULL whose bit is set stays null. The after image always holds the value |
| Offsets | Partition `{"server": prefix, "database": db}`; offset `{commit_lsn, change_lsn, event_serial_no, command_id}` (`command_id` only in `direct` mode), plus `snapshot`/`snapshot_completed` during a snapshot |
| Snapshot | `commit_lsn` = `sys.fn_cdc_get_max_lsn()` read under the table locks, `change_lsn`/`event_serial_no` null; markers `first` … `last` as on Oracle; only the capture instance's columns are read and emitted |
| Schema-change topic | Topic `<prefix>`, key `{databaseName}` (`io.debezium.connector.sqlserver.SchemaChangeKey`), value `SchemaChangeValue` with `ddl: null` (SQL Server CDC records no DDL text) and `tableChanges` built from JDBC metadata (`jdbcType`, `length`, `scale` per type, recorded in §7) |
| Ordering | One pointer per change table, merged by (commit LSN, [command id,] `__$seqval`, operation); `direct` mode orders by `__$command_id` before `__$seqval` |
| Polling | `max.iteration.transactions` (500): a pass reads up to the 500th transaction after the position (`cdc.lsn_time_mapping`, `tran_id <> 0x00`) |
| `tiberius` 0.13 | Reads every type in §7, TLS on and off (rustls, `trust_cert` for self-signed). `money`/`smallmoney` arrive as `f64` and lose digits (`922337203685477.5807` → `.6`): the connector casts them to `decimal(19,4)` / `decimal(10,4)` in its select list. `datetimeoffset` arrives as UTC + offset minutes; `time`/`datetime2` as increments with the column scale |

## 4. Streaming loop

One loop per connector, all databases in turn (§9). Per database:

1. `to` = the LSN of the `max.iteration.transactions`-th transaction after the position (`0` = no limit:
   `sys.fn_cdc_get_max_lsn()`). Unavailable (no CDC activity yet, cleanup emptied the table): sleep.
2. If `to` ≤ the position's commit LSN, nothing changed: an offset message (heartbeat) and sleep
   `poll.interval.ms`.
3. `from` = the position's commit LSN, incremented with `sys.fn_cdc_increment_lsn` — except on the first
   pass after a restart, which re-reads the stored commit LSN and skips what was already sent (step 6):
   a transaction may have been only partly delivered.
4. Change tables to query: `cdc.change_tables` for the database, filtered by the include lists; for a table
   with two capture instances the older one gets a *stop LSN* (the newer one's start LSN) and the newer one
   is queried too (§8).
5. One query per change table in `(from, to]`: in `direct` mode the change table joined with
   `cdc.lsn_time_mapping` (`WITH (NOLOCK)`, ordered by start LSN, command id, seqval, operation); in
   `function` mode `cdc.fn_cdc_get_all_changes_<instance>(from, to, N'all update old')`. The select list is
   the captured columns, with the casts of §7, and the commit time.
6. Merge: always take the smallest (commit LSN, [command id,] seqval, operation) across tables. Skip a row
   at or before the stored position (same commit LSN and change LSN and an `event_serial_no` not above the
   stored one), and a row of an old capture instance at or after its stop LSN. A row 3 must be followed by
   its row 4, or the connector stops with the position (as Debezium does).
7. Events of one commit LSN form one message to the pipeline, the offset after its last event; the next
   commit starts a new message. A pass ends with an offset at `to` when it emitted nothing.

Before the first pass and every minute: SQL Server Agent's state (`sys.dm_server_services`) is checked once
when no max LSN is recorded, and logged, as Debezium does.

## 5. Offsets and resume

ekos-cdc's offset store holds one JSON value per connector. For SQL Server it is a map from database name to
Debezium's own offset object (§3), so `ekos-cdc import --from-debezium` takes Connect's
`{partition: {server, database}, offset}` entries one by one and `offsets show` prints what Debezium would.
A missing database (added to `database.names` later) is snapshotted per `snapshot.mode`.

Position lost: cleanup removed change rows the connector had not read (it was down longer than the
retention). Debezium does not detect this and streams on with a gap. A check needs a fact the catalog does
not keep — whether a capture instance's start LSN moved because of cleanup or because the instance was
recreated — so v1 matches Debezium and documents it (`docs/migrating-from-debezium.md`); a detection that
remembers each instance's object id is a follow-up.

## 6. Snapshot

Per database, Debezium's sequence:

| `snapshot.isolation.mode` | Locking while the max LSN and schema are read | Data read under |
| --- | --- | --- |
| `read_uncommitted` | none | READ UNCOMMITTED |
| `read_committed` | none | READ COMMITTED |
| `snapshot` | none (the max LSN is read inside the snapshot transaction) | SNAPSHOT (needs `ALLOW_SNAPSHOT_ISOLATION ON`) |
| `repeatable_read` (default) | `SET LOCK_TIMEOUT` (`snapshot.lock.timeout.ms`, 10 s), REPEATABLE READ, savepoint, `SELECT * FROM t WITH (TABLOCKX)` per table, then rollback to the savepoint after the schema is read | REPEATABLE READ |
| `exclusive` | as `repeatable_read`, locks kept to the end of the snapshot | REPEATABLE READ |

Only `exclusive` and `snapshot` give a snapshot exactly at the stored LSN; under the other modes a change
committed between the LSN read and a row's read appears in both the snapshot and the stream, as with
Debezium (the conformance scenario "snapshot isolation modes" checks the tools agree, not that they are
exact). The rows are read `SELECT <captured columns> FROM [db].[schema].[table]`, in the include list's
table order then name order, markers as on Oracle. The snapshot can resume by table (RFC 0300's framework):
a restart reuses the stored LSN and skips the tables already finished.

## 7. Types

`sys.columns` gives type, precision, scale, length and nullability; the JDBC description in `tableChanges`
follows the recorded metadata (type code, `length`, `scale` per type, e.g. `datetime2(3)` → 93, 23, 3).

| SQL Server | Schema (adaptive) | Value |
| --- | --- | --- |
| `bit` | boolean | |
| `tinyint`, `smallint` | int16 | |
| `int` / `bigint` | int32 / int64 | |
| `real` / `float` | float / double | |
| `decimal`, `numeric` | `Decimal` (precision, scale) | per `decimal.handling.mode` |
| `money` / `smallmoney` | `Decimal` (19,4) / (10,4) | cast to `decimal` in the select list (§3) |
| `date` | `io.debezium.time.Date` | days |
| `time(0–3)` / `(4–6)` / `(7)` | `Time` (ms) / `MicroTime` / `NanoTime` | |
| `datetime`, `smalldatetime`, `datetime2(0–3)` | `Timestamp` (ms) | |
| `datetime2(4–6)` / `(7)` | `MicroTimestamp` / `NanoTimestamp` | |
| `datetimeoffset` | `ZonedTimestamp` | ISO-8601 with the stored offset, `scale` fraction digits |
| `char`, `varchar`, `nchar`, `nvarchar`, `text`, `ntext`, `xml`, `uniqueidentifier` | string | `char` padded; GUID upper case |
| `binary`, `varbinary`, `image`, `rowversion` | bytes | per `binary.handling.mode` |

`time.precision.mode=connect` maps time and timestamps to Kafka Connect's `Time`, `Timestamp` (milliseconds)
and `Date`. Column defaults (`sys.default_constraints`) appear as schema `default` values for the literal
forms Debezium's `SqlServerDefaultValueConverter` parses; any other expression gives no default, as there.

## 8. Capture instances and schema changes

A capture instance has a fixed column list. The DBA adds a column, then creates a second instance; at most
two exist per table. When the stream reaches the newer instance's start LSN, the connector switches to it and
emits an `ALTER` schema-change event positioned at that start LSN (`change_lsn` = `commit_lsn` = start LSN,
serial 0), so it sorts after the last old-shape row. A table that gets its first capture instance while the
connector runs emits `CREATE` and is streamed from its start LSN (Debezium: "new to be monitored"). The schema
history (RFC 0300) stores each table's columns as of an LSN, so a restart between the two instances picks the
right shape.

A column added without a new capture instance is absent from events, silently, in Debezium too. Preflight
and the running loop (once a minute) compare each table's columns with its newest instance's and warn with
the DBA statement that fixes it (RFC 0260's change proposal in the lakehouse).

## 9. Several databases

`database.names` lists databases on one instance. Each has its own offset, snapshot and capture-instance set;
the loop serves them in turn, one pass each, so a busy database cannot starve another. Topics carry the
database name. Metrics get a `database` label.

## 10. Configuration and accepted differences

Supported keys (besides the common ones of RFC 0300): `database.hostname`, `database.port`,
`database.instance` (resolved through the SQL Browser, UDP 1434), `database.user`, `database.password`,
`database.names`, `database.encrypt` (default `true`, Debezium's), `database.trustServerCertificate`,
`database.applicationIntent`, `data.query.mode`, `snapshot.isolation.mode`, `snapshot.lock.timeout.ms`,
`max.iteration.transactions`, `streaming.fetch.size`, `query.fetch.size`, `incremental.snapshot.option.recompile`
(accepted, no effect), `driver.*` (only `driver.encrypt`/`driver.trustServerCertificate`, which map to the two
connection keys; others are unsupported, named).

Accepted differences: none is needed by the scenarios. One known difference no scenario exercises:
Debezium converts a `datetimeoffset` through `java.sql.Timestamp`, so a value before the Gregorian reform
(1582) comes out days off (`0001-01-02 15:00 +14:00` → `0000-12-31T15:00:00+14:00`, recorded in the
spike); ekos-cdc writes the date the database holds. It is documented, not reproduced.

## 11. Contract findings (RFC 0300)

What Phase 2 changed outside the connector, as the plan asks:

1. **Topic and schema names.** `EnvelopeBuilder` built `<prefix>.<schema>.<table>`; SQL Server needs the
   database in both. Fixed with an `EnvelopeBuilder::topic_includes_database` flag (default off).
2. **The connector's thread model.** RFC 0300 assumed a blocking connector thread (the `oracle` crate is
   synchronous). `tiberius` is async; the SQL Server connector runs as a task on the pipeline's runtime and
   sends with `send().await`. The binary chooses by `connector.class`.
3. **Key classification, preflight, import, signal and validate** were Oracle functions called from the
   binary; they become per-connector through one `Connector` dispatch in the binary.
4. **The conformance harness** spoke Oracle only (`oracle` crate, `APP` schema, Oracle SQL in the shared
   scenarios). It gains a database seam (`Db`: setup, sessions, admin, markers, connection properties; files
   `db.rs`) and the shared scenarios gain per-database SQL where the dialects differ (`setup`/`sql` as a map
   keyed by database, `config_for`), keeping one file per scenario so a scenario cannot drift between
   databases. SQL Server sessions run with `IMPLICIT_TRANSACTIONS ON`, so a scenario's `COMMIT` means what
   it means on Oracle. The plan's "the shared library runs unchanged" holds for the steps (plain SQL both
   dialects accept); setups and PL/SQL blocks needed their T-SQL forms, and the type scenarios are per
   database by nature. The snapshot-marker rule became per database (`database.names`: one `last` each).
5. **The bronze sink** read Oracle's `commit_scn`/`txId` from `source`; it now reads a connector-neutral
   position (`commit_lsn` and `event_serial_no` on SQL Server) through one function per source connector.
6. **Filters** gained `Filters::schema` (the schema-level lists alone): SQL Server describes every table of
   the database whose schema is captured, which needs that test without the table lists.
7. **`SchemaHistoryStore` is `Send`, not `Sync`.** An async connector that awaits while holding `&self`
   needs its state `Sync`; the SQL Server connector sends through a free function that borrows only the
   channel, so the store's bound stays as it is.

## 11a. Preflight

`ekos-cdc preflight` checks, and prints the DBA script for what is missing: CDC enabled on each database
(`sys.databases.is_cdc_enabled`), a capture instance for each included table and its column list against the
table's (a column added after the instance was created: the statement for a second instance), SQL Server
Agent running (`sys.dm_server_services`, when the user may see it), the capture user's access (`SELECT` on
each captured table and on schema `cdc`), `ALLOW_SNAPSHOT_ISOLATION` when that mode is chosen, and column
types the connector does not capture (with the `column.exclude.list` entry). It never enables anything.
Not checked yet: gating-role membership, the cleanup job's retention against the expected downtime.

## 11b. The lakehouse

Exit criterion 4 (`lakehouse plan` proposes `cdc` for SQL Server tables) needs more than this connector:
ekos-lakehouse's source engines are PostgreSQL and Oracle (RFC 0255 `EngineSpec`), and its plan reads the
source catalog from the EKOS ledger, which has no live SQL Server catalog reader (`[[databases]] kind` is
`oracle`, `postgres`, `clickhouse`). A SQL Server source engine — live catalog in EKOS, type map, batch
extraction and reconcile through Trino's `sqlserver` connector — is its own piece of work, the size of RFC
0216 for Oracle. Until it exists, ekos-cdc writes SQL Server changes into bronze through its Iceberg sink
directly (`ekos.sink.iceberg.create.tables=true`), and the end-to-end demo reconciles with Trino (§12).

## 12. Tests

- Unit: LSN parsing and order, the update-mask bit rule, serial numbering, the merge across tables (planted
  interleavings), offset round trip with Debezium's layout, every type through every handling mode.
- Conformance (`scenarios/shared` + `scenarios/sqlserver`): the plan's list; `golden` mode in CI with the
  SQL Server container (no native client), `live` against Debezium before a release.
- End to end (exit criterion 3): AdventureWorks order created, changed and deleted, into Kafka and bronze;
  reconciliation V1–V3.

## 13. Decisions

| Id | Decision |
| --- | --- |
| S1 | 2019 and 2022 supported; 2022 tested here; 2019 listed "expected to work" until a run is recorded |
| S2 | Azure SQL Database / Managed Instance: untested in v1 (no subscription in the test window) |
| S3 | SQL logins in v1; Entra ID next; Kerberos later |
| S4 | Default `data.query.mode` is Debezium's: `direct` |
| S5 | No capture path without CDC tables |
| D1 | `tiberius` with rustls; no native client, so the connector is in the default build and CI runs it |
