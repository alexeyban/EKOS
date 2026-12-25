# RFC 0327: the `distributed` engine profile — the native engine's models on a Ballista cluster

**Status:** draft (2026-12-25). Written after stage A of the Phase 8 plan, which ran on one host. Sections 5 to 7
are proposals that stages B and C (the Iceberg matrix, three machines, scale factor 100) have to confirm before
this RFC can be accepted. No product code is written until then.
**Program:** RFC 0299 (Data Platform), Phase 8, subtasks P8.5–P8.10. The Phase 8 plan of 2026-12-23 calls this
"RFC 0295"; that number was taken (0292–0298 are the data-project documents). The Spark SQL dialect, the plan's
"RFC 0296", will be RFC 0328 and is not written yet.
**Builds on:** RFC 0308 (native engine), RFC 0309 (catalog and storage), RFC 0310 (silver runner), RFC 0155 and
0156 (canonical form, tiers V1–V3).
**Evidence:** `ekos-lakehouse/spikes/distributed` (`README.md`: versions, commands, 30 numbered findings;
`FINDINGS.md`: the summary and the go or no-go).

## 1. Problem

Phase 4 made the engine a setting: `trino` or `native`. `native` is DataFusion on one node, which covers
ERP-sized estates. A client whose tables do not fit one node today has to take the `trino` profile and a JVM
cluster. The question of Phase 8 is whether the same generated models, the same plan and the same reconciliation
can run on a Rust cluster, as one more value of that setting and nothing else.

## 2. What stage A found

Three containers on one server, over the Phase 4 base (Lakekeeper, RustFS), with the iDempiere demo: 849 silver
and 4 gold models as `ekos-lake translate` writes them, bronze of 901 tables and 183,672 rows.

1. **The upstream Ballista images (56.0.0) run 848 of the 853 models as written,** with rows equal to the native
   build. The other five call functions that `lakehouse-engine` adds to DataFusion: `ekos_date_trunc`,
   `ekos_sum`, `ekos_lower`, `ekos_text`, `to_utf8`, `to_hex`, `hmac_sha256`.
2. **Ballista 54.1.0 built with those functions runs 853 of 853 as written,** rows equal. V1–V3 through
   `ekos-migrate-validate`, the cluster as one reader and `ekos-lake` as the other: 853 of 853 equal, and the
   planted change found on 468 of the 468 tables that have a row.
3. **A function has to be in three processes:** the client that plans, the scheduler that reads the plan, the
   executors that run it. Ballista has a hook for each. Its client replaces the functions of a state passed to
   it with its own list, so they are registered after the remote session is made.
4. **Writes work as "the cluster computes, one process commits".** `lakehouse-engine`'s `write::replace_as` and
   `write::append` take a stream of record batches; a Ballista query is one. The table that came out was read
   equal by iceberg-rust and by Sail.
5. **Reads work when the snapshot has no delete file:** the client asks iceberg-rust for the snapshot's data
   files, the executors read them as Parquet. The upstream executors know no Iceberg.
6. **Sail (0.8.0) does not take the generated SQL.** A double-quoted name is text in Spark SQL: 0 of 853 as
   written, 848 equal with backticks. It does read and write Iceberg tables in the Phase 4 catalog.
7. **Ballista cuts a decimal average where Sail rounds it** (TPC-H query 1, last digit). Whether Ballista and
   single-node DataFusion agree everywhere is what P8.9 has to show; on the 853 models they did.

## 3. Decision

A `distributed` profile is worth building on Ballista, under the conditions of section 8. It is a build of
ours: the upstream release images cannot run every generated model, and no configuration makes them.

Sail does not become a profile in this RFC. It stays a checked engine for a client's own Spark jobs; what it
would take to send generated models to it is in section 9.

## 4. What stays as it is

The extraction plan and its approval, the generated dbt project (the `native` one, byte for byte), the dashboard
bundles, reconciliation and its expected results, sign-off, the catalog, the object store, the table format, and
the `native` profile itself, which remains the default.

## 5. The profile (proposal)

```toml
# ekos.toml
[extensions.lakehouse]
engine = "distributed"

# lake.toml
[cluster]
scheduler = "df://scheduler:50050"
```

1. **One crate holds the session.** What `Engine::new` adds to a DataFusion session (functions, the cast rule,
   the four settings) moves behind one function that a local session and a Ballista session both call. Today it
   is three calls in `session.rs`; the spike repeats them.
