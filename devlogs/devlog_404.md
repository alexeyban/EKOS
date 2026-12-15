# Devlog 404 — Data Platform program, Phase 1: ekos-cdc with Oracle, Debezium-compatible by test

**Date:** 2026-12-15 / 16
**PRs:** — (direct to main; ekos-cdc is a new repository)
**Branch:** main (EKOS), main (`alexeyban/ekos-cdc`)

---

## Summary

The Data Platform program (seven tools, CDC to a unified product) was filed as RFC 0299 with its first
three RFCs: 0300 (ekos-cdc architecture), 0301 (conformance harness) and 0302 (Oracle connector on
LogMiner). The provisional numbers 0270–0291 were taken, so every program number moved by +29. Spike P1.1
(LogMiner from Rust) ended GO with three conditions, and Phase 1 was then built in a new repository,
`alexeyban/ekos-cdc`: a Rust binary whose Oracle events a Debezium 3.7.1 consumer cannot tell apart from
Debezium's own. "Compatible" is measured, not claimed: a harness runs Debezium and ekos-cdc on the same
database at the same time and diffs every event; all 16 scenarios pass with no accepted differences.

---

## Spike P1.1 — Oracle LogMiner from Rust

### Problem / motivation
RFC 0302 needed to know where a LogMiner reader loses or corrupts data before fixing a design.

### What was found
| Finding | Consequence |
| --- | --- |
| With the online catalog, every row written under an older table version comes back as `"COL n" = HEXTORAW(…)` — also rows written *after* an `ADD COLUMN` once a later `DROP COLUMN` ran | Schema history plus a decoder for Oracle storage formats (NUMBER, DATE, TIMESTAMP, VARCHAR2, NVARCHAR2, binary floats, TIMESTAMP WITH TIME ZONE) |
| `V$TRANSACTION` queried from `CDB$ROOT` by a common user shows no PDB transaction, so a transaction open across the snapshot SCN was silently lost | The snapshot reads it from a PDB session; no extra privilege |
| `USERNAME` is filled only in the window that reads a transaction's first redo | Kept on the buffered transaction |
| A CLOB insert is `EMPTY_CLOB()` + a separate LOB-write `UPDATE` | Debezium emits exactly that with `lob.enabled=false` (see below) |

Idle mining cycle 20 ms, ~85,000 LogMiner rows/s, 36–53 MB; every grant needed is in Debezium's list.

---

## ekos-cdc 0.1.0 (`alexeyban/ekos-cdc`)

