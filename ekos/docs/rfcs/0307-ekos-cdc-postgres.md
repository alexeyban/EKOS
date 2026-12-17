# RFC 0307: ekos-cdc PostgreSQL connector on logical replication

**Status:** accepted and implemented (2026-12-17; the user's instruction to start the Phase 3 chapters from
the plan "ekos-cdc MySQL, MariaDB and PostgreSQL Phase 3 plan"). ekos-cdc `df2d854`, ekos-lakehouse `b223214`.
**Program:** RFC 0299 (Data Platform), Phase 3, lane C. The plan calls this RFC "0278" and the MySQL /
MariaDB one "0277": draft numbers, filed here +29 (RFC 0299 §Numbering), so MySQL / MariaDB is RFC 0306.
**Builds on:** RFC 0300 (architecture), RFC 0301 (conformance harness), RFC 0303 (bronze sink).
**Code:** repository `ekos-cdc`, crate `cdc-connector-postgres`.

## 1. Problem

PostgreSQL decodes its own write-ahead log: with the built-in `pgoutput` plugin, a logical replication
slot streams the committed row changes of the tables in a publication. Debezium's PostgreSQL connector
reads that stream; ekos-cdc must emit what it emits, measured by the RFC 0301 harness against Debezium
3.7.1.Final. With it, ekos-lakehouse can propose `cdc` for a PostgreSQL table that passes preflight
(decision D7), so deletes arrive as events instead of being found by comparing key sets.

## 2. Spike P3.2 — the reader (decision G1)

Recorded in `ekos-cdc/docs/spikes/p3.2-postgres-reader.md`. Supabase ETL's events carry only a
transaction's `commit_lsn` and an ordinal; Debezium's `source.lsn` is each change's own WAL position.
ETL is also a whole pipeline (its own state store, parallel table copies). **Decision: the protocol layer
under it** — `tokio-postgres` + `postgres-replication` 0.6.7 from `supabase/rust-postgres`, pinned to
`ce3e70c0` (MIT OR Apache-2.0): `XLogData` gives `wal_start` per message, `pgoutput` messages include
`Relation`, `Message`, `Truncate` and `TupleData::UnchangedToast`. Upstream `tokio-postgres` has no
logical replication.

## 3. What Debezium emits (recorded, `conformance/golden/3.7.1.Final/postgres/`)

PostgreSQL 16.6 (`compose/postgres.yaml`), `plugin.name=pgoutput`, `publication.autocreate.mode=filtered`,
one slot and publication per tool.

- **Topics** `<prefix>.<schema>.<table>`; the database is not part of the name.
- **`source`** (`io.debezium.connector.postgresql.Source`, version 1): `version`, `connector`
  (`postgresql`), `name`, `ts_ms`, `snapshot`, `db`, `sequence`, `ts_us`, `ts_ns`, `schema`, `table`,
  `txId`, `lsn`, `xmin`, `origin`, `origin_lsn` — the last three null with `pgoutput`.
- **`lsn`** is the change's own position: the `XLogData` `wal_start` of its message. Inside one
  25-row transaction the 25 events carry 25 increasing LSNs.
- **`sequence`** is the JSON text `["<a>","<lsn>"]`, `<a>` Debezium's *last commit LSN*: the end LSN
  (`CommitBody::end_lsn`) of the last transaction that **emitted an event**, `null` before the first
  one of a run. Interleaved sessions show it: transaction b commits first and carries the end of the one
  before it; a, streamed next, carries b's end. A transaction whose changes `skipped.operations` removed
  does not advance it. In the snapshot: `[null,"<consistent point>"]`. (A first reading — "the `BEGIN`
  message's position" — matched single-statement transactions only; the `transactions` and `filters`
  scenarios refuted it.)
- **Offsets** keep Debezium's names: `lsn_commit` is that last commit LSN; ekos-cdc adds
  `ekos_confirmed` (the end of the last transaction read whole — the slot's flush position, which must
  advance past a fully skipped transaction too) and `ekos_tx_final` (the commit LSN of `lsn_proc`'s
  transaction, for resuming inside a large one).
