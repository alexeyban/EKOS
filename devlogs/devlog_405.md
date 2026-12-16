# Devlog 405 — Phase 1 closed: ekos-cdc into bronze, the `cdc` load mode, incremental snapshots, iDempiere end to end

**Date:** 2026-12-16
**PRs:** none (pushed to `main` in three repositories)
**Branch:** main → main (EKOS; `alexeyban/ekos-cdc`; `alexeyban/ekos-lakehouse`)

---

## Summary

Phase 1 of the Data Platform program (RFC 0299) is closed. Three pieces were built:
- **Iceberg sink.** ekos-cdc writes Oracle changes straight into ekos-lakehouse's bronze tables, with no
  duplicate after a `kill -9` (RFC 0303).
- **The `cdc` load mode.** `lakehouse plan` proposes `cdc` where ekos-cdc's preflight passes, and the
  lakehouse generates, runs, watches and reconciles it.
- **Incremental snapshots.** ekos-cdc reads a table again through Debezium's signal table, identically
  to Debezium (RFC 0304).

The exit condition was met on iDempiere 12 running on Oracle XE. A sales invoice was created, changed and
deleted in iDempiere's own web UI, driven by a headless browser. It appeared in Kafka and in bronze as
the same three changes with the same commit SCNs. Reconciliation V1–V3 then ran over all 850 streamed
tables: 849 green, and M_COST correctly flagged. Debezium conformance is 17 of 17 with no accepted
difference.

---

## RFC 0303 — CDC into bronze

### Problem / motivation
Bronze was loaded by scheduled `SELECT`s through Trino, which misses deletes between key-set diffs and
loads a full table every hour. The program's Phase 1 exit asks for an invoice's life in Oracle to appear
in bronze through CDC, with reconciliation green and crash recovery exact.

### What was built

| Piece | Where |
| --- | --- |
| Iceberg sink: Arrow/Parquet through iceberg-rust 0.11, REST catalog (Polaris), S3 (SeaweedFS) | ekos-cdc `crates/cdc-sink-iceberg` |
| Value conversion per (Connect type, Iceberg type); 40-digit `NUMBER` rounding | `convert.rs` |
| Progress + replay drop rule, with a property test over random crash/replay points | `progress.rs` |
| `Sink::flush` / `Sink::retry_safe`; the pipeline flushes before each offset store; progress lines | `cdc-runtime/src/pipeline.rs` |
| Snapshot restarts at its own SCN; no offsets inside a transaction with this sink | `cdc-connector-oracle` |
| `preflight --json`, `${env:}` inside values | `ekos-cdc`, `cdc-core` |
| `LoadMode::Cdc`, `CdcTarget` in the lock, `cdc/<source>.properties` | ekos-lakehouse `crates/bronze/src/cdc.rs` |
| Plan proposal, `lakehouse cdc preflight|run|status|resnapshot`, progress facts, reconcile wait | `crates/lakehouse-ext/src/cdc.rs` |
| `LakehouseCdcProgress` registry row | EKOS `kir/src/custom_kinds.rs` |

### Implementation details worth remembering
- **Idempotence.** The sink commits each table's position in the table property `ekos-cdc.progress`,
  in the same Iceberg transaction as the data. It holds the highest commit SCN, plus how many events of
  each transaction at that SCN are held. A table property survives other writers' snapshots (Trino
  maintenance, `lakehouse sync`); a snapshot summary does not.
- **Offsets inside a transaction.** Counting events per transaction is exact only if a replay starts at a
  transaction's first event. With the Iceberg sink the connector therefore stores no offset between the
  1,024-event chunks of a large transaction (`ekos.offset.mid.transaction`, default off for `iceberg`).
- **Snapshot.** A table's snapshot rows are written to data files as they come and committed once. A
  restart snapshots again at the stored SCN (`AS OF SCN`, unless ORA-01555/08180/08181/01466), so a table
  already committed is dropped by the sink.
- **Commit time.** Rows are committed on `Sink::flush`, which the pipeline calls before storing an
  offset (10 s by default with this sink), so an offset never points past uncommitted data. A sink
  error stops the process (`retry_safe() == false`) instead of being retried with half-applied state.
- **Lakehouse settings.** `[extensions.lakehouse.cdc]` holds the capture user, the CDB service, the PDB,
  the binary and the signal table. The secret-free `CdcTarget` is recorded in `lakehouse.lock.json` only
  when set, so every existing lock file is byte-identical (the RFC 0255 identity test checks this).
