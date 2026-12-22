# RFC 0312: ekos-flow — an orchestrator whose graph nobody writes

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299 (Data Platform), Phase 5. The Phase 5 plan of 2026-12-20 calls this "RFC 0283"; that number
was taken, and RFC 0299 had reserved 0312–0314. Plan subtasks P5.4–P5.14, P5.17, P5.18, P5.21–P5.23.
**With:** RFC 0313 (workflows and the editor), RFC 0314 (Python steps, Dagster and Airflow wrapping).
**Evidence:** the spikes P5.1 and P5.2 in `ekos-lakehouse/spikes/flow` (README there: what was read, run and
measured, and how each check was shown to fail).
**Builds on:** RFC 0190 (the lakehouse; run facts; MCP read-only), RFC 0192 (bronze), RFC 0196 (health), RFC 0227
(`lakehouse run`), RFC 0258 (dashboard health), RFC 0260 (pause and resume under change), RFC 0303 (`cdc` mode),
RFC 0308–0311 (the native engine).

## 1. Problem

Every ekos-lakehouse project is orchestrated by a Dagster project that `lakehouse generate` writes into the
pipeline repository: one asset per bronze table on the `trino` profile, five steps on the `native` one, dbt through
`dagster-dbt`, a health asset, two schedules. It works, and it has three costs:

- **Two descriptions of one pipeline.** The approved plan says what the pipeline is; the generated Python says it
  again. After `generate` or a committing `sync` the code location must be reloaded (tracked in
  `.lakehouse/dagster-loaded`), or Dagster runs the old graph. RFC 0196 found a false "healthy" because results were
  read from the wrong dbt target directory.
- **Weight.** Dagster serving the iDempiere project held 1.9 GB at rest with dbt-trino's definitions, 0.7 GB with
  the native ones (RFC 0308 §7b); a Python process per step cost 5.4 s of start-up against 3.3 s of work.
- **What it cannot say.** Long-running ekos-cdc processes are outside it; a table paused by a schema change
  (RFC 0260) is honoured by code we generate into each asset, not by the scheduler.

ekos-flow is a Rust orchestrator for these pipelines. **Its graph is not written by anyone: it is computed from the
pipeline repository at a commit**, so which graph runs has one answer — the commit — and the orchestrator cannot be
out of step with what was approved.

It is not a general workflow engine (custom steps exist, RFC 0313/0314, but the product is the lakehouse pipeline),
not a second source of truth (plans, approvals and health stay in the ledger and the repository; ekos-flow holds run
state only), and not a place where agents act (MCP stays read-only: an agent investigates, never reruns, merges or
approves).

### The profile rule

As the engine became a profile in Phase 4, the orchestrator becomes one: `orchestrator = "dagster"` (the default)
or `"flow"` in `[extensions.lakehouse]`. `generate` keeps writing the Dagster project for the first; the second needs
no generated orchestrator code. Both must produce the same materialisations and the same run facts from the same
commit (§10). Dagster stays supported.

## 2. Decisions

| ID | Decision | Choice | Why |
| --- | --- | --- | --- |
| F1 | Build or adopt the core | **Own core** | P5.1: of the four candidates the only mature one (rivers 0.7.2) defines the graph in Python modules and keeps state in SurrealDB, under the Business Source Licence; swale is close to this design but single-author, UTC-only, replays every missed firing and requires partitions; ironflow is inactive; arco brings its own catalog. The parts that matter here would be built on top of any of them |
| F2 | State store | SQLite for one node, PostgreSQL for a server, one trait | P5.2 ran on SQLite; the operations are three (lease, read after, compare-and-append) |
| F3 | Time partitions | Not in v1 | The pipelines are watermark- and CDC-driven; backfill is a selection |
| F4 | High availability | One active scheduler, a standby waiting on the lease | P5.2's lease and fencing |
| F5 | The console's job runner | Coexist: pipeline runs go to ekos-flow, EKOS core commands stay on the per-workspace queue | Two run models are merged later, not in this phase |
| F6 | Airflow as a third generated profile | No: wrap only (RFC 0314) | Generating a third orchestrator's code is not worth its upkeep |
| F7 | Repository | A workspace member of ekos-lakehouse: crates `flow-core`, `flow-exec`, binary `ekos-flow` | As `lakehouse-engine` / `ekos-lake` in Phase 4 |
| F8 | Who may launch | The console's write role, and API tokens for CI | Agents never |