- **Snapshot** rows: `lsn` = the slot's consistent point, `txId` = the snapshot transaction's id, the same
  `ts_ms` for every row, tables in `table.include.list` order. Markers in this precedence: the
  snapshot's first row `first`, its last `last`, a table's last `last_in_data_collection`, a table's
  first `first_in_data_collection`, others `true` (a one-row table between others is
  `last_in_data_collection`). Each tool's snapshot `lsn` / `sequence` / `txId` are its own slot's and
  transaction's, so the harness masks them for snapshot rows as it masks snapshot times.
- **Replica identity `DEFAULT`:** an update's `before` is null; a delete's `before` has the key columns
  and every other column null. **`FULL`:** both carry the whole old row. A table without a key or
  `REPLICA IDENTITY FULL` cannot be deleted from while a publication publishes deletes — PostgreSQL
  refuses the statement; preflight must say so.
- **An update that changes the key** (PostgreSQL sends one UPDATE with the old key) is emitted as a
  delete (`before` = old key, other columns null), its tombstone, and a create — all three at the same
  `lsn`.
- **`message.key.columns`** keys a keyless table; a keyless table's tombstone has a null key.
- **`numeric(p,s)`** is `org.apache.kafka.connect.data.Decimal` bytes with `scale` and
  `connect.decimal.precision` parameters.

## 4. Contract findings (RFC 0300)

1. **Flush feedback.** A replication slot holds WAL until the client confirms a flush LSN; Debezium
   confirms after each offset commit. The pipeline stores offsets (`cdc_runtime::pipeline::run`) and
   tells the connector nothing: the PostgreSQL connector needs the last stored offset to send standby
   status updates.
2. **The harness** compared the sentinel's `LABEL` and topics ending in `.CONF_SENTINEL` exactly;
   PostgreSQL folds unquoted names to lower case. Both are now case-insensitive
   (`db::is_sentinel_topic`, `run::sentinel_label`).
3. **Harness setup** must end the previous run's walsender and drop every slot: a slot reused by name
   decodes from a position before the new publication existed, and `pgoutput` fails with
   "publication does not exist".
4. **The Iceberg sink's position** is per connector (RFC 0305 finding 5); PostgreSQL's source block has no
   commit LSN, so the sink orders a table's changes by the `sequence` head (distinct per emitted
   transaction, rising in commit order; `null` only for a fresh stream's first transaction, ordered 1).
