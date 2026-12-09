# RFC 0285 — Orchestration and run-time values: dbt vars, Dagster partitions, asset dependencies

**Status:** Accepted (2026-12-09)
**Umbrella:** RFC 0278 (slice S9, plan C6).
**Builds on:** RFC 0264 (Talend context and `tContextLoad`), RFC 0267 (`globalMap` keys, `tFileList` as a landed
table with `$path`), RFC 0279 (Pentaho file inputs as landed sources), RFC 0281/0282/0284 (`etl-verify`, the Docker
runners, `talend verify` on Linux).
**Code:** `ekos-lakehouse` only: `etl-expr`, `etl-dbt` (new `orchestration` module), `kettle-rel`, `talend-rel`,
`pentaho-dbt`, `talend-dbt`, `bronze` (the Dagster template), `lakehouse-ext`, `tools/corpus-eval`. No EKOS code.
**Result:** below (devlog_383; lakehouse devlog_40).

## Problem

A Talend job or a Kettle transformation does not only move rows. It also reads values that are known only when it
runs, and it decides what runs when, and how many times. The translator refuses all of that today, each with its
own message:

| Measured on the corpus (scoreboard of 9 Dec 2026) | Count | Today's gap |
|---|---:|---|
| Pentaho Get variables, System info, Get rows from result, Block until steps finish with no input | 764 | «run-time values are not translated yet (RFC 0285)» |
| Pentaho file inputs whose name holds a variable (`${DATA_LOCATION}/${FILENAME}`, 577 of them in transmart) | 649 | «the file name `…` has no value at design time» |
| Pentaho Table input whose SQL holds a variable with no static value (`${START_YEAR}`, `${STUDY_ID}`, …) | ≈ 170 | «the SQL uses variables with no static value: …» |
| Pentaho Get variables with an input, Set variables, Copy rows to result | 94 | «… is not translated yet» / «run-time plumbing» |
| Pentaho file name read from a field | 13 | «the file name is read from field `…` at run time (RFC 0285)» |
| Talend `tContextLoad` | 90 | «tContextLoad (orchestration) has no relational lowering yet» |
| Talend `tFlowToIterate` | 46 | «tFlowToIterate (orchestration) has no relational lowering yet» |
| Talend `globalMap.get(…)` of a key set at run time (an iterated row, a `tJava` `put`) | ≈ 120 | «run-time value globalMap.get("…")» |
| Talend `tSetGlobalVar` with a computed value, `tRunJob` | 20 | «… has no relational lowering yet» |

Root-cause counts are smaller than the gap counts, because a refused input refuses every step after it: in
transmart, 532 run-time and 577 file-name gaps carry most of the project's cascades. Mapping them is the largest
single lever left on Pentaho's number.

The plan sets the limit (RFC 0278 risks, «scope creep in C6»): **no Talend or Kettle runtime clone.** A run-time
value becomes a dbt `var()`, a Dagster run-config value, a partition key, or an asset dependency, each recorded with
how its value is resolved. Anything else stays a gap with a question.

## Design

### 1. One expression for a run-time value

`etl-expr` gains `Expr::Var { name, ty }`: a value supplied when the model runs. The SQL printer renders it as

```sql
{{ ekos_var('study_id', 'varchar') }}
```

`ekos_var` is a macro written into every generated package (`macros/ekos_var.sql`). It reads `var(name)`, and
renders a **typed literal**, never raw text:

- text: `'…'` with `'` doubled;
- a number: the value must match a decimal number, else the macro raises a compiler error naming the variable;
- a date or timestamp: `DATE '…'` / `TIMESTAMP '…'` after the same pattern check;
- a boolean: `true` / `false` only.

So a value given at run time can never change the shape of the SQL (no injection through run config), and a model
compiles to the same SQL as today when the variable has a default and nothing is passed. The Trino-parse gate and
the anti-invention check see a typed placeholder literal in its place; a variable is an allowed atom, like a
`ref()`.

Variable names are the source's: `context__<name>` for a Talend context variable, `kettle__<NAME>` for a Kettle
variable (letters, digits and `_`). They are not prefixed by package: a default is part of each call, and Dagster
passes a value only to the models of the package it runs, so two packages never share a value by accident. The
manifest (§3) keeps what the job read.

### 2. Where run-time values come from, and what each becomes

**Pentaho.**