**F1 measured (2026-12-22, after acceptance).** With the owner's consent rivers 0.7.2 was run from its published
wheel on the real iDempiere graph (1,702 assets, 861 edges; ekos-lakehouse `spikes/flow/rivers`). It ran the graph
in order in about 20 s with 8 workers (235 MB). Killed and resumed with the same run id, it ran again between 249 and
735 steps that had already finished (in-process: 2–3), because a completion waits in an in-memory queue before it is
written: the opposite of rule 2 below, and of rule 4 for a step that is not idempotent. Its embedded store admits one
process; a standby needs the SurrealDB server. F1 stands. swale was not run.

## 3. Assets and the graph

An asset is something a run brings up to date. `graph(repo, commit)` is a pure function of the files below at that
commit; the ledger's lineage is used to cross-check the edges and to explain them in the console, never to define
them.

| Kind | Derived from | Materialised by |
| --- | --- | --- |
| Source | `lakehouse.lock.json`: tables in scope | not materialised; observed (reachability, CDC lag) |
| CDC service | tables with mode `cdc`; `cdc/<source>.properties` | a supervised ekos-cdc process (§8) |
| Bronze table | `lakehouse.lock.json` | `load` (scheduled modes) or the CDC service's sink |
| Silver model | the generated models and the `source()` / `ref()` they read | `model` |
| Gold mart | approved mart definitions (`marts/<mart>.md`) | `gold-publish` |
| Dashboard | `dashboards/<key>.yaml` | `dashboard-health`; never rebuilt by the orchestrator |
| Maintenance | the maintenance policy per table | `maintain` |

Edges: bronze from source, silver from the bronze tables and models its model reads, marts from silver, dashboards
from marts. `ekos-flow graph diff <a> <b>` shows what a commit changes; when `HEAD` moves, the next run uses the new
graph and the console shows the diff. A run keeps the commit it started on.

The graph builder reads models through the same parser `ekos-lake build` uses on the native profile (RFC 0310), so
the two cannot disagree on what a model reads.

## 4. Runs, steps, events

- A **run** is a selection of assets with a reason (schedule, freshness, sensor, manual, upstream) and the commit.
- A **step** materialises one asset or performs one action. Kinds are a closed set: `sync`, `load`, `cdc-service`,
  `model`, `test`, `reconcile`, `gold-publish`, `maintain`, `dashboard-health`, `health`, and the user kinds `sql`,
  `command`, `python` (RFC 0313, 0314). Each built-in kind runs the `ekos-lakehouse` / `ekos-lake` command the
  Dagster project runs today, so behaviour does not fork.
- **States:** queued, running, succeeded, failed, cancelled, timed out, interrupted, skipped (an upstream is not
  available, with which and why), paused (RFC 0260).
- **Events** are appended to the state store; a run's state is a fold over its events and is never stored. These are
  the events of the spike (`RunCreated`, `Intent`, `Started`, `Finished`, `Lost`, `Skipped`, `Paused`,
  `RunFinished`) plus `Cancelled`, `TimedOut` and the trigger's record.

### 4.1 The rules P5.2 established

1. **Intent before start.** An attempt is written as `Intent { run, step, attempt }` before the executor is asked
   for it; **the executor de-duplicates on that key**. A crash between the two is recovered by asking the executor.
2. **No scheduler memory is load-bearing.** Each decision is made from the folded log; what was not written is
   decided again.
