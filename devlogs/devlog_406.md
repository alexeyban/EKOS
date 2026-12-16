# Devlog 406 — Phase 2: ekos-cdc reads SQL Server (RFC 0305), identical to Debezium, AdventureWorks into bronze

**Date:** 2026-12-16
**PRs:** none (pushed to `main` in EKOS and `alexeyban/ekos-cdc`)
**Branch:** main → main

---

## Summary

Phase 2 of the Data Platform program (RFC 0299) built ekos-cdc's second connector, SQL Server, from the
plan "ekos-cdc SQL Server: Phase 2 plan" (its "RFC 0276" is filed as RFC 0305). The connector reads SQL
Server's own CDC change tables, as Debezium does, through a pure-Rust TDS driver, so it needs no native
client and runs in CI. Against Debezium 3.7.1 on SQL Server 2022 it is identical on all 29 SQL Server
scenarios (6 shared with Oracle, 23 SQL Server's own), event by event, with no accepted difference; the
Oracle side stays at 17 of 17. AdventureWorks2022 went end to end: an order created, changed and deleted
reached Kafka and Iceberg bronze at the same commit LSNs, and all 68 tables reconcile row by row. Being
the second connector, it was also the test of RFC 0300's contract: seven places outside the connector had
to change (RFC 0305 §11). What is not done: the lakehouse's own `cdc` mode for SQL Server, which needs a
SQL Server source engine first (RFC 0305 §11b), incremental snapshots for SQL Server, and the video.

---

## P2.1 — the spike: Debezium recorded, not read about

### Problem / motivation
The plan's SQL Server details were written from working knowledge and asked the spike to check each one.
Debezium's source (Apache-licensed, read at the 3.7.1.Final tag) and its recorded output settled them.

### What was found (RFC 0305 §3)

| Plan said | Debezium 3.7.1 does |
| --- | --- |
| Default `data.query.mode` is presumably `function` | `direct` (reads the change tables joined with `cdc.lsn_time_mapping`) |
| Primary-key update → delete + insert | Yes, and **without** the `__debezium.oldkey`/`newkey` headers Oracle's split update carries |
| `event_serial_no` = order in the transaction | 1 per insert/delete, 2 per update; adds up only while consecutive events share (commit, change) LSN |
| — | An unchanged LOB column is NULL in an update's before image; Debezium writes the placeholder only when the `__$update_mask` bit is clear |
| — | `source.ts_ms` is `tran_end_time` at the server's current UTC offset, millisecond precision |
| — | Schema-change events: `ddl` null in the snapshot, `"N/A"` while streaming |
| — | A string default `('a(b)')` becomes `"b"` (parser cuts at the last `(`) — matched |
| — | A `datetimeoffset` before 1582 comes out days off (Java calendar) — not matched, documented |

`tiberius` 0.13 reads every type; `money`/`smallmoney` arrive as `f64` and lose digits, so the select list
casts them to `decimal`.

---

## RFC 0305 — the connector

### What was built

| Piece | Where (ekos-cdc) |
| --- | --- |
| Config, key classification, source schema, `run` (async task) | `crates/cdc-connector-sqlserver/src/lib.rs` |
| LSN type (Debezium's `xxxxxxxx:xxxxxxxx:xxxx` form) | `lsn.rs` |
| Catalog: tables, columns (alias and CLR types), keys, defaults, capture instances | `catalog.rs` |
| Types → Connect schemas and values in every handling mode; JDBC descriptions for `tableChanges`; defaults | `types.rs` |
| Compiled tables and the schema history by LSN | `table.rs` |
| Snapshot (five isolation modes, Debezium's locking), streaming (windows, merge, pairing, serials, resume, capture-instance switch, new tables), per-database passes | `connector.rs` |
| Offsets: a map database → Debezium's offset object; import of Connect's per-database entries | `offset.rs` |
| Schema-change records (Debezium's value schema, verbatim from the recording) | `schema_change.rs` |
| Preflight and the DBA script | `preflight.rs` |
| The binary picks the connector by `connector.class` | `crates/ekos-cdc/src/main.rs` |
| Harness database seam, per-database SQL in scenarios, SQL Server perf | `crates/cdc-conformance/src/db.rs`, `scenario.rs`, `perf.rs` |
| Test bed | `conformance/compose/sqlserver.yaml`, `conformance/scripts/prepare-sqlserver.sh` |
| 23 SQL Server scenarios, 6 shared ones given T-SQL | `conformance/scenarios/` |
| CI job `sqlserver-golden` | `.github/workflows/ci.yml` |
| AdventureWorks demo and reconciliation | `demo/adventureworks/` |

### Implementation details worth remembering
- **Merge order.** Rows of all change tables in one pass sort by (commit LSN, command id in `direct` mode,
  `__$seqval`, operation): row 3 lands right before its row 4. An old capture instance's rows at or past
  its stop LSN are dropped *before* sorting, or two instances' copies of one change interleave.
- **Resume.** The first pass after a restart re-reads the stored commit LSN and skips rows at or before the
  stored change LSN, counting rows at the stored change LSN against the stored serial number — Debezium's
  `eventSerialNoInInitialTx` rule. After a snapshot, the next pass starts after the snapshot LSN.
- **Thread model.** The connector is an async task. Its future must be `Send`, and `&self` held across an
  await would need the schema-history store to be `Sync`: messages go out through a free function that
  borrows only the channel.
- **Login TLS.** With `encrypt=false` TDS still encrypts the login, and rustls rejects SQL Server's
  self-signed X.509 v1 certificate. mssql-jdbc does not validate it in that case, so neither does ekos-cdc.
- **Snapshot description.** At the snapshot Debezium describes every table of the database whose schema is
  captured (not only included tables), each cut to its capture instance's columns with positions
  renumbered 1..n, computed columns `generated`, alias types by their declared name with the base type's
  JDBC code.

### Decisions
- Debezium's default query mode (`direct`), not the plan's guess.
- No retention-loss detection in v1: telling cleanup from a recreated instance needs state the catalog does
  not keep; documented, follow-up.
- A key column left out by `column.exclude.list` leaves a partial key, as Debezium builds it; preflight warns.
- The lakehouse's SQL Server engine is its own RFC; ekos-cdc's sink creates bronze tables for the demo.

---

## Bugs found and fixed

| Bug | Found by | Fix |
| --- | --- | --- |
| Columns of user-defined alias types (`dbo.Name`, …) vanished for a capture user without `VIEW DEFINITION`: SQL Server hides the type, and an inner join on `sys.types` dropped the column | AdventureWorks reconciliation, 30 of 68 tables | Left joins only; preflight reports hidden alias types |
| CLR-typed columns (`hierarchyid`, `geography`) dropped from the catalog: all share system type 240, which no `sys.types` row names | Preflight passing too easily on AdventureWorks | Keep their own type name |
| A capture user without grants sees no table, so preflight had nothing to script | AdventureWorks preflight | Grants and a DBA-side enable loop by schema, then "run preflight again" |
| An excluded key column made the record key null | AdventureWorks reconciliation | Key = remaining key columns (Debezium's) |
| `real` printed by its double widening (`3.399999952144364e38`) | `types-numeric` | Shortest float form |
| `datetime2(7)` past 2262 overflowed | `types-time` | Null, as Debezium |
| Snapshot schema events: `generated`, positions, alias type names, `ddl "N/A"` while streaming | `column-subset`, `types-text`, `capture-instance-switch` | As recorded |
| Harness: one `last` snapshot marker per run assumed one database | `two-databases` | Per database |
| Harness: an earlier scenario's leftover tables entered the next one's snapshot schema events | Every scenario after `capture-instance-switch` | SQL Server setup drops all of `APP` |
| Golden mode: commit times at ms precision coincide or not from run to run; `rowversion` is the database's counter | First golden run | Times masked for SQL Server in golden mode; `golden_ignore` |
| Perf load measured one fsync per commit (175 tx/s); delayed durability is refused with CDC on | First perf runs | 10 sessions in parallel |
| A database whose capture job had not run yet has no maximum LSN, and the snapshot exited; waiting inside the snapshot transaction deadlocked with the capture job | CI's `sqlserver-golden` on fresh databases | Wait before the transaction opens |
| Harness: a `start` sentinel row read by the snapshot counted as "streaming", so with two databases the workload began while the second was still snapshotting | CI's `sqlserver-golden` (slower runner) | Only a streamed insert counts |

---

## Results

- **Conformance, live against Debezium 3.7.1:** SQL Server 29 of 29 (`conformance/runs/live-sqlserver-final.log`,
  release build), Oracle 17 of 17 re-run after the shared changes (harness seam, envelope flag, sink
  positions). Golden mode: 28 of 28 SQL Server scenarios locally and in CI's new `sqlserver-golden` job
  (`kill-streaming` is live-only, as on Oracle). ekos-cdc commits `ca77827`, `4d59ef2`.
- **AdventureWorks2022:** 68 tables, 759,243 rows snapshotted, both instances streaming after 55 s; order
  75125's three transactions became 25 events (the database's own triggers write the header totals and
  `TransactionHistory`), in Kafka and bronze at the same commit LSNs; reconciliation 68 of 68 (V1 counts,
  V2 non-null per column, V3 row by row over 759,246 rows), planted control caught.
- **Performance (one run each, 100,000 single-row transactions from 10 sessions):** all events in Kafka
  105.4 s (ekos-cdc) vs 110.8 s (Debezium), ~950 events/s, both paced by SQL Server's capture job; peak
  memory 41 MiB vs 806 MiB for the Kafka Connect container; start to first event 2.8 s vs 2.2 s.
- **Tests:** ekos-cdc workspace tests and clippy clean; new unit tests for LSNs, the update mask, merge order,
  serial numbers, offsets, types, defaults, key columns, schema-change descriptions, sink positions.

---

## Knowledge Captured

- **SQL Server hides metadata the login may not see, silently.** `sys.tables` lists nothing to a user
  without `SELECT`, `sys.types` hides user-defined types without `VIEW DEFINITION`. Any catalog query a
  low-privilege capture user runs must left-join and report what it could not see; an inner join turns a
  permission gap into missing columns with no error.
- **CLR types share `system_type_id` 240.** Join on `user_type_id` for their name.
- **sqlcmd defaults `QUOTED_IDENTIFIER OFF`;** AdventureWorks' indexed computed columns refuse DML then.
  Scripts that write to it set it on.
- **Delayed durability cannot be enabled while CDC is on** (error 22892).
- **The capture job paces everything:** by default 500 transactions × 10 scans, then 5 s; about 950
  events/s on this host. A "real-time" claim for SQL Server must state it; end-to-end lag is the job's.
- **`docker exec -i` inside a `while read` loop eats the loop's input.** Use `docker exec` without `-i`
  or redirect from `/dev/null`.
- **Debezium's snapshot of a multi-database connector** marks `first` … `last` once per database.
- **Golden recordings and commit times.** Positions map to ordinals, but times at millisecond precision
  that coincide in one run and not in the next break the mapping; mask them per connector.
- **Never wait for the capture job inside a REPEATABLE READ transaction** that has read
  `fn_cdc_get_max_lsn()`: the job writes `cdc.lsn_time_mapping` and the two deadlock (error 1205).
- **A readiness probe must observe the state it claims.** "Saw a `start` row" was true of a snapshot read
  too; CI's slower runner exposed it only once there were two databases to snapshot.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/docs/rfcs/0305-ekos-cdc-sqlserver.md` | New: the SQL Server connector, the spike's findings, contract findings, the lakehouse dependency |
| `TODO.md` | Phase 2 section: done items, the lakehouse engine and follow-ups |
| `CLAUDE.md` | Highest RFC 0305, devlog_406, ekos-cdc RFC range |
| `devlogs/devlog_406.md` | This devlog |
| ekos-cdc (separate repository) | `cdc-connector-sqlserver` crate; core, sink, harness and binary changes of RFC 0305 §11; scenarios, goldens, compose, scripts; docs, CHANGELOG, COMPATIBILITY.md; `demo/adventureworks` |