### What was built
| Crate | |
| --- | --- |
| `cdc-core` | Kafka Connect schemas in the JSON converter's exact key order, envelope/key, PK update as delete+tombstone+create with `__debezium.newkey/oldkey`, logical types, config (`.properties` / Connect JSON / TOML, env overrides, `${env:}` / `${file:}`), filters |
| `cdc-runtime` | Transaction buffer with spill to disk (two-pass commit: undo rows work on spilled events; property test), pipeline that stores an offset only after the sink acknowledged, Prometheus metrics, `/healthz` `/readyz` |
| `cdc-state` | Offset file (Kafka Connect layout, Debezium's keys, atomic) and schema-history JSON lines |
| `cdc-sinks` | stdout, file, Kafka (`rdkafka`, idempotent), HTTP |
| `cdc-connector-oracle` | Mining windows, `SQL_REDO` parser, storage-format decoder, DDL parser for schema history, snapshot, preflight |
| `ekos-cdc` | `run`, `preflight` (DBA script, changes nothing), `validate`, `offsets`, `import --from-debezium`, `keys` |
| `cdc-conformance` | `cdc-conf run --mode live|record|golden`, `cdc-conf perf`; 16 scenarios; Debezium 3.7.1 recordings |

### Implementation details worth remembering
- The schema-change value schema is Debezium's own, saved verbatim from a recording (`schema_change_value.json`).
- `DBMS_METADATA.GET_DDL` with `STORAGE` and `SEGMENT_ATTRIBUTES` off and `SQLTERMINATOR` on gives Debezium's snapshot DDL byte for byte (needs `SELECT_CATALOG_ROLE`; without it a generated `CREATE TABLE` and a warning).
- Values from the snapshot go through the same converter as redo values: every column is selected as text in fixed NLS formats (`SYYYY` years so BC dates survive), BLOBs as bytes.
- Rows are processed as LogMiner returns them (the mining connection is taken out of the state for the window), never collected: collecting a 100,000-SCN window cost 600+ MiB.
- A failed window (ORA-01368 when an online log is archived and reused between choosing and reading it) is recovered in process: in-memory transactions are dropped and the window re-mined from the resume position; delivered commits are skipped by the position.

### Results (recorded runs, 2026-12-16)
- Conformance: **16 of 16 scenarios identical to Debezium 3.7.1**, no accepted differences (`ekos-cdc/COMPATIBILITY.md`).
- Performance, 100,000 single-insert transactions, each tool alone on one host (Ryzen 5 5600H, database and Kafka
  local): all events in Kafka 13.2 s (ekos-cdc) vs 17.4 s (Debezium); behind the source at load end 5.6 s vs 9.7 s;
  start to first event 1.6 s vs 5.2 s; peak memory 178 MiB (process) vs 952 MiB (Kafka Connect container);
  exactly 100,000 records each. One run each; an earlier run measured Debezium at 16.7 s.
- The first two perf runs were wrong in instructive ways: 900 s for both tools (librdkafka metadata refresh), then
  ekos-cdc at 178 events/s and 645 MiB (the async-`send` bug and row collection) — fixed before publishing.

### Decisions
- **Debezium's output is the specification, recorded, not read.** Ten behaviours came only from recordings (next section).
- **Online catalog + own decoder rather than `redo_log_catalog`** (deprecated by Debezium; writes the dictionary into the redo at each switch).
- **Offsets with Debezium's keys** so `import --from-debezium` and the way back work.
- **Separate repository**, MIT, like ekos-lakehouse; EKOS keeps the RFCs.

---

## Knowledge Captured

- **Debezium 3.7.1 facts found only by recording it:** `source.ssn` is always 0 (1,839/1,839); a DDL event's
  `source.txId` and `source.commit_scn` are the *last captured transaction's*, not the DDL's; snapshot markers
  are `first` / `first_in_data_collection` / `last_in_data_collection` / `last`, tables go in include-list
  order, and in a data-less snapshot the last schema-change event is `last`; schema-change events at snapshot
  cover every table of the captured schemas; a `message.key.columns` key keeps the column's nullability;
  `VariableScaleDecimal` keeps the scale the text states (100 → scale 0); a month in `MicroDuration` is
  365.25/12 days; a zoned timestamp keeps its own offset and exactly the column's fraction digits.
- **Debezium's default `online_catalog` strategy stops the connector** ("Oracle LogMiner is unable to
  re-construct the SQL") whenever a row written before a DDL is mined after it — it happened in both DDL
  scenarios without deliberate lag. The DDL scenarios compare against Debezium's `hybrid` strategy.
- **ORA-01466**: a flashback read within seconds of a DDL on the table fails; the snapshot waits for an SCN
  every captured table can be read at.
- **rdkafka's `FutureProducer::send` is an `async fn`**: creating the futures for a batch and awaiting them
  later enqueues nothing until each is polled — records went out one per round trip (~200/s). `send_result`
  enqueues at once.
- **librdkafka's topic metadata refreshes every 5 minutes by default**: a consumer created before a topic
  existed saw a zero watermark for minutes (the first perf numbers were exactly 900 s for both tools —
  an artifact, not a measurement). Set `topic.metadata.refresh.interval.ms`.
- **`EKOS_CDC_*` variables override config keys**, so the tool's own variables (`EKOS_CDC_LOG`, …) must be
  reserved or they become keys.
- A conformance harness must not wait on Debezium's offsets: with `snapshot.mode=no_data` Debezium commits
  no offset until it has an event. Readiness = a sentinel row both tools have streamed.

---

## Files Changed
| File | Change summary |
| --- | --- |
| `ekos/docs/rfcs/0299-data-platform-program.md` | Program RFC, filed (+29 renumbering) |
| `ekos/docs/rfcs/0300-ekos-cdc-architecture.md`, `0301-cdc-conformance-harness.md` | Filed; accepted |
| `ekos/docs/rfcs/0302-ekos-cdc-oracle-logminer.md` | New: the Oracle connector; §12 implementation notes |
| `CLAUDE.md` | 0299–0320 reserved for the program |
| `TODO.md` | Phase 1 checklist |
| `alexeyban/ekos-cdc` (new repository) | Spike, seven crates, harness, recordings, docs, Dockerfile, CI |
