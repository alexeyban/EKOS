# RFC 0302: ekos-cdc Oracle connector on LogMiner

**Status:** accepted (2026-12-15, the user's instruction to build Phase 1 end to end)
**Program:** RFC 0299 (Data Platform), Phase 1. **Builds on:** RFC 0300 (ekos-cdc architecture), RFC 0301
(conformance harness). Drafted in the program as "RFC 0273".
**Inputs:** spike P1.1 (`ekos-cdc/spikes/oracle-logminer/FINDINGS.md`, verdict GO with three conditions), and
Debezium 3.7.1.Final's own output recorded against Oracle Database Free 23.26 (`ekos-cdc/conformance/golden/`).
**Code:** repository `ekos-cdc`, crate `cdc-connector-oracle`.

## 1. Problem

ekos-cdc's first connector must read Oracle changes through LogMiner and emit events a Debezium 3.7 consumer
cannot tell apart from the Debezium Oracle connector's own (RFC 0300 §Event format), measured by RFC 0301's
harness. The spike proved the mining loop, transaction handling and restart; it also found three places
where a straightforward design loses or corrupts data. This RFC fixes the connector's design around them.

## 2. Scope of v1

| In | Out (listed, later) |
| --- | --- |
| Oracle 19c and later, single instance, CDB/PDB and non-CDB | RAC (several redo threads are modelled in the offset, not tested) |
| LogMiner with the online catalog, plus the hybrid fallback (§5) | `redo_log_catalog` (deprecated by Debezium), XStream, OpenLogReplicator |
| `snapshot.mode` `initial`, `initial_only`, `no_data`/`schema_only`, `when_needed`, `never` | `always`, `recovery`, `configuration_based`, locking modes |
| Types in §6, `decimal.handling.mode` precise/double/string, `time.precision.mode` adaptive/connect | `lob.enabled=true` (LOB columns carry the unavailable placeholder, as Debezium's default) |
| Delete tombstones, `message.key.columns`, include/exclude lists, `skipped.operations` | Transaction metadata topic, incremental snapshots (RFC 0304) |

## 3. Mining loop

One window at a time, on a dedicated blocking thread (the `oracle` crate is synchronous), rows handed to the
async pipeline over a bounded channel:

1. Read `CURRENT_SCN`, then update and commit the flush table (`LOG_MINING_FLUSH` in the capture user's
   schema, created if missing). The commit's SCN is higher, so LGWR has written every redo record below
   `CURRENT_SCN`. The window ends at `min(CURRENT_SCN - 1, start + window size)`: redo can still be allocated
   at `CURRENT_SCN` itself after the read.
2. Choose files: archived copies first (`V$ARCHIVED_LOG`, `dest_id` from `log.mining.archive.destination.name`
   or the first valid destination, `status = 'A'`, not deleted), online members for the rest, one file per
   (thread, sequence). If no file covers the start SCN, stop with "position no longer available"
   (`snapshot.mode=when_needed` re-snapshots instead).
3. `DBMS_LOGMNR.ADD_LOGFILE` each, `START_LOGMNR(STARTSCN, ENDSCN, DICT_FROM_ONLINE_CATALOG)`.
4. Select `V$LOGMNR_CONTENTS` in `(start, end]`: `SRC_CON_NAME` = the PDB (when set), operation codes 1, 2, 3
   (DML), 5 (DDL), 6 (START), 7 (COMMIT), 36 (ROLLBACK), 9/10/11 (LOB, to recognise and drop), 255
   (UNSUPPORTED); DML restricted to owners named by the include list. SCN columns read with `TO_CHAR`.
5. `END_LOGMNR` always, also after an error.

Window size adapts: it starts at `log.mining.batch.size.default` (20,000 SCNs), doubles up to
`log.mining.batch.size.max` (100,000) while the window is full, halves down to `log.mining.batch.size.min`
(1,000) when caught up. Sleep `log.mining.sleep.time.default.ms` (1,000) when caught up, so an idle source
gets one flush commit a second, not fifty. Defaults are Debezium's.

The mining session sets `NLS_DATE_FORMAT`, `NLS_TIMESTAMP_FORMAT`, `NLS_TIMESTAMP_TZ_FORMAT` and
`NLS_NUMERIC_CHARACTERS`: `SQL_REDO` renders values with them.

## 4. Transactions

The shared transaction buffer (`cdc-runtime`, RFC 0300) holds rows by XID across windows:

- `START` opens a transaction and records `start_scn`, start time and `USERNAME` (filled only in the window
  that reads a transaction's first redo; later windows say `UNKNOWN` — spike finding).
- DML appends an event. `CSF = 1` rows are joined until the row with `CSF = 0`.
- A row with `ROLLBACK = 1` removes the latest buffered event with the same `ROW_ID` (savepoint rollback).
- `ROLLBACK` drops the transaction; `COMMIT` releases it, in commit order, with `commit_scn` = the commit
  row's SCN and `commit_ts_ms` = its time.
- `source.txSeq` numbers a transaction's events from 1 (Debezium 3.7 behaviour).
- Memory per process is bounded by `ekos.buffer.memory.limit`; beyond it a transaction's events spill to
  `ekos.buffer.spill.dir` and are read back at commit.

## 5. Schema history and the hybrid fallback

The online catalog describes a table as it is *now*. A row written under any earlier table version comes
back undecoded (`"COL 2" = HEXTORAW('6131')`) — including rows written after an `ADD COLUMN` once a later
`DROP COLUMN` ran (spike). So:

- **Schema history** stores each captured table's structure versioned by SCN: captured at snapshot (or
  start), then appended at every DDL the miner sees for a captured table, by re-reading `ALL_TAB_COLUMNS`
  for that table after the DDL commits. A schema-change event goes to the `<topic.prefix>` topic when
  `include.schema.changes=true` (default), with the DDL text.
- **Decoding:** a row with column names is decoded by name against the version valid at its SCN. A row with
  `COL n` names is decoded by position (`COL n` is the n-th column of that version) and each `HEXTORAW` value
  through Oracle's storage format: NUMBER, DATE, TIMESTAMP, VARCHAR2/CHAR (database character set),
  NVARCHAR2/NCHAR (national set, AL16UTF16), RAW, BINARY_FLOAT/DOUBLE. A type with no decoder stops the
  connector naming the table and SCN (`event.processing.failure.handling.mode` decides: fail, warn, skip).
  Never guess.

## 6. Types

Values follow Debezium 3.7's Oracle mapping; the golden recordings are the specification and each row below
is a golden test.

| Oracle | Schema (default modes) |
| --- | --- |
| `NUMBER(p,0)` | p < 3 `int8`, p < 5 `int16`, p < 10 `int32`, p < 19 `int64`, else `Decimal` |
| `NUMBER(p,s)`, s > 0 | `org.apache.kafka.connect.data.Decimal` (bytes, `scale`, `connect.decimal.precision`) |
| `NUMBER`, `FLOAT` | `io.debezium.data.VariableScaleDecimal` |
| `BINARY_FLOAT`, `BINARY_DOUBLE` | `float32`, `float64` |
| `CHAR`, `NCHAR`, `VARCHAR2`, `NVARCHAR2` | `string` |
| `DATE` | `io.debezium.time.Timestamp` (ms) |
| `TIMESTAMP(p)` | p ≤ 3 `Timestamp`, p ≤ 6 `MicroTimestamp`, else `NanoTimestamp` |
| `TIMESTAMP WITH [LOCAL] TIME ZONE` | `io.debezium.time.ZonedTimestamp` (string) |
| `RAW` | `bytes` |
| `CLOB`, `NCLOB`, `BLOB` | `string` / `bytes`; values in streaming are `unavailable.value.placeholder` |

`decimal.handling.mode=double|string` and `time.precision.mode=connect` change these as Debezium does.

## 7. Snapshot

At SCN `S`: read the oldest open transaction's start SCN **from a PDB session** (`V$TRANSACTION` in
`CDB$ROOT` shows a common user no PDB transaction unless `CONTAINER_DATA` is widened — silent loss found by
the spike), capture each table's schema, then `SELECT … AS OF SCN S`, split into key ranges read in parallel
(`snapshot.max.threads`). Events are `op = r`, `source.snapshot` `first` / `true` / `last_in_data_collection` /
`last` as Debezium marks them. Streaming starts at the oldest open transaction's start; a transaction
committed at or below `S` is skipped. A finished range is recorded in the offset, so an interrupted snapshot
resumes (RFC 0300 accepted difference).

## 8. Offsets

The offset has Debezium's keys, so `ekos-cdc import --from-debezium` works in both directions:

| Key | Meaning |
| --- | --- |
| `scn` | Resume point: one below the oldest open transaction's start SCN, or the last window end |
| `commit_scn` | `scn:thread:xid` per redo thread: the last commit emitted on that thread |
| `txId`, `txSeq` | The transaction and event sequence last emitted (exact restart inside a transaction) |
| `snapshot_scn`, `snapshot`, `snapshot_completed` | Snapshot state; commits at or below `snapshot_scn` were in the snapshot |

A transaction is skipped on replay when its commit is below the stored `commit_scn` of its thread, or equal
with the same XID; inside the stored transaction, events up to `txSeq` are skipped.

## 9. Preflight

`ekos-cdc preflight` changes nothing; it reports and prints the DBA script: ARCHIVELOG, minimal supplemental
logging, `(ALL) COLUMNS` on each captured table, the capture user and the grants below, archived log
retention. Grants (spike-measured; a subset of Debezium's documented list): `CREATE SESSION`,
`SET CONTAINER`, `LOGMINING`, `EXECUTE ON DBMS_LOGMNR`, `SELECT` on `V_$DATABASE`, `V_$LOG`, `V_$LOGFILE`,
`V_$ARCHIVED_LOG`, `V_$LOGMNR_CONTENTS`, `V_$LOGMNR_LOGS`, `V_$TRANSACTION`, `CREATE TABLE` (flush table),
`FLASHBACK` and `SELECT` on captured tables, `SELECT` on `ALL_TAB_COLUMNS`/`ALL_CONSTRAINTS` (public).

## 10. Tests

- Pure: `SQL_REDO` parser, storage-format decoders (checked against `DUMP()`), type conversion per mode,
  transaction buffer (rollback, savepoint, CSF, spill), offset skip rules.
- Golden: every scenario of RFC 0301 recorded from Debezium 3.7.1 replays to identical events.
- Live (`EKOS_CDC_LIVE=1`): the conformance harness against Oracle Free; the spike's restart test against the
  real connector.

Conformance scenarios added by this RFC: snapshot with a transaction open across the snapshot SCN; DDL while
the reader lags (`ADD COLUMN` then `DROP COLUMN` before either is mined); a transaction mined across many
windows; a row with a CLOB.

## 11. Decisions

- **Online catalog + own decoder, not `redo_log_catalog`.** Debezium deprecated the redo-log catalog; it also
  writes the dictionary into the redo at every switch. The decoder is small (spike: NUMBER, DATE, TIMESTAMP,
  VARCHAR2 decoded from recorded bytes) and makes DDL during lag safe.
- **Debezium's offset keys, not our own.** Migration from Debezium (and back) is a stated goal.
- **LOB values out of v1.** Debezium's default is the same; the merge of `EMPTY_CLOB()` + LOB writes into one
  event is specified for the later RFC.

## 12. Implementation notes (2026-12-15, ekos-cdc 0.1.0)

Built in `alexeyban/ekos-cdc` the same day. Recording Debezium 3.7.1.Final against the conformance
database settled questions the documentation does not answer; each is now a rule in the connector and a
scenario in `conformance/`:

- `source.ssn` is 0 on every event (1,839 of 1,839 recorded), whatever `V$LOGMNR_CONTENTS.SSN` says.
- A streaming schema-change event's `source.txId` and `source.commit_scn` are the **last captured
  transaction's** XID and commit SCN, not the DDL's own; its `ddl` is `SQL_REDO` without the `;`.
- Snapshot markers: `first`, `first_in_data_collection`, `last_in_data_collection`, `last`; tables in
  include-list order; in a snapshot without data rows the last schema-change event is `last`.
- Schema-change events at snapshot cover every table of the captured schemas (not only included ones),
  with `DBMS_METADATA.GET_DDL` text (`STORAGE` and `SEGMENT_ATTRIBUTES` off, `SQLTERMINATOR` on).
- With `lob.enabled=false`, Debezium emits what LogMiner gives: `EMPTY_CLOB()` → `null`, the LOB write as its
  own `u` event, absent LOB columns as the placeholder. §2's merge step is not needed for compatibility.
- `message.key.columns` keeps the column's nullability in the key schema.
- A flashback read within seconds of a DDL on the table fails with ORA-01466; the snapshot waits for an SCN
  every captured table can be read at.
- **Debezium's default `online_catalog` strategy stops** ("Oracle LogMiner is unable to re-construct the
  SQL") whenever a row written before a DDL is mined after it, which happened in both DDL scenarios even
  without deliberate lag. The DDL scenarios therefore compare against Debezium's `hybrid` strategy, and
  ekos-cdc's output — including rows it decodes from raw storage bytes (§5) — equals it.

Conformance and performance results: `ekos-cdc/COMPATIBILITY.md`.