| Source | Becomes |
|---|---|
| Get variables, no input | one row (`Op::Values`) of `Expr::Var`s, typed as the step declares |
| Get variables with an input | a projection adding the `Expr::Var` columns |
| `${VAR}` in Table input SQL (`variables_active`) | each `${VAR}` replaced by a placeholder and parsed; a placeholder that is a whole literal or a whole quoted string becomes `Expr::Var` (typed number or text); one inside an identifier, a keyword or part of a string stays a gap: «`${VAR}` names a table or builds SQL text» |
| `${VAR}` in a file input's name | the landing spec's path is a template; its values come from run config, and the landed table keeps `ekos_file` (RFC 0279), so models read every file landed |
| file name read from a field, Get file names feeding a file input | the same, partitioned (§4) |
| System info, no input | one row: `system date (variable/fixed)`, `start date range` → `now()` as today; `Internal.Job.*`/`Internal.Transformation.*` names → text constants from the package; anything else stays a gap |
| Block until steps finish, no input | no data: an ordering edge only, recorded as an asset dependency (§5); its steps' gaps no longer cascade |
| Copy rows to result → Get rows from result (next transformation of the same job) | a `ref()` to the model the first transformation's result stream became; the job's order is an asset dependency |
| Set variables (static value or a one-row input that §2 lowers) | the variable's value for the transformations after it in the job: a default in the manifest, or a value computed by a model and passed by the orchestrator (§5) |
| Job parameters and `kettle.properties` | defaults of the variables, as `Scope` resolves them today |

A variable that **has** a static value (job parameter default, `kettle.properties`, a `Set variables` constant) keeps
today's behaviour when it names a connection, a host, a port, a directory or a table: those are deployment facts,
not data, and stay folded with the existing note. Only values that reach row data or a predicate become
`Expr::Var`, with the static value as the default.

**Talend.**

