# RFC 0300: ekos-cdc architecture

> Filed in `ekos/docs/rfcs` on 2026-12-15 as RFC 0300 (drafted as 0271). The program's provisional
> numbers 0270–0291 were already taken in EKOS, so every provisional number in this document was
> shifted by +29 (0270 → 0299 … 0291 → 0320). References to other RFCs are unchanged.


Dec 15, 2026 · @Alexey

Status: accepted (2026-12-15, the user's instruction to build Phase 1 end to end). Part of the EKOS Data Platform program, Phase 0.

## Summary

`ekos-cdc` is a single Rust binary and a set of crates that capture row-level changes from operational databases and emit events in the Debezium format, so that any consumer written for Debezium works unchanged. This RFC fixes the parts every connector shares: the event model, the pipeline, configuration, offsets, sinks and the link to EKOS. Connectors get their own RFCs (Oracle: 0302, SQL Server: 0305, MySQL: 0306, PostgreSQL: 0307); the conformance harness is RFC 0301.

### Goals

1. **Drop-in for Debezium consumers:** same topics, keys, envelope, logical types and tombstones for the pinned Debezium version.
2. **Drop-in for Debezium configuration:** a Debezium connector properties file or JSON runs as is; unsupported keys are listed at start-up, never silently ignored.
3. **One process, no JVM, no Kafka Connect:** runs as a binary or a container; Kafka is one sink among several.
4. **At-least-once delivery with deterministic resume:** after any crash, no change is lost; duplicates are possible only for the last unacknowledged batch and are removable by key and position.
5. **Useful without EKOS, better with it:** standalone it is a CDC tool; with EKOS it gets generated configuration, prerequisite checks, a bronze sink and run facts in the ledger.

### Non-goals (v1)

- The Kafka Connect REST API and running as a Connect plugin.
- Single Message Transforms beyond the built-in set in the Configuration section.
- Avro and Protobuf with a schema registry (planned, after v1).
- Exactly-once delivery to Kafka (transactions); the Iceberg sink is idempotent instead.
- Sink connectors (JDBC sink and others): ekos-cdc is source-side only.

### Decisions already taken

- Oracle access uses the `oracle` crate on ODPI-C with Oracle Instant Client installed by the user (program decision D1, 15 Dec 2026).
- In ekos-lakehouse, CDC is proposed first where prerequisites are met, with scheduled incremental loads as the fallback (program decision D7, 15 Dec 2026).
- The reference is the latest stable Debezium release: the 3.7 series as of 15 Dec 2026; the exact patch version is fixed when the conformance image is built (15 Dec 2026).
- `source.version` reports the pinned Debezium version; ekos-cdc's own version travels in the `ekos.cdc.version` header (15 Dec 2026).

## Architecture

A connector turns a database's change log into an ordered stream of change records; everything after that point is shared code. The pipeline has five stages with bounded channels between them, so a slow sink slows the reader instead of growing memory.

1. **Reader** (per connector): snapshot reader and streaming reader. Emits raw change records with a source position.
2. **Transaction buffer:** groups records by transaction, drops rolled-back ones, releases a transaction at commit in commit order. In memory up to a limit, then spills to local disk.
3. **Converter:** applies the table schema from schema history, maps values to Debezium logical types, builds the envelope and the key.
4. **Router and filters:** include / exclude lists, topic naming, the built-in transforms.
5. **Sink:** writes batches and acknowledges the highest contiguous position; the offset store commits only acknowledged positions.

*Diagram: A connector only reads; every later stage is shared (ekos-cdc pipeline · 5 stages, 2 state stores)*

### Crates (repository `alexeyban/ekos-cdc`, MIT)

| Crate | Contents |
| --- | --- |
| `cdc-core` | Event model, envelope, schema model, logical types, JSON serializers, config parser |
| `cdc-runtime` | Pipeline, transaction buffer, snapshot framework, signalling, back-pressure, metrics |
| `cdc-state` | Offset stores and schema-history stores: file, PostgreSQL, Kafka topic (Debezium layout) |
| `cdc-sink-*` | `stdout`, `kafka`, `http`, `nats`, `iceberg` |
| `cdc-connector-oracle`, `-sqlserver`, `-mysql`, `-postgres` | One per database, feature-gated, so a build without Oracle needs no Instant Client |
| `cdc-ekos` | Ledger facts, config generation from a lakehouse plan, prerequisite checks |
| `ekos-cdc` | The binary |

### Connector contract

```rust
#[async_trait]
pub trait Connector: Send + Sync {
    type Position: SourcePosition;          // SCN, LSN, binlog pos + GTID

    /// Check privileges and database settings; return what is missing.
    async fn preflight(&self) -> Result<PreflightReport>;

    /// Read table structure at a position (for schema history).
    async fn capture_schema(&self, tables: &[TableId], at: &Self::Position)
        -> Result<Vec<TableSchema>>;

    /// Consistent snapshot in chunks; resumable per table and chunk.
    async fn snapshot(&self, plan: SnapshotPlan, out: RecordSender<Self::Position>)
        -> Result<Self::Position>;

    /// Stream changes after `from` until cancelled.
    async fn stream(&self, from: Self::Position, out: RecordSender<Self::Position>)
        -> Result<()>;
}
```

A raw record carries: table, operation (insert, update, delete, truncate, DDL, begin, commit, rollback), before and after images as typed values, transaction id, position, source timestamp. Connectors never build envelopes or touch sinks.

### Runtime

Tokio, one task per stage. One ekos-cdc process runs one connector instance (one Debezium "connector"); several sources mean several processes, which keeps failure and restart per source. Memory is bounded by the channel sizes and `max.queue.size.in.bytes`, plus the transaction-buffer limit.

## Event format

The wire format is Debezium's, at one pinned Debezium version (the latest stable release, the 3.7 series as of 15 Dec 2026; the exact patch version goes in `COMPATIBILITY.md` and in the conformance harness). "Same" is defined by RFC 0301: byte-equal after normalising the fields listed there.

### Change event

```json
{
  "before": null,
  "after": { "C_INVOICE_ID": 1000123, "GRANDTOTAL": "1250.00", "ISACTIVE": "Y" },
  "source": {
    "version": "<pinned Debezium version>", "connector": "oracle", "name": "erp",
    "ts_ms": 1797360000000, "snapshot": "false", "db": "ORCLPDB1",
    "schema": "ADEMPIERE", "table": "C_INVOICE",
    "txId": "0a001b00c4120000", "scn": "48213377", "commit_scn": "48213390"
  },
  "op": "c",
  "ts_ms": 1797360000412,
  "transaction": null
}
```

| Element | Rule |
| --- | --- |
| `op` | `c` create, `u` update, `d` delete, `r` snapshot read, `t` truncate |
| Key | Primary-key columns, or `message.key.columns`; a table with neither has a null key |
| Tombstone | After each delete, a record with the same key and a null value, unless `tombstones.on.delete=false` |
| Topic | `<topic.prefix>.<schema>.<table>`; schema changes on `<topic.prefix>`; transaction metadata on `<topic.prefix>.transaction` when `provide.transaction.metadata=true` |
| `source` | Common fields plus the connector's own (in each connector RFC) |
| `source.version` | The pinned Debezium version, so version-sniffing consumers behave; `ekos-cdc`'s own version travels in a message header `ekos.cdc.version` |
| Schemas | JSON with `schema` + `payload` when `schemas.enable=true` (Kafka Connect JSON converter layout, same schema names), payload only when false |

### Logical types

Values use Debezium's semantic types with the same names and encodings: `io.debezium.time.Date`, `Time`, `MicroTime`, `Timestamp`, `MicroTimestamp`, `NanoTimestamp`, `ZonedTimestamp`, `Interval`; `org.apache.kafka.connect.data.Decimal` and `io.debezium.data.VariableScaleDecimal`; `io.debezium.data.Json`, `Uuid`, `Enum`, `Bits`. The modes that change encodings are honoured: `decimal.handling.mode` (precise, double, string), `time.precision.mode`, `binary.handling.mode`, `interval.handling.mode`.

### Serializers

v1: JSON (both schema modes) and CloudEvents-JSON as Debezium Server emits it. After v1: Avro and Protobuf with Confluent and Apicurio registries. The internal model is format-neutral, and the Iceberg sink writes Arrow directly without a JSON round trip.

## Configuration and CLI

Configuration keys are Debezium's. ekos-cdc reads a `.properties` file, the Kafka Connect JSON form (`{"name": ..., "config": {...}}`), or TOML with the same keys; environment variables override any key (`EKOS_CDC_DATABASE_PASSWORD` for `database.password`). Secrets can also come from a file path or the cloud key vaults EKOS core already supports.

### Key handling

| Class | Behaviour | Examples |
| --- | --- | --- |
| Supported | Same meaning and default as Debezium | `topic.prefix`, `database.hostname`, `table.include.list`, `column.exclude.list`, `snapshot.mode`, `message.key.columns`, `decimal.handling.mode`, `tombstones.on.delete`, `heartbeat.interval.ms`, `max.batch.size`, `max.queue.size`, `poll.interval.ms`, `signal.data.collection`, `provide.transaction.metadata`, `skipped.operations` |
| Mapped | Accepted, routed to the ekos-cdc equivalent | `connector.class` selects the connector; `schema.history.internal.*` and `offset.storage.*` select the state store |
| Not applicable | Accepted with a warning, no effect | `tasks.max`, converter classes other than JSON |
| Unsupported | Start-up fails and lists them; `--allow-unsupported` downgrades to warnings | Custom SMT classes, custom converters (Java) |

The list of every Debezium key and its class per connector is generated into the docs from the code, and the conformance harness fails if a key documented by Debezium is missing from the list.

### Built-in transforms

Java SMTs cannot run. The ones in common use are built in and configured with the same `transforms.*` keys: `ExtractNewRecordState` (unwrap), `ByLogicalTableRouter`, `Filter` on include lists, `TimestampConverter`. Anything else is the consumer's job or a later RFC.

### Own keys

All under the `ekos.` prefix so they never collide: `ekos.sink.type` and `ekos.sink.*`, `ekos.state.*`, `ekos.buffer.memory.limit`, `ekos.buffer.spill.dir`, `ekos.ledger.url`, `ekos.metrics.listen`.

### CLI

```
ekos-cdc run        --config erp.properties      # snapshot if needed, then stream
ekos-cdc preflight  --config erp.properties      # check grants and DB settings, print the DBA script
ekos-cdc validate   --config erp.properties      # classify every key, connect, list captured tables
ekos-cdc offsets    show | reset | set           # inspect or move the stored position
ekos-cdc signal     snapshot --tables A.B,A.C    # ad hoc incremental snapshot
ekos-cdc import     --from-debezium <offset topic or file>   # take over from a running Debezium
```

`preflight` never changes the database: it prints the statements a DBA must run, as EKOS's prerequisite checker does today.

## Offsets, schema history and delivery

Delivery is at-least-once: an offset is committed only after the sink has acknowledged every event up to it, so a crash replays at most the unacknowledged tail.

### Offsets

- The offset is the connector's position plus, inside a transaction, the count of events already emitted from it, so a restart skips what was delivered and resumes mid-transaction.
- The content matches Debezium's offset for the same connector (for Oracle: `scn`, `commit_scn`, snapshot markers; details in RFC 0302). This makes `ekos-cdc import --from-debezium` possible: stop Debezium, import its offset and schema history, continue from the same point. The reverse direction is supported for the Kafka-topic store.
- Stores: local file (default for a single node), PostgreSQL table, Kafka topic in Kafka Connect's layout. Commit interval `offset.flush.interval.ms`.
- A streaming reader restarts from the oldest open transaction's start position, not from the last commit, so a transaction open across a crash is rebuilt.

### Schema history

Every captured table's structure is versioned by source position. DDL seen in the log appends a new version; the converter picks the version valid at each record's position, so replays after a restart decode old records with the old structure. Stores mirror the offset stores. A schema-change event is emitted on the `<topic.prefix>` topic when `include.schema.changes=true`.

### Snapshots

- Initial snapshot modes follow Debezium: `initial`, `initial_only`, `no_data` (alias `schema_only`), `when_needed`, `never`, `always`.
- The shared framework splits each table into primary-key ranges, reads ranges in parallel (`snapshot.max.threads`), records finished ranges in the offset store, and resumes at the first unfinished range after a crash. Debezium restarts an interrupted initial snapshot from the beginning; resuming is a listed, accepted difference.
- Incremental snapshots and the signal table (`execute-snapshot`, `stop-snapshot`, `pause` / `resume`) use Debezium's watermark-window algorithm and signal format; RFC 0304.

### Failure rules

| Situation | Behaviour |
| --- | --- |
| Sink unavailable | Retry with back-off; readers pause through back-pressure; no data dropped |
| Source connection lost | Reconnect with back-off and resume from the committed offset |
| Position no longer available (logs purged) | Stop with a clear error; `snapshot.mode=when_needed` re-snapshots instead |
| Value that cannot be converted | Governed by `event.processing.failure.handling.mode`: fail (default), warn, skip |
| Unknown table structure for a record | Stop; never guess a schema |
| Transaction larger than memory limit | Spill to disk; above the disk limit, stop with the transaction id and size |

A heartbeat (`heartbeat.interval.ms`) advances the offset on quiet tables so the source can release old logs.

## Sinks, metrics and EKOS integration

### Sinks

| Sink | Use | Notes |
| --- | --- | --- |
| `stdout` / file | Debugging, conformance harness | JSON lines, one event per line, key and value |
| `kafka` | Existing Debezium consumers | `rdkafka` (program decision D5, default); idempotent producer; topic auto-creation as `topic.creation.*` |
| `http` | Webhooks, Debezium Server consumers | Batched POST, CloudEvents optional |
| `nats` | Lightweight deployments | JetStream, subject = topic name |
| `iceberg` | ekos-lakehouse bronze | Arrow batches appended per commit interval; idempotent by position (RFC 0303) |

A sink implements `write(batch) -> Ack(position)`. One process has one sink in v1; fan-out is the broker's job.

### Metrics and health

OpenTelemetry metrics with a Prometheus endpoint. Names follow Debezium's JMX metrics in snake case with the same meaning, so existing dashboards translate one to one: `milliseconds_behind_source`, `total_number_of_events_seen`, `number_of_committed_transactions`, `queue_remaining_capacity`, `snapshot_running`, `rows_scanned`, plus the connector's own. `/healthz` (process up) and `/readyz` (streaming and lag under a configured limit) serve containers and ekos-flow sensors. Logs are structured JSON.

### EKOS integration (`cdc-ekos`, optional)

ekos-cdc is a data-plane binary: EKOS core still moves no rows (RFC 0154, RFC 0190).

1. **Plan:** `lakehouse plan` runs the connector's preflight through EKOS's source connection. Where it passes, the table's proposed load mode is `cdc`; where it fails, the plan proposes scheduled incremental and names what is missing. The operator approves either in the extraction plan (RFC 0226).
2. **Generate:** `lakehouse generate` writes `cdc/<source>.properties` into the pipeline repository, deterministic like the other generated files, with the table list from the signed scope and masked columns in `column.exclude.list` or `column.mask.*`.
3. **Bronze:** the Iceberg sink writes the existing bronze shape: source columns, `_ekos_loaded_at`, `_ekos_run_id`, `_ekos_source_lsn` (the commit position), `_ekos_op` (`upsert` or `delete`; snapshot rows `load`). Silver's dedup-by-key logic is unchanged.
4. **Facts:** on each offset commit, ekos-cdc appends a `LakehouseCdcProgress` fact (position, events, lag, tables touched), never a row value. Reconciliation V1–V3 runs on schedule against a quiesced position.
5. **Change handling:** a DDL event raises the same change classification as `lakehouse sync` (RFC 0194, RFC 0260): safe changes apply, others pause the affected table and open a proposal.

### Security

Credentials only from environment, file or vault, never logged. TLS to source and sinks. The source account needs read and log-mining privileges only; `preflight` prints the minimal grants. Column exclusion and masking happen before the sink, so excluded data never leaves the process.

## Tests

- **Pure:** envelope and key construction, every logical type and handling mode (golden files recorded from the pinned Debezium), config classification, transaction buffer (interleaved transactions, rollback, spill), offset arithmetic, snapshot range planning.
- **Property tests:** any interleaving of transactions yields commit-ordered output; kill at any point, restart, and the delivered sequence has no gap.
- **Fake connector:** a scripted in-memory connector drives the whole pipeline in CI with no database.
- **Live** (`EKOS_CDC_LIVE=1`): per connector, in its RFC.
- **Conformance:** RFC 0301, nightly and on demand.

## Milestones

| # | Exit | Program subtasks |
| --- | --- | --- |
| M0 | Fake connector to `stdout`: events match golden Debezium files byte for byte | P1.2 |
| M1 | Offsets, schema history, restart tests green; Kafka sink | P1.3, P1.4, P1.8 |
| M2 | Snapshot framework with resume; signal table | P1.5, P1.12 |
| M3 | Iceberg sink and ledger facts; `cdc` proposed in the lakehouse plan | P1.10, P1.11 |
| M4 | First connector (Oracle, RFC 0302) passes conformance | P1.6, P1.7, P1.9 |

## Alternatives considered

- **Embed Debezium Engine (Java) behind a Rust shell.** Full compatibility at once, but keeps the JVM, its memory and start-up cost, which is the reason for the tool.
- **Build on Supabase ETL for everything.** It is PostgreSQL-only and has its own event model; it is used as the PostgreSQL reader behind the connector contract (RFC 0307).
- **An EKOS-native event format with a Debezium adapter.** Two formats to test; consumers exist for one. The internal model stays neutral, the wire format is Debezium's.
- **Run inside Kafka Connect.** Needs the JVM plugin API; excluded.

## Open questions

- [ ] Policy for following new Debezium releases after the first pin (proposal: move to each new stable minor within 60 days, one supported version at a time).
- [ ] Default state store when EKOS is present: local file, or the lakehouse's PostgreSQL.
- [ ] Is the NATS sink in v1 or after it.
- [ ] Naming: binary `ekos-cdc`, crates `cdc-*` or `ekos-cdc-*` on crates.io.