3. **Every write is fenced twice:** by the lease's epoch, and by the log position the decision was made from
   (compare-and-append). The second was found by the real-process test: two schedulers started under one name both
   held the lease and both wrote `Finished` for one attempt, after which no scheduler could fold the log. A holder is
   a process (name, pid, start time), never a configured name alone.
4. **An attempt the executor reports lost** is retried with the next attempt number when its kind is idempotent (up
   to three, with back-off), and otherwise is `interrupted` and never retried automatically. A loss is recorded only
   when the executor says so; an attempt it never received is started, not declared lost.
5. **Downstream of a failed, interrupted, skipped or paused step is skipped**, with the reason; independent steps go
   on.
6. **The log must fold.** A transition the fold rejects is refused by the store, not appended (a defect then stops
   one decision, not every future scheduler).

The spike held these over 3,000 simulated scenarios (17,308 scheduler crashes, 39,667 lease takeovers, 8,564
executor deaths) and 40 real-process runs (360 schedulers killed with SIGKILL, 152 step processes killed); each
check failed when its rule was removed. The property test and the kill test move into the product's CI.

### 4.2 Idempotency per step kind

| Kind | Idempotent | Why, or what makes it so |
| --- | --- | --- |
| `sync` | yes | a second run on the same source compares equal and commits nothing |
| `load`, full | yes | replace (RFC 0308 §4.1) |
| `load`, incremental or append | **only with its run id**: before appending, the step looks for its run id's snapshot (`_ekos_run_id`, the "unknown outcome" rule of RFC 0308 §4.2) and does not append twice | the Trino profile's `INSERT` has no such check: there, an incremental load is not retried automatically |
| `cdc-service` | yes | a service is restarted from its committed offsets |
| `model`, `test`, `reconcile`, `maintain`, `dashboard-health` | yes | replace, read, or keyed facts |
| `gold-publish` | yes | build into `marts.next.duckdb`, reconcile, rename |
| `health` | yes | alerts carry a key per run and state; a repeated alert is not sent twice |
| `sql`, `command`, `python` | no, unless the workflow declares `idempotent: true` | the orchestrator cannot know |

## 5. Triggers

| Trigger | Behaviour |
| --- | --- |
| Cron | From the approved plan (`bronze-schedule`, `maintenance-schedule`), so a schedule change is a plan change. Time zone explicit (`chrono-tz`); **after downtime, missed ticks run once**, not once per tick; a run longer than its interval does not overlap the next unless allowed |
| Freshness | A mart declares a maximum age; the planner schedules the upstream chain so that it holds, and reports when it cannot |
| Sensor | Bronze advanced (a CDC commit or a load) triggers dependent silver in micro-batches, no more often than a minimum interval; CDC lag above a limit raises an alert, not a run |
| Upstream | Propagation inside a run |
| Manual | CLI, console, API: an asset selection with its upstream or downstream closure; backfill is re-materialising a selection |

## 6. Planner

From a trigger to steps: the closure over the graph; removal of paused assets and of everything downstream of them;
concurrency pools (per source database, per engine, global); priorities. **Paused** comes from the run-time state
`lakehouse sync` already writes (`.lakehouse/status.json`, never committed): a table in `paused` is skipped with its
proposal named, and resumes on the first run after the proposal is merged and `generate` has run.

The planner decides **a batch per tick** (every ready intent in one append). The spike decided one action per tick and
re-read the whole log each time: 9.8 s of scheduling for a 1,802-asset run, 65 s for 5,000, growing with the square
of the run. The product keeps the folded state in memory, reads only events after the last folded one, and refolds
from scratch only on taking the lease.

## 7. Executors

```rust
trait Executor {
    fn start(&mut self, key: &Key, step: &StepSpec) -> Result<()>; // de-duplicates on key
    fn poll(&mut self, key: &Key) -> Poll;                          // Unknown | Running | Done(outcome) | Lost
    fn cancel(&mut self, key: &Key) -> Result<()>;
    fn logs(&self, key: &Key, from: u64) -> LogChunk;
}
```