5. **The sink wrote no nested types.** PostgreSQL arrays land in bronze's list columns, so it writes lists
   of primitive elements now (the element field taken from the table's own Arrow schema).
6. **Per-table limits from preflight.** Preflight passed or failed as a whole; a generated column the WAL
   does not carry limits one table, not the source. ekos-cdc reports it as an optional per-table check
   (`generated columns of <schema.table> (optional)`) and `lakehouse plan` keeps just that table batch.

## 5. Design as built

- **Reader.** `tokio-postgres` replication connection; `CREATE_REPLICATION_SLOT … LOGICAL pgoutput
  EXPORT_SNAPSHOT` when the slot is new; `START_REPLICATION … ("proto_version" '1', "publication_names"
  '…', "messages" 'true')`.
- **Snapshot.** Inside the exported snapshot (`SET TRANSACTION SNAPSHOT`), on a second connection, with the
  simple query protocol: every value arrives as the type's text output, the same form `pgoutput` sends, so
  one decoder serves both paths. Streaming starts at the slot's consistent point.
- **Tables** are compiled from each `RELATION` message: its columns, type OIDs and modifiers decode the
  tuples that follow whatever DDL ran since; the catalog (re-read when the message names a column it does
  not have) adds nullability, defaults, enum labels and array element types, matched by name. A first
  version mapped tuples through the catalog's column order and decoded `'two'` as a `numeric` when a column
  was dropped between the message and the catalog read.
- **Old tuples.** `DEFAULT` → key only; `USING INDEX` → the index columns, a NOT NULL column it leaves out as
  the type's zero (recorded: `0`); `FULL` → the whole row, which also fills an unchanged TOAST value in the
  new row; otherwise the placeholder.
- **Offsets** keep Debezium's names (`lsn`, `lsn_proc`, `lsn_commit`, `txId`, `ts_usec`) plus
  `ekos_confirmed` (the end of the last transaction read whole — the slot's flush position) and
  `ekos_tx_final` (the commit LSN of `lsn_proc`'s transaction, for resuming inside a 1,024-event chunk).
  A Debezium offset names the last change by LSN only (`lsn_proc`, `lsn_events_processed`): after an
  import, everything at or before it counts as delivered.
- **Flush and quiet slots.** The slot is confirmed only to the last stored offset (finding 1). Outside a
  transaction each status update asks for a keepalive (`reply` = 1); its `wal_end` becomes the confirmed
  position, so a quiet slot releases WAL and `reconcile` can wait for `pg_current_wal_lsn()`. A walsender
  sends keepalives on its own only after half of `wal_sender_timeout` without a reply, which a client
  reporting every 10 s never reaches.
- **Truncates** (op `t`, null key) unless skipped (Debezium's default skips them); **messages** on
  `<prefix>.message` with Debezium's `MessageKey` / `MessageValue`, no context headers; a message outside a
  transaction moves the last-commit LSN to its own position, carries the previous transaction's commit
  time and a null `txId`.
- **Publication.** `filtered` creates it for the captured tables, or alters it only when its tables differ
  (it may belong to another user — Debezium's, after a take-over). Partitioned tables need
  `publish_via_partition_root = true`, which a DBA sets.
- **Preflight** checks `wal_level`, `REPLICATION`, slots (an active slot is reported without blocking: it may
  be the running connector's), `max_slot_wal_keep_size` (optional), the publication right, `SELECT`, each
  table's replica identity and its generated columns, and prints the DBA script.

## 6. Results

- **Conformance**, live against Debezium 3.7.1, PostgreSQL 16.6: **19 of 19 scenarios identical** — the six
  shared and 13 of PostgreSQL's own (`types-numeric`, `-text`, `-time`, `-binary`, `-modes`, `defaults`,
  `replica-identity`, `toast`, `truncate`, `messages`, `schema-change`, `large-transaction`,
  `kill-streaming`). Golden mode 18 of 18 (CI job `postgres-golden`).
- **Take-over from Debezium**: Debezium snapshotted and streamed, was stopped (`PUT …/stop`), three changes
  were made; `ekos-cdc import --from-debezium` on Debezium's slot emitted exactly those three.
- **Performance** (one run each, same host): 100,000 one-row transactions — all events in Kafka 154.4 s vs
  Debezium's 154.5 s (the database's commit rate is the limit), peak memory 20 MiB vs 1,109 MiB; 2,000
  transactions of 100 rows — 12,613 vs 16,033 events/s, 1,249 vs 1,488 MiB peak. ekos-cdc is about a fifth
  slower on batched load; not yet investigated.
- **End to end** (exit criterion 3): Pagila on PostgreSQL 18.6 into ekos-lakehouse bronze. `lakehouse plan`
  proposed `cdc` for 14 of 16 tables (`film` keeps `full`: a virtual generated column; `film_embedding`
  too: pgvector). After the snapshot and two rounds of inserts, updates and hard deletes — the partitioned
  `payment` through its root — `lakehouse reconcile` found **16 of 16 green** at V1–V3 with the planted
  control fired on each, bronze at the source's exact WAL position. The plan named the iDempiere PostgreSQL
  test bed; it no longer exists on this machine, so Pagila was used.

## 7. Not done

Partitioned tables without `publish_via_partition_root`; the heartbeat action query; pgvector's Debezium
types (`vector`, `halfvec`, `sparsevec`) recorded against Debezium; `database.sslmode` beyond `disable` /
`prefer`; `all_tables` publications created by ekos-cdc (needs a superuser, untested); PostgreSQL 14, 15 and
17 runs (16 conformance, 18 end to end); managed services (Azure, RDS); the batched-load throughput gap.