2. **Three programs from that crate:** `ekos-lake` as the client, a scheduler and an executor, each Ballista's
   own entry point with the session builder or function registry replaced. They are released together, from one
   lock file, and the cluster refuses a client of another version.
3. **Ballista and DataFusion move as one set** with `lakehouse-engine`, as the iceberg crates already do. The
   spike used Ballista 54.1.0 because the engine is on DataFusion 54.2. Moving to Ballista 56 means moving the
   engine to DataFusion 56 first, which also removes the cast workaround of `casts.rs`.
4. **Dispatch.** A model's query goes to the cluster; everything else `ekos-lake build` does (order, tests,
   history, the manifest) stays in the client. Tests are queries and go to the cluster too.
5. **`ekos-lake cluster up | status | down`** starts and watches the scheduler and executors from the release's
   version manifest: Compose on one server for a trial, a Helm chart for real nodes. EKOS manages no machines.
   `status` has to say when no executor is registered: in the spike a query then waited without an error.
6. **Facts.** Which profile built a table, with how many executors and which engine version, is recorded with
   the run. A table built on one profile and read on another is normal.

## 6. Reads and writes (proposal)

1. **Write: design 2 of the plan.** The cluster computes; the client writes data files and commits with the
   Phase 4 code. One commit path, already tested against Trino and Spark. Its limit is stated, not hidden: every
   written row passes through the client. Stage B measures where that stops being acceptable. Design 1
   (executors write, the client commits their file list) is the follow-up if it does, and needs the data-file
   writer in the executor, not a second commit path.
2. **Read: a table provider the executors can run.** The first version plans in the client and ships a Parquet
   scan. A snapshot with delete files, which the native profile's upserts produce, needs the scan with deletes
   applied in the executor. Options, to be decided in stage B: `iceberg-datafusion`'s scan with a physical codec
   for Ballista; Ballista's own experimental Iceberg crate; or refusing such a table until it is compacted. The
   last is a limit a client would meet early, so it is not the plan.
3. **Loads from a source stay single-node.** `ekos-lake load` reads the source database through one connection
   per table. The cluster is for silver, gold, tests and reconciliation.

## 7. Same result on every profile (proposal)

The gate is P8.9: every generated model built on `native` and on `distributed` from one bronze snapshot, outputs
equal row for row, order aside, for every reference estate; a small estate in CI. A difference blocks the
profile, not the model. Known places to look, from stage A: averages of decimals, zone spelling of timestamps
(`+00:00` and `UTC`), and anything that depends on the order of rows inside a partition.

Reconciliation uses the DataFusion canonical form unchanged: the cluster is a DataFusion session with the same
functions. No new dialect is registered.

## 8. Conditions before acceptance

| Condition | Stage |
|---|---|
| The Iceberg matrix passes for what the native profile writes, delete files included, and Trino reads what the profile wrote | B |
| Two writers at once: one commit wins and the other fails cleanly; an executor killed during a query leaves no partial commit | B |
| Three real machines: the models and V1–V3 again, and the generated tests | C |
| Scale factor 100 with `native` and `trino` as base lines; the size at which design 2's single writer is the limit | C |
| The profile is called shipped only when P8.9 passes | D |

## 9. What Sail would need

Not part of this RFC's decision; recorded so it is not rediscovered.

- An emitter for Spark SQL: names in backticks, `TIMESTAMP_NTZ` where the model has a timestamp without a zone,
  and the engine's functions as Spark functions or UDFs, the masking function among them.
- A canonical form for Spark SQL in `ekos-migrate-validate` (RFC 0155), with the conformance kit passing through
  a real Sail.
- A rule for where a table's files go: Sail placed them at `<warehouse>/<table name>/`, without the namespace,
  and a dropped table's name could not be created again.
- Kubernetes: Sail has no cluster mode outside it. Worker pods are per client session and stay for the idle time.

## 10. Not decided here

- The Spark SQL source dialect in EKOS core (RFC 0328, lane B of the plan). It does not depend on this RFC.
- Machine sizes and the cloud for stage C (decision E7 of the plan).
- Whether the scheduler is one process or needs a standby.

## 11. Tests (when the profile is built)

- The session crate: every function `Engine::new` registers is also in the scheduler's and the executor's
  registry (a test compares the lists, so a new function cannot be added to one side only).
- The conformance run of section 7 on a Compose cluster in CI, on the smallest reference estate.
- A client of another version is refused with a message that names both versions.
- `cluster status` with no executor registered says so and exits non-zero.