- **Reconcile wait.** `lakehouse reconcile` reads the source's current SCN and waits until ekos-cdc's
  stored offset reaches it. That offset is written only after the sink committed. A table's own
  `commit_scn` would not do: it moves only when that table changes.
- **Restart.** `cdc run` reads the existing tables and columns in one query and creates only what is
  missing. A restart of 850 tables went from about 15 minutes to seconds.

### Decisions
- **The sink lives in ekos-cdc; the table belongs to the lakehouse.** The lakehouse creates bronze from
  its own Oracle type map, so `full`, `incremental` and `cdc` land identical tables and silver is
  untouched. The generated configuration sets `create.tables=false` and `evolve=ignore`. `evolve=add` is
  for standalone use.
- **Bronze stays append-only.** No equality deletes and no `MERGE`; silver keeps the latest row per key.
- **LOB tables stay batch.** ekos-cdc 0.1 has no `lob.enabled`, so an update would land the LOB as
  `NULL`. 51 of iDempiere's 901 tables stay in a batch mode, and the plan says why for each.

---

## RFC 0304 — incremental snapshots

### What was built
- `signal.data.collection` and `incremental.snapshot.chunk.size` are honoured; `execute-snapshot`
  (incremental) and `stop-snapshot` are acted on (`cdc-connector-oracle/src/incremental.rs`).
- DBLog windows: the connector commits an open watermark, reads a key-ordered chunk, and commits a close
  watermark. A change inside the window drops the chunk's row, and the close row's position is copied
  onto the emitted `r` rows.
- The running state is kept in the offset (`ekos_incremental`). `preflight` checks the `INSERT` grant on
  the signal table.
- New commands: `ekos-cdc signal --table` and `lakehouse cdc resnapshot`. Tables added to the include
  lists after the snapshot are adopted into the schema history at resume.
- The harness has a new `incremental-snapshot` scenario and two normalisation rules: each tool's own
  watermark rows are dropped, and the copied position is masked.