- **Local process** (default, v1): the spike's executor. An attempt is a directory named by its key (creating it is
  the de-duplication); the step is started in its own session so it outlives the scheduler; it writes its pid, its
  log and its exit code. Lost = no exit code and no live process.
- **Container**, **Kubernetes job**, **serverless container job** (P5.14): the same four calls; the key is the
  job's name. These are the cloud targets EKOS core already deploys to (RFC 0232).

An executor needs no fencing token: P5.2 showed that a late start from a deposed scheduler can only name a key the
executor already has.

## 8. CDC services as supervised assets

A `cdc-service` asset is a long-running ekos-cdc process per source, started from the generated properties. The
supervisor restarts it with back-off, records each start and exit, exposes its lag (from ekos-cdc's metrics) to
sensors, and stops it cleanly on `ekos-flow pause <source>` or when the plan no longer has a `cdc` table for it. A
crash loop raises an alert and keeps downstream sensors quiet. Services have their own rules, not a batch step's: they
are not "retried", and their state is up, starting, backing off, stopped.

## 9. State, facts, interfaces

- **State store:** `Store { lease, read_after, append(epoch, after, events) }` on SQLite or PostgreSQL. Retention of
  finished runs is a setting; the ledger keeps the facts for ever.
- **Ledger facts at step end:** the `LakehouseRun`, reconciliation and health facts the Dagster project writes today
  through `lakehouse run-report`, written by the step's own command, so health, alerts and the MCP tools read what
  they read now. Dashboard health (RFC 0258) and `publish-health` become a built-in last step of every run (the
  generated Dagster project lacks the latter today).
- **CLI:** `ekos-flow serve | run | status | cancel | pause | resume | graph | graph diff`. `lakehouse run` and the
  console's "Run the pipeline" call ekos-flow's API on the `flow` profile, Dagster's on the other.
- **HTTP API** for the console, with server-sent events for logs, as the console's runner does today; authorisation
  through the console's roles (F8).
- **MCP:** unchanged. The read tools (`ekos_pipeline_status`, `ekos_table_health`, `ekos_dashboard_health`) read the
  ledger; ekos-flow adds no write tool.
- **OpenTelemetry** metrics and **OpenLineage** run events out (P5.17).

## 10. Proof

**Conformance against Dagster** (P5.21): one commit, one frozen source state, run under both profiles, on iDempiere
and Dolibarr (CDC included). Passes when the materialised, skipped and paused assets are equal; every step ran after
its upstream (compared as a partial order); the run, reconciliation and health facts are equal after normalising ids
and times; the data is equal under the Phase 4 equivalence comparison; and each planted event ends in the same states
and alerts on both:

| Planted event | Expected on both |
| --- | --- |
| One bronze load fails | that table failing; its silver and marts skipped with the reason; all else green; dashboard failing with the table named |
| A table loses its grant | refused in the plan with the reason; not a schema change; others unaffected |
| A source change that is not safe | that table paused, proposal opened; after approval and `generate`, it resumes and catches up |
| A silver test fails | the mart is not published; the previous marts file stays |
| Reconciliation diverges; the planted control does not fire | mart failing; run unverified |
| A commit lands during a run | the run finishes on its commit; the next uses the new graph |

**Failure suite** (P5.22, ekos-flow only): the scheduler killed at every step boundary and mid-step for each step
kind; an executor process killed; the state store away for a minute; two schedulers started; cron across a
daylight-saving change, downtime over several ticks, a run longer than its interval; a CDC crash loop; a graph of
5,000 assets (planning time and memory recorded).

**Measurements** (P5.23), both profiles on one host: memory at rest, start-up to the first accepted run, overhead
of a no-op step, full pipeline time for iDempiere and Dolibarr on the same engine, sensor reaction time, and new
commit to new graph in effect (against Dagster's code-location reload).

## 11. Parity

Each line of the plan's parity table is a requirement of this RFC; none is dropped:

| Today, with Dagster | In ekos-flow |
| --- | --- |
| Bronze assets per table from the plan; a maintenance schedule | §3; maintenance as scheduled assets |
| Silver through `dagster-dbt`, results read from the invocation's target directory | the `model` step returns its results in its output; a step that cannot record results fails |
| Gold built into `marts.next.duckdb`, reconciled, published by rename | `gold-publish`, same order |
| The scheduled run starts with `lakehouse sync` | `sync` is the first step of the default workflow; its outcome decides what is paused |
| A failing table does not fail the others | §4.1 rule 5 |
| `lakehouse/health` runs `alert` and `metrics` | a built-in last step, with dashboard health |
| Run facts through `run-report` | §9 |
| Reload the code location after `generate` | no code location: the graph follows `HEAD` |
| `lakehouse run` and the console button | call ekos-flow's API |
| Schedules from the plan | §5 |
| `git` for `sync` commits | unchanged: the runner image carries `git` |
| Dashboard marts not orchestrated yet (RFC 0248) | in scope: dashboard marts are assets like any mart |

## 11a. As built

**P5.4 (2026-12-22, ekos-lakehouse `crates/flow-core`, `crates/flow-exec`, `crates/ekos-flow`; devlog_79).**
- `Store` has two calls more than §9 names: `release`, which gives the lease up on a clean stop, and a run-request
  inbox (`submit`, `requests_after`). A client asks for a run without the lease, and the holder turns the request into
  `RunCreated`, deduplicated by run id.
- Positions in the log are explicit (`after + i`) on both SQL stores; PostgreSQL locks the lease row in every append.
- The planner's batch is built as §6 says: one fenced append per tick, then the starts.
- Measured with steps that finish at once:

  | Graph | Scheduling time | Slowest tick | Peak memory |
  | --- | --- | --- | --- |
  | iDempiere, 1,702 steps | 0.07 s (28 ticks) | 5.5 ms | 7 MB |
  | 5,000 steps | 0.47 s | | |
  | 20,002 steps | 6.9 s | 83 ms | |

**P5.5 (2026-12-22, ekos-lakehouse `crates/flow-graph`, `crates/lake-project`; devlog_80).**
- "The same parser `ekos-lake build` uses" is now its own crate, `lake-project`. It has a structure mode for a
  project on any profile: it reads no environment and skips run hooks and macro copies. The scheduler therefore
  shares the reader without linking the engine.
- Keys are Dagster's, so P5.21 can match the two orchestrators' assets by name. Edges are finer than Dagster's: a
  DuckDB mart needs the models it reads, not all of silver, and the marts share one publish step.
- A dbt source the plan does not list (Pentaho's landed files) is an `external` asset that nothing runs.
- The cross-check is `lakehouse graph check`, against the latest compiled model, not the ledger's history:

  | Repository | Result |
  | --- | --- |
  | iDempiere | 861 of 861 edges agree |
  | Dolibarr | 447 of 447 agree |
  | The Pentaho demo | 54 edges through snapshots, which EKOS's dbt analyzer does not read, and 102 out of disabled models, which it compiles; both are RFC 0117 follow-ups |

**What the mutation tests showed about §4.1.** Rule 3's length fence and rule 1's "an intent never received is
started, not lost" each fail the property test when removed. The epoch fence and writing the intent before the
start do not fail it. With a deterministic attempt key that the executor deduplicates, and decisions made from a
prefix of the log, the length fence alone keeps the log consistent. Both stay: the epoch stops a deposed scheduler
working, and the intent keeps an unrecorded attempt from running once runs can be cancelled.

## 12. Not in this RFC, or not yet

Time partitions (F3); active-active schedulers (F4); merging the console's two run models (F5); executors beyond
local process before P5.14; any write through MCP. Workflows, the editor and user steps are RFC 0313; Python steps
and moving from Dagster or Airflow are RFC 0314.
