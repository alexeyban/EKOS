# RFC 0304: ekos-cdc incremental snapshots and the signal table

**Status:** accepted (2026-12-16, the user's instruction to continue Phase 1 end to end)
**Program:** RFC 0299 (Data Platform), Phase 1, subtask P1.12. Drafted in the program as "RFC 0275".
**Builds on:** RFC 0300 (ekos-cdc architecture), RFC 0302 (Oracle connector), RFC 0301 (conformance harness).
**Code:** `ekos-cdc` crate `cdc-connector-oracle` (`incremental.rs`), `cdc-conformance` (two normalisation
rules), scenario `conformance/scenarios/oracle/incremental-snapshot.yaml`.

## 1. Problem

A table added to a running capture, or one whose consumers lost data, needs its rows again without
stopping the stream. Debezium does this with an *incremental snapshot*: an `execute-snapshot` row in the
signal table starts it, and the table is read in key-ordered chunks while streaming goes on. Existing
Debezium users send that signal from scripts and tools. ekos-cdc must accept it, and a Debezium consumer
must not be able to tell the output apart from Debezium's.

## 2. What Debezium 3.7.1 does (recorded 2026-12-16 against Oracle Free 23.26)

These observations come from recording the scenario in §6 in `record` mode:

- **Trigger.** `signal.data.collection=FREEPDB1.APP.DBZ_SIGNAL`, a table of `ID VARCHAR2(42)`,
  `TYPE VARCHAR2(32)` and `DATA VARCHAR2(2048)`. It must be in `table.include.list`, and its rows are
  emitted like any captured table's.
- **Watermarks.** For each chunk (`incremental.snapshot.chunk.size`), the connector inserts and commits
  `<uuid>-open` (type `snapshot-window-open`), reads the chunk, then inserts and commits `<uuid>-close`.
  Both rows' `DATA` carry the time and the correlation id. 350 rows in chunks of 100 took five windows:
  four with rows and an empty one that ends the table.
- **Row events.** Each row is emitted as `op: r` with `source.snapshot: "incremental"`, after the close
  row's own event. The rest of the source block is the close row's: its `txId`, `scn`, `commit_scn`,
  `rs_id`, `row_id`, `user_name` (the connector's own user), `start_scn` and `commit_ts_ms`, plus
  `txSeq: 1`.
- **Concurrent changes.** An update, a delete and an insert committed while the snapshot ran were
  streamed as `u`, `d`, `c`. The chunk rows reflect them: the updated row read in its new state, the
  deleted row absent, the inserted row present.

## 3. Design

The DBLog algorithm, as Debezium implements it:

1. **Request.** A committed insert into the signal table of type `execute-snapshot` (data type
   `incremental`, the default) matches its `data-collections` against the captured tables. Each entry is
   an anchored regular expression over `DB.SCHEMA.TABLE`, as Debezium matches it. A second request queues
   its tables behind the running one.
   - `stop-snapshot` removes the listed tables, or all of them.
   - `additional-conditions` and `blocking` snapshots are refused with an error in the log; the signal is
     not acted on.
2. **Chunk.** After a mining window, with a snapshot running and no chunk in flight:
   - Read the table's largest key, once per table. Rows inserted above it later are streamed, not
     snapshotted.
   - Commit the open watermark.
   - Read up to `incremental.snapshot.chunk.size` rows after the last emitted key and at or below the
     largest, in key order. Values are converted as the initial snapshot converts them. Keys are compared
     as typed values: numbers, text, `DATE` and `TIMESTAMP`. Composite keys are compared
     lexicographically, written out because Oracle has no row-value comparison.
   - Commit the close watermark.
3. **Window.** When the stream reaches the open row, the window opens. Every change committed inside
   it to a key of the chunk drops that row from the chunk, because the streamed change is newer. At the
   close row the remaining rows are emitted with the close row's source block, `snapshot` set to
   `incremental`. A window whose id is not the connector's own is ignored: another connector shares the
   table. An empty chunk ends the table.
4. **Restart.** The running snapshot (correlation id, tables left, last emitted key, largest key) is
   kept in the offset as `ekos_incremental`. A restart reads the in-flight chunk again with new
   watermarks; the old watermarks, mined later, are not its own and are ignored. Debezium's own offset
   encoding of the same state is not reproduced: an offset taken over from Debezium during an
   incremental snapshot restarts the snapshot from its request.
5. **Grants.** The capture user needs `INSERT` on the signal table (Debezium documents the same).
   `preflight` lists the signal table among the captured tables.

## 4. Configuration

| Key | Default | |
| --- | --- | --- |
| `signal.data.collection` | — | `DB.SCHEMA.TABLE` of the signal table (the PDB's name in a CDB) |
| `incremental.snapshot.chunk.size` | 1024 | Rows per chunk |
| `signal.enabled.channels` | `source` | Only the signal table is read; the Kafka and JMX channels are not |

## 5. Not in this RFC

- Read-only incremental snapshots (no watermark writes).
- Additional conditions.
- Blocking snapshots.
- The Kafka signal channel.
- Notifications.
- `pause-snapshot` / `resume-snapshot`.

## 6. Tests

- **Pure:** signal parsing, data-collection matching, composite-key comparison, and the window dropping
  rows changed inside it.
- **Conformance:** `incremental-snapshot` runs both tools on one signal row: 350 rows in chunks of 100,
  after an update, a delete and an insert have been streamed. The harness gains two normalisation rules
  (RFC 0301):
  - Rows on the signal topic whose `TYPE` is `snapshot-window-*` are dropped. Each tool writes its own,
    and both tools see both tools' rows.
  - An `incremental` row's copied close-row position (the fields in §2) is masked, and such rows are
    compared as a set per table, as initial-snapshot rows are.
- **What it cannot show.** A change committed while the snapshot runs is not compared across tools.
  Each tool's windows fall at different times. The first full run had the insert of row 351 committed
  after ekos-cdc read the table's largest key but before Debezium did. So ekos-cdc streamed the row as
  a create, and Debezium snapshotted it too. Both are correct under the algorithm, and the scenario now
  commits its changes before the signal. The drop rule is covered by the unit test.