| Source | Becomes |
|---|---|
| `context.x` read by a model's expressions or SQL | `Expr::Var` with the context default as the var's default (today: folded to the default). Talend's `--context_param` is a dbt `--vars`; a model compiles to today's SQL when nothing is passed |
| `context.x` naming a connection, a host, a password or a directory | unchanged: deployment facts, never in a model (connections bind to lakehouse sources; a directory is the landing spec's) |
| `tContextLoad` | no data: the component is mapped; its input flow is the run config's source, recorded in the manifest («context loaded from `<file or query>` at run time») |
| `tSetGlobalVar` constant | unchanged (folded) |
| `tSetGlobalVar` / `globalMap.put` of a value computed from one row of a flow (a `tJava` after a one-row query, the `lastEtlTime` pattern of nms-mis) | `Expr::Var` with no default; the manifest names the model that computes it, and the orchestrator passes it (§5) |
| `globalMap.get("rowN.col")` under `tFlowToIterate` | see §4 |
| `tRunJob` | the child's models depend on the parent's preceding ones (asset dependency); its `CONTEXT_PARAMS` become the child's var values |

Any other `globalMap` key stays a gap, as today.

### 3. The orchestration manifest

Every package with a run-time value, a partition or a mapped component gets `orchestration/<package>.yml` (outside
`dbt/`: dbt would read a YAML file under `models/` as its own):

```yaml
version: 1
vars:
  - name: kettle__STUDY_ID         # what models read
    source: "${STUDY_ID}"          # what the job read
    engine: pentaho
    type: varchar
    default: null                  # or the static value
    resolved_by: run_config        # default | run_config | partition | computed | run_start
    computed_by: null              # model name when resolved_by = computed
    used_by: [stg_clinical_data]
partitions:
  - name: transmart__files
    kind: dynamic                  # dynamic | daily
    key: transmart__filename
    lists: "${DATA_LOCATION}"      # what a sensor lists, or the model whose rows are the keys
    models: [land_clinical, stg_clinical_data]
dependencies:
  - after: [model_a]               # run order the job imposed and refs do not already state
    before: [model_b]
    reason: "Block until steps finish `wait` in `load.ktr`"
```

Keys sorted, no paths outside the package, so an unchanged translation gives a byte-identical file. The proposal
and the console's Talend/Pentaho tab list it; the scoreboard counts mapped components from it.

### 4. Iteration: a join when it is relational, a partition when it is per file or per child run

Kettle and Talend run a sub-flow once per row. Two mappings, chosen from the IR, never guessed:

- **Join** (Talend `tFlowToIterate` whose iterated subjob is relational, e.g. Packt «DynamicDBLookup»: a file of
  keys → `tFlowToIterate` → a query per key; Cookbook ch10: fixed rows per iteration). The iteration flow is an input
  of the subjob, and each `globalMap.get("rowN.col")` is that input's column: a fixed-rows input becomes a
  projection over the iteration rows, a query input becomes `CROSS JOIN LATERAL` over the rewritten SQL with the
  placeholders bound to the iteration's columns. The union of the per-row runs is then one model, exactly. Allowed
  only when the subjob writes only to tables by insert (an update or delete per row depends on order) and has no
  side effects (files, logs are ignored as today); otherwise a partition or a gap.
- **Partition.** The iteration is over files (`tFileList` with a run-time directory or mask; Kettle Get file names
  feeding a file input; a file name read from a field) or over rows that each start a child job (`tFlowToIterate`
  → `tRunJob`, AODN's TSUNAMI_BUOYS: one child run per station). The package gets a Dagster partitioned asset:
  - **dynamic** partitions: a sensor adds one partition per file the landing directory holds (or per row of the
    model that lists the keys); each partition run lands that file (or binds that row's values) and runs the
    dependent models with the partition key as a var; the models are incremental on `ekos_file` (or the key);
  - **daily** partitions when the only run-time part of a directory is the date
    (`context.projectFolder + TalendDate.getDate("YYYYMMDD")`, fixture B's ODS jobs): the partition key is the
    day.

### 5. Dagster

`bronze::render::dagster` stays byte-identical for a plan without translated packages. A package with an
orchestration manifest adds `dagster/etl_<package>.py`, loaded by `definitions.py` when present:

- a `Config` class per package holding its `run_config` vars with their defaults; the dbt invocation passes them
  as `--vars` (JSON, never interpolated into a shell);
- the partitioned assets of §4: a landing asset per partition set (reading the file with the same code
  `etl-verify::files` lands with, so verification and production land identically) and the dependent dbt models
  selected by `dbt_assets(…, partitions_def=…)`;
- `computed` vars: an asset that runs the computing model's one-row query on Trino and passes the value to the
  downstream invocation;
- `dependencies`: extra asset deps on the dbt asset keys.

Generated Python is checked by `python -m py_compile` and, when a `dagster` is on PATH or in `EKOS_DAGSTER`,
`dagster definitions validate` in the corpus test; no network.

### 6. Fidelity and the scoreboard

A mapped orchestration component is neither a data transformation nor a gap. It gets fidelity `orchestrated`
(new, beside `exact` / `rewritten` / `gap`) with the manifest entry as its note, and is counted in `translated`.
A model that reads an `Expr::Var` is `rewritten` with the note «reads run-time value `<source>` (resolved by
…)». The scoreboard gains `fidelity.orchestrated`; `compare` treats it as part of `translated`.

### 7. Proof

- **Unit tests**, written first: `ekos_var` rendering and its refusals (a number var given `1; drop`, a quote in a
  text var); `${VAR}` placement (literal, quoted string, identifier, part of a string); each Pentaho step and Talend
  component above on a minimal file; join vs partition selection; byte-identical manifest on rerun.
- **Execution** (Principle 2), on Trino in the existing sandbox:
  - `ekos_var` against Trino: each type, a default, a passed value, a refused value;
  - **fixture B as a daily-partitioned asset:** the ODS jobs read `projectFolder/<YYYYMMDD>/ICOM_*_*.csv`. Run 1
    and run 2 of `talend verify` become two daily partitions of one Dagster asset (`dagster asset materialize
    --partition`), and the dbt tables after each partition are compared with the Talend Linux runner's dumps (S8).
    Exit check: equal for both partitions, with the mutation check unchanged;
  - **a `tFlowToIterate` join** on Packt DynamicDBLookup and Cookbook ch10: translated, and verified by execution
    on generated inputs where the runner can build the job (S8 codegen), else parsed and compiled only — the
    report says which;
  - **TSUNAMI_BUOYS** (`tFlowToIterate` → `tRunJob`, one run per station): the dynamic-partitioned asset is
    generated and validated by Dagster; its child reads a fetched file (`tFileFetch`, out of scope), so it is not
    run, and the RFC says so rather than claim it.
- **Pentaho:** the S6 verify reports for samples, SICONV and TPC-DI stay byte-identical, or each change is a
  newly verified model; a breadboard or national-voter-file transformation with Get variables verified with its
  variables passed.
- **Corpus:** scoreboard rerun; `compare` passes; the before/after per gap reason in the devlog.

## Out of scope

- Kettle job entries other than transformation order, Set variables, Copy rows to result (mail, FTP, shell, wait
  for file, …): gaps with a question, as today.
- Error-handling flows (`COMPONENT_ERROR`, `tDie`, Kettle error hops), loops (`tLoop`, `tInfiniteLoop`), `tSleep`,
  sensors that wait on external systems: questions.
- Variables that build SQL text or name tables: gaps («builds SQL text»), never raw Jinja.
- Talend joblet-level context, Kettle `Internal.Kettle.*` values other than names.

## Owner's decisions (2026-12-09)

| Question | Decision |
|---|---|
| How mapped orchestration components count | fidelity `orchestrated`, counted in `translated`, shown as its own column (§6) |
| The exit-check demo | fixture B's ODS jobs as a daily-partitioned Dagster asset, two partitions = verify runs 1 and 2, compared with the Talend Linux runner; `tFlowToIterate` proven by the join mapping; TSUNAMI_BUOYS generated and validated, not run |
| Which Talend context variables become `var()`s | **all** that a model reads (§2), not only those a run can replace. Every Talend model reading a context value changes text (not compiled SQL): the golden manifests are regenerated and the change is explained in the devlog |

## Result (2026-12-09, devlog_383; lakehouse devlog_40)

**Exit check met.** Fixture B's six ODS jobs run as one **daily-partitioned Dagster asset** in the lakehouse
stack (Trino + Polaris Iceberg on SeaweedFS, `dagster asset materialize`, dagster-dbt with dbt-trino). Run 1's
files are the folder of 2026-12-08 and run 2's of 2026-12-09; each partition lands its folder
(`lakehouse talend land`) and `dbt build`s the 14 models and tests after it (PASS=14 both times). `lakehouse talend
check-built` then compares the tables **dbt itself built** with the Linux sandbox run of RFC 0284: after run 1, 3
equal, 0 differ, 12 not verified, control passed; after run 2, 1 equal, 2 differ (the Talend jobs' own run-2
errors, as RFC 0268 found), 12 not verified — **model for model the same as `talend verify`**, whose report is
itself unchanged (3 equal, 12 not verified, 8 of 11 mutants killed). `scripts/etl-orchestration/fixture-b-daily.sh`
repeats it. TSUNAMI_BUOYS (`tFlowToIterate` → `tRunJob`) gets a dynamic partition keyed by `context__stationId`;
Dagster validates the definitions; it is not run (its child reads a fetched file).

**Numbers** (scoreboard, `compare` passes but for one explained row):

| | Before | After |
|---|---|---|
| Pentaho translated / (translated + root causes) | 3 562 / 6 802 (52.4 %) | **5 611 / 8 902 (63.0 %)** |
| Pentaho, PostgreSQL mode | 3 452 / 6 724 | **5 436 / 8 773** |
| Talend translated / components | 2 368 / 3 521 | **2 458 / 3 521** |
| «run-time values are not translated yet» (Pentaho) | 764 | 0 |
| «Get variables is not translated yet» | 68 | 0 |
| Talend `tContextLoad` gaps | 90 | 0 (orchestrated) |
| components / steps `orchestrated` | — | 91 Talend, 180 Pentaho |
| `dbt parse` | 13 + 13 + 99 pass | the same |

The denominator grows because steps that were cascades of a run-time value now reach their own root cause
(transmart: 290 → 1 865 translated, root causes 1 437 → 1 574). MARLO-BI loses 5 enabled silver models: the
transformation writing `stg_pre_group_sdg` read `${START_YEAR}` and had no model; now it has one, disabled by
`group_concat`, and the readers of that table follow it (they had read the lakehouse copy of a table the package
itself writes).

**Owner's decision 3 (all context variables).** Every Talend context variable a model reads is `context__<name>`;
one naming a schema or table in a query (fixture B's `"{{context.schema_ods}}"."ODS_CLIENT"`) is folded, decided per
occurrence, or fixture B lost four silver models. Fixture B's calendar reads `context__dtDebCalendrier`.

**Found only by running the real stack** (the verifier's memory catalog and its emulation of dbt hid each):

1. **Iceberg reserves `$path`.** A landed Talend file's path column (`$path` since RFC 0267) cannot exist in an
   Iceberg table. Renamed `ekos_file`, the name Pentaho's landed files already use.
2. **dbt's `check` snapshots versioned every row** when `check_cols` were upper case: dbt compares them as text
   with the snapshot table's columns, which Trino stores in lower case, takes the column for a new one and marks
   every row changed. `check_cols` are now written in lower case (Talend and Pentaho). `verify`'s emulation of
   dbt's second build had shown the right answer for the wrong reason.
3. **A var with no default was an untyped `NULL`**, which Trino cannot make a column of (found re-verifying
   Pentaho's samples): such a call is now `CAST(… AS <type>)`.
4. The new commands first ran their blocking Trino client on the CLI's async runtime and stalled after a few
   statements; they run off it now, as `verify` does. Inserts are batched by size (about 256 KiB), since Iceberg
   commits once per `INSERT`.
5. A daily partition must include today (`end_offset=1`): the job reads the folder of the day it runs.

**Unchanged by the slice:** Pentaho S6 reports for SICONV and TPC-DI byte-identical; the samples' report differs by
one model that now builds (162 built, was 161), every verdict the same. 551 lakehouse tests, clippy and fmt clean;
the fixture tests (B–E) pass, among them one S8 left failing (an empty `tMap` expression is `CAST(NULL AS …)` and the
pattern recogniser now reads it as `NULL`).

**Not done** (TODO): `tFlowToIterate` over a relational subjob as a join (§4 — the plan's demo is met by the
partition instead); Kettle rows from/to result and Set variables between transformations; `globalMap.put` of a
computed value (`computed` resolution); file names a Kettle variable builds (transmart's
`${DATA_LOCATION}/${FILENAME}`, 678 gaps) as a dynamic partition; a sensor listing dynamic partition keys.
