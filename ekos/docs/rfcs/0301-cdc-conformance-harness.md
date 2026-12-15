# RFC 0301: CDC conformance harness

> Filed in `ekos/docs/rfcs` on 2026-12-15 as RFC 0301 (drafted as 0272). The program's provisional
> numbers 0270–0291 were already taken in EKOS, so every provisional number in this document was
> shifted by +29 (0270 → 0299 … 0291 → 0320). References to other RFCs are unchanged.


Dec 15, 2026 · @Alexey

Status: accepted (2026-12-15, the user's instruction to build Phase 1 end to end). Part of the EKOS Data Platform program, Phase 0. Companion to RFC 0300.

## Summary

The conformance harness runs Debezium and ekos-cdc against the same database, drives the same workload, records what each emits and diffs the two streams event by event. An empty diff, apart from differences listed in a reviewed file, is the release gate for every ekos-cdc connector. "Debezium-compatible" in RFC 0300 means exactly: this harness passes.

The reference is the latest stable Debezium release, the 3.7 series as of 15 Dec 2026 ([Debezium releases](https://debezium.io/releases/)); the exact patch version is written into `COMPATIBILITY.md` and the harness image tag when the image is built.

### Goals

1. One command runs a scenario for one connector and returns pass or fail with a readable diff.
2. The same scenario files serve all four databases; database-specific cases sit beside the shared ones.
3. Golden recordings of Debezium's output are committed, so most checks run in CI without starting Debezium.
4. Fault injection (kill, network cut, log purge) is part of the scenario language, not ad hoc scripts.
5. Performance runs use the same setup and publish both tools' numbers from the same host.

### Non-goals

- Testing Debezium itself; where Debezium's behaviour looks wrong it is still the reference, and the case is noted.
- Sink conformance for Kafka clients (the broker's own tests cover that); the harness compares what reaches the topic.
- Long soak tests (days); a separate job after v1.

## How a run works

Both tools read the same database at the same time, so they see the same log; each writes to its own topic prefix on one Kafka broker, and a recorder turns each prefix into a file.

*Diagram: Both tools read one log; the diff is the release gate (conformance run · two capture paths, one diff)*

1. **Provision.** Start the database container with its CDC prerequisites, Kafka (KRaft, single node), Kafka Connect with the pinned Debezium connector, and ekos-cdc. Both get the same connector configuration; only `topic.prefix` differs (`ref` and `sut`), plus each tool's own offset and history storage.
2. **Setup.** Apply the scenario's schema and seed data.
3. **Start capture.** Start both; wait until both report the snapshot finished (or streaming started, per `snapshot.mode`).
4. **Workload.** Run the scenario's steps: SQL statements in named sessions (so transactions can interleave), waits, and faults.
5. **Quiesce.** Write a marker row to a sentinel table; the run ends when both streams contain the marker, or fails on timeout.
6. **Record.** Dump every topic under each prefix to JSON lines: topic, partition, key, value, headers, in arrival order.
7. **Compare.** Normalise both recordings and diff them under the rules of the next section.
8. **Report.** Write the result, the diff and both raw recordings to the run directory; exit non-zero on any unlisted difference.

### Modes

| Mode | Starts Debezium | Use |
| --- | --- | --- |
| `live` | Yes | Nightly on VPS-B, on demand from a PR, before every release |
| `record` | Yes | Refresh the committed golden recordings after a Debezium version bump |
| `golden` | No | CI on every PR: ekos-cdc against the committed recordings |

`golden` mode works because scenarios are deterministic: fixed seed data, explicit statement order, and every nondeterministic field normalised. A scenario that cannot be made deterministic is marked `live-only`.

### Layout

```
conformance/
  harness/                  Rust crate `cdc-conformance` (binary `cdc-conf`)
  scenarios/shared/*.yaml   run against every database
  scenarios/oracle/*.yaml   database-specific
  golden/<debezium-version>/<db>/<scenario>/ref.jsonl
  accepted-differences.yaml reviewed list, each entry with a reason
  compose/<db>.yaml         database + Kafka + Connect
```

## Comparison rules

Two recordings match when, after normalisation, they contain the same events in the same order per key, on the same topics, with equal keys, values, schemas and headers.

### Normalisation

| Field | Treatment | Reason |
| --- | --- | --- |
| Topic prefix (`ref` / `sut`), `source.name` | Replaced by a placeholder | Differs by design |
| `ts_ms`, `ts_us`, `ts_ns` at envelope level | Removed; checked only to be ≥ `source.ts_ms` | Wall-clock time of processing |
| `source.ts_ms` | Kept and compared | It comes from the database log, so it must match |
| Positions (`scn`, `commit_scn`, `lsn`, binlog file and position, GTID) | Kept and compared | Both read the same log |
| `source.sequence`, `source.snapshot` | Kept and compared | Part of the contract |
| Transaction ids | Kept and compared where the database assigns them; mapped to first-seen order where the tool does | Database-assigned ids must match |
| Kafka offsets, partitions, record timestamps | Ignored | Broker-assigned |
| Header `ekos.cdc.version` | Ignored | ekos-cdc only |
| JSON key order, number formatting inside JSON | Canonicalised before comparison | Not semantic |
| Schema part of each message (`schemas.enable=true`) | Compared in full: names, types, optional flags, parameters, defaults | Consumers generate code from it |

### Ordering

- **Streaming:** events for one key must be in the same order; events on one topic must be in the same order; across topics, order within a transaction is compared through the transaction metadata topic when it is enabled.
- **Snapshot:** rows arrive in a tool-specific order (ekos-cdc reads key ranges in parallel), so snapshot events are compared as a set per table, and the `snapshot` marker values (`first`, `last`, `true`, `last_in_data_collection`) are checked by rule instead of by position.
- **After a fault:** at-least-once allows duplicates of the unacknowledged tail in both tools. Recordings are de-duplicated by (key, position, event serial) before the diff, and the harness separately asserts that nothing is missing and that duplicates fall only inside the replay window.

### Accepted differences

Each entry in `accepted-differences.yaml` names the scenario or field, the difference and the reason, and is reviewed like code. An entry that no longer matches anything fails the run, so the list cannot rot. Known entries at the start:

- Snapshot row order and resumable initial snapshots (RFC 0300).
- Metrics are compared by a mapping table (JMX name to OpenTelemetry name), not by transport.
- Log and error message texts.

Anything else that differs is a defect in ekos-cdc until proven otherwise.

## Scenario library

A scenario is one YAML file: schema, seed, connector settings that differ from the defaults, and ordered steps. SQL is written per dialect only where the dialects differ.

```yaml
name: tx-across-log-switch
databases: [oracle]
config:
  snapshot.mode: no_data
setup:
  - sql: CREATE TABLE inv (id NUMBER PRIMARY KEY, total NUMBER(12,2), note VARCHAR2(100))
steps:
  - session: a
    sql: INSERT INTO inv VALUES (1, 10.50, 'open')
  - admin: ALTER SYSTEM SWITCH LOGFILE
  - session: b
    sql: ["INSERT INTO inv VALUES (2, 7.00, 'other')", "COMMIT"]
  - session: a
    sql: ["UPDATE inv SET total = 11.00 WHERE id = 1", "COMMIT"]
  - fault: { kill: sut, signal: KILL, restart_after: 2s }
  - session: a
    sql: ["DELETE FROM inv WHERE id = 2", "COMMIT"]
expect:
  events: 5          # 2 inserts, 1 update, 1 delete, 1 tombstone
```

`expect` is a sanity check on the reference itself; the pass criterion is still the diff.

### Shared scenarios (every database)

| Group | Scenarios |
| --- | --- |
| Basics | insert, update, delete, tombstone on and off, primary-key update (delete + create), truncate |
| Types | one table per type family: integers, decimals in each `decimal.handling.mode`, floats, strings and Unicode, dates and times in each `time.precision.mode`, binary in each `binary.handling.mode`, NULL in every column, defaults |
| Keys | single and composite primary key, no key, `message.key.columns` |
| Transactions | 50-statement transaction, rollback, savepoint rollback, interleaved sessions, transaction metadata topic |
| Snapshot | each `snapshot.mode`, empty table, 1 million rows, changes during the snapshot |
| Incremental snapshot | signal table `execute-snapshot`, stop, pause and resume, with concurrent changes |
| Schema change | add column, drop column, widen type, rename column, new table matched by the include list |
| Filters | table include / exclude, column exclude, `skipped.operations` |
| Transforms | `ExtractNewRecordState`, `ByLogicalTableRouter` |
| Heartbeat | heartbeat events and offset advance on a quiet table |

### Fault scenarios

| Fault | Assertion |
| --- | --- |
| `kill -9` during streaming, mid-transaction | No missing event; duplicates only in the replay window |
| `kill -9` during snapshot | Snapshot completes after restart; set of rows equal |
| Sink (Kafka) down for 60 s | No loss; reader pauses; memory stays under the configured limit |
| Source connection dropped | Reconnect and resume from the committed offset |
| Logs purged past the offset | Both stop with an error, or both re-snapshot under `when_needed` |
| Transaction above the buffer memory limit | Spills to disk; output equal |

Database-specific scenarios (Oracle: log switch, archived logs, RAC redo threads, LOBs; SQL Server: capture-instance change; MySQL: GTID failover, MariaDB GTID) are listed in each connector's RFC and live under `scenarios/<db>/`.

## Performance runs, reports and CI

### Performance

Performance runs reuse the harness with a load generator in place of scenario steps, one tool at a time on the same host so they do not compete. Numbers are published only from recorded runs, with the host, versions and configuration beside them.

| Measure | How |
| --- | --- |
| Streaming throughput | Events per second at a steady generated load, raised until lag grows |
| Lag | p50 and p99 of commit time to arrival in Kafka at fixed loads |
| Snapshot time | 10 million rows, one table and 100 tables |
| Memory | Peak resident memory of the capture process (for Debezium: the Connect JVM) |
| Start-up | Process start to first event |
| Recovery | `kill -9` to first event after restart |
| Source load | CPU and sessions on the database during capture |

### Reports

Each run writes `report.json` and `report.md`: scenario, versions, pass or fail, counts per topic, the first 20 differences with both sides, links to the raw recordings. The nightly job posts a summary line per connector; `cdc-ekos` can append the result to the ledger as a fact, so the EKOS console shows the conformance state next to the connector.

### CI and machines

| Where | What runs | When |
| --- | --- | --- |
| GitHub Actions | `golden` mode for PostgreSQL, MySQL, MariaDB, SQL Server; unit and property tests | Every PR |
| VPS-B | `live` mode for all databases, Oracle included; fault scenarios | Nightly; on demand from a PR label |
| VPS-B | Performance runs | Weekly and before a release |
| VPS-B | `record` mode | When the pinned Debezium version changes |

Oracle runs only on VPS-B: Oracle Database Free in a container for single-instance cases; the iDempiere Oracle test bed for the end-to-end case. RAC scenarios need a RAC environment and are marked `manual` until one exists. The Debezium Oracle connector needs the Oracle JDBC driver added to its image, and ekos-cdc needs Oracle Instant Client on the host or in a locally built image; neither is redistributed in the repository.

The conformance-runner agent (program plan) owns VPS-B: it starts a run from a PR label, attaches the report to the PR, and never edits `accepted-differences.yaml`; changes to that file need the user's approval.

## Milestones

| # | Exit | Program subtask |
| --- | --- | --- |
| H0 | Recorder and normaliser: two recordings of Debezium against the same PostgreSQL workload diff empty (the harness agrees with itself) | P1.9 |
| H1 | Scenario runner with sessions and faults; shared "Basics" and "Types" recorded as golden files for Oracle | P1.9 |
| H2 | `golden` mode in CI against the fake connector of RFC 0300 M0 | P1.2, P1.9 |
| H3 | Full shared library and Oracle scenarios; nightly `live` run on VPS-B | P1.9 |
| H4 | Performance runs and published report | P1.13 |

H0 comes first on purpose: if two Debezium runs do not diff empty, the normalisation rules are wrong, and that must be known before ekos-cdc exists.

## Tests of the harness itself

- Planted defects: a recording with one changed value, one missing event, one reordered pair and one wrong schema parameter must each fail with the right message.
- An accepted-differences entry that matches nothing fails the run.
- Normaliser golden tests per field class.

## Open questions

- [ ] Oracle version for the reference runs: Oracle Database Free 23ai only, or 19c as well (19c is what most ERP estates run; its image needs an Oracle account to pull).
- [ ] Should golden recordings live in the main repository or a separate `ekos-cdc-golden` repository (size grows with every Debezium version).
- [ ] Kafka for the harness: Apache Kafka in KRaft mode (reference behaviour) or Redpanda (lighter on VPS-B).
- [ ] Publish the harness as a standalone tool, so other Debezium-compatible projects can use it.