### Implementation details worth remembering
- **What Debezium 3.7.1 does** (recorded):
  - The `r` rows carry `snapshot: "incremental"` and the *close watermark's* source block: its `txId`,
    `scn`, `commit_scn`, `rs_id`, `row_id`, `user_name` (the connector's own user) and `txSeq: 1`.
  - The signal table must be captured, and its rows (requests and watermarks) are emitted.
  - The DATA column of a watermark row carries its time and the correlation id.
- **Database names.** Debezium names data collections `PDB.SCHEMA.TABLE` in a CDB (`FREEPDB1.APP.ISNAP`).
- **Key comparisons.** Oracle has no row-value comparison, so composite keys are compared written out:
  `k1 > v1 OR (k1 = v1 AND k2 > v2)`.

---

## Bugs found and fixed

| Found by | Bug | Fix |
| --- | --- | --- |
| Reconciling all 850 tables | AD_ALERT (one row, the first table with data) was never committed to bronze. Debezium marks the snapshot's first row `first` even when it is also its table's last, so no table-end marker came | A table's snapshot also ends when another table's row, or a streamed change, arrives; regression `brz_one` in `iceberg-live.sh` |
| Repairing AD_ALERT with an incremental snapshot | The sink treated incremental `r` rows as part of the initial snapshot, so they waited for a table end that never comes | Incremental rows take the streaming path: buffered, flushed, deduplicated by the close watermark's commit position |
| The live sink test | A 40-digit unconstrained `NUMBER` (`1/7`) overflowed i128 | Decoded as a wide decimal and rounded half up in text to the column's scale, as a batch cast does |
| First conformance run of the day | `ddl-add-column`: a schema-change event's `user_name` was null 1 run in 4 | Fall back to the DDL transaction's user from its start row. Passed 8 of 8 reruns after the fix; intermittent, so likely fixed rather than proven |
| The full conformance run | `incremental-snapshot` compared timing: an insert landed between the two tools' max-key reads | Changes committed before the signal; the window rule stays unit-tested |
| Live test | `EKOS_CDC_*` test variables were read as config keys by ekos-cdc | The script uses `ICEBERG_LIVE_*` |

---

## Results

- **Iceberg sink, live** (`conformance/scripts/iceberg-live.sh`, Oracle Free → Polaris/SeaweedFS):
  - 60,000 rows.
  - One `kill -9` mid-snapshot (resumed at the same SCN) and one with 3,072 of a 60,000-row
    transaction's events in bronze.
  - Bronze's current view equals Oracle row for row, with 0 duplicate events.
  - A one-row table read first is present (regression).
- **iDempiere on Oracle XE 21c** (903 tables, 166 MB):
  - The preflight first named every missing grant plus `ARCHIVELOG` and supplemental logging (DB and
    903 tables), as a DBA script. After running it: "cdc can run".
  - The plan proposed `cdc` for 850 tables; 51 stayed batch and 2 were refused, as before.
  - ekos-cdc's snapshot committed 442 non-empty tables in about 2 minutes, after `cdc run` had created
    850 tables in about 15 minutes.
  - Invoices 100001 and 100002 were created, changed and deleted in iDempiere's web UI. Bronze holds
    `upsert, upsert, delete` at commit SCNs 6297494/6297801/6298031 for 100002, and Kafka holds
    `c, u, d` + tombstone at the same SCNs. Each change reached bronze about 15 s after the UI's save.
  - All 850 CDC tables were reconciled at V1–V3: 849 green, 442 with the control fired.
    - AD_ALERT was the bug above, repaired by `lakehouse cdc resnapshot`.
    - M_COST: the plan measured scale 0 at 10:00, then iDempiere's server start wrote 67.5. Bronze
      rounds to the planned scale, as a batch cast does, and reconciliation flagged it. This is the
      documented behaviour; re-measuring belongs to `lakehouse sync` (TODO).
  - `LakehouseCdcProgress` facts: one a minute, with position, lag and events per table, never a value.
- **Conformance:** 17 of 17 live against Debezium 3.7.1.Final, no accepted differences.

---

## Knowledge Captured

- **iceberg-rust 0.11 storage.** iceberg-rust 0.11 ships storage separately: add
  `iceberg-storage-opendal` (feature `opendal-s3`) and pass `OpenDalStorageFactory::S3` to
  `RestCatalogBuilder::with_storage_factory`, or every table operation fails.
- **iceberg-rust transactions.**
  - One transaction can hold `fast_append` plus `update_table_properties`, and the catalog applies both
    atomically.
  - A data-file writer (`Box<dyn IcebergWriter>`) is not `Sync`. An async-trait method holding `&self`
    across an await needs the writers out of `self`, so the catalog and settings live in a separate
    `Ctx`.
- **Debezium's snapshot markers.** The snapshot's first row is `first`, even when it also ends its table.
  A consumer that commits per table at `last_in_data_collection` must also close a table when the next
  one starts.
- **Debezium's incremental snapshot rows** carry the close watermark's position and the connector's own
  `user_name`, not the row's.
- **Polaris credentials.** A Polaris `credential` of `id:${env:SECRET}` needs placeholders resolved
  inside values. ekos-cdc's resolver used to handle only whole-value placeholders.
- **ekos-cdc reads every `EKOS_CDC_*` variable as a config key.** A password variable must not be named
  `EKOS_CDC_…` (the lakehouse defaults to `ORACLE_CDC_PASSWORD`).
- **iDempiere 12 for UI automation.**
  - It runs from the server zip in `eclipse-temurin:17-jdk` with `--network host` against the XE testbed
    (`silent-setup-alt.sh` with an Oracle `idempiereEnv.properties`).
  - The window is "Sales Invoice and Credit/Debit Note", not "Invoice (Customer)".
  - ZK's DOM order does not follow the layout: fields are found by clicking right of their visible label.
  - The save is the toolbar button (Ctrl+S did not save).
  - The delete confirmation is an icon button: the first button of the window holding the question.
  - Login remembers the last role and org, and sometimes skips the role page.
- **`pkill -f <pattern>` kills its own shell** when the pattern appears in the command line (twice now).
  Match with `pgrep -f "^python3 …"` instead.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/docs/rfcs/0303-cdc-into-bronze.md` | New: the sink, progress, the `cdc` load mode |
| `ekos/docs/rfcs/0304-cdc-incremental-snapshots.md` | New: incremental snapshots, Debezium's recorded behaviour |
| `ekos/crates/kir/src/custom_kinds.rs` | `LakehouseCdcProgress` row |
| `TODO.md`, `CLAUDE.md` | Phase 1 ticked; follow-ups; highest RFC 0304 |
| ekos-cdc (public) | `cdc-sink-iceberg`, incremental snapshots, `signal`, `preflight --json`, harness rules, scenario, docs |
| ekos-lakehouse (public) | `LoadMode::Cdc`, `cdc.rs` (bronze + ext), Dagster template, `docs/cdc.md`, devlog_57 |
