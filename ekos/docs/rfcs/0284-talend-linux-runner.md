# RFC 0284 — Talend Linux runner: build and run Talend jobs in Docker

**Status:** Accepted (2026-12-09)
**Umbrella:** RFC 0278 (slice S8, plan Phase 3.3).
**Builds on:** RFC 0268 phase 3 (the plan file, `run.sh` + `vm-run.ps1`, `talend verify`), RFC 0281 (`etl-verify`,
`talend gen-inputs`, the mutation check), RFC 0282 (the Docker sandbox for Kettle: internal network, hardening,
`run.py`, `--catalog`, the shared verify harness), RFC 0283 (oVirt DWH translated: 339 of 390 components).
**Code:** `ekos-lakehouse` only: `scripts/talend-sandbox/` (the Linux runner and its build step), `docker/verify/`,
`lakehouse-ext` (`talend plan-verify`, `talend build-inventory`), `tools/corpus-eval` (nothing, unless a run finds
a translator defect). No EKOS code.

## Problem

`talend verify` compares the dbt models with what the Talend jobs really wrote. Today the jobs run only in the
Windows VM (`win11`, libvirt, snapshot `ekos-sandbox-clean`). That has three costs:

1. **It runs on one machine.** It needs the owner's VM, its snapshot and an SSH key. CI, a second developer
   or a customer's Linux host cannot run it. Every run boots, reverts and shuts down Windows.
2. **Only one project has ever run.** Fixture B ships the jars its Studio built (`poms/jobs/*/target/*.jar`).
   No other project has a runnable job in the VM, because a job has to be built first, and Talend Open Studio 8.0.1
   has no command-line builder (RFC 0268: `org.talend.commandline` ships only with the commercial Studio).
3. **The plan's second Talend project, oVirt DWH, has never run.** S7 translated 87 % of it, and RFC 0283 promised
   a live check that was deferred to this slice.

What a Talend job needs to run is plain Java: the job's classes, the `routines` package, and the libraries its
`pom.xml` (or `classpath.jar` manifest) names. The Studio is needed only to **generate** the Java from the `.item`
files. Some projects ship that Java already. The corpus, measured on 8 December 2026 (job `.item` files vs what
each project ships):

| Project | Jobs | Built jars | Generated Java |
|---|---:|---:|---:|
| fixture B (`ALIMENTATION_DATA_WAREHOUSE`) | 14 | 12 | 14 (`poms/jobs/*/src`) |
| oVirt DWH | 16 | 0 | 16 (`etl_export/src/main/java`, built by the project's own `ant` + `javac`) |
| AODN harvesters | 258 | 6 (Studio «Build Job» exports, `*_run.sh`) | 3 |
| Société Orion | 17 | 5 | 5 |
| EEA Rancher parity | 1 | 1 | 1 |
| the other 11 projects (C, D, E, Packt, World Bank, …) | 473 | 0 | 0 |

So a Linux runner can run about 45 jobs today with no Studio at all: the jars a project ships, the Java a project
ships compiled with `javac`, and Studio «Build Job» zips, which a customer can always produce. The other 473 jobs
need the Studio's code generator, and that is Decision 1.

## Design

### 1. Three kinds of input, one run directory

`scripts/talend-sandbox/build.py <project-root> <plan.json> <out>` turns a project into a **run payload**: the
layout `vm-run.ps1` already reads (`jobs/*.jar`, `lib/*.jar`, `project/…`, `plan.json`, `origins.json`). It takes
each job in the plan from the first source that has it:

1. **Built jars:** `poms/jobs/**/target/<job>_<ver>.jar` (Studio 7–8 Maven layout), or a «Build Job» export
   (`<job>/<job>_<ver>.jar` beside `<job>_run.sh`, `lib/`), given as a directory or a zip. This is what `run.sh`
   does today, moved to Python and made to accept the export layout.
2. **Generated Java, compiled here:** a job's `src/main/java/<package>/<job>_<ver>/*.java` (Studio Maven layout) or
   a project-specific source root the plan names (`"sources": "etl_export/src/main/java"` for oVirt). Compiled with
   `javac --release <n>` in the JDK container, **no network**, the classpath built from the libraries below, the
   `routines` package compiled first. The context `.properties` files under `src/main/resources` are copied into
   the jar, as the Studio does.
3. **Neither:** the job is listed in the manifest as `not built` with the reason (`only .item files: needs the
   Studio's code generator`), and every model that compares a table it writes is `not verified` with that reason.

A job's classes compiled from source when the project also ships its jar: the shipped jar wins, and `--rebuild`
compiles anyway (the test in §6 compares the two).

**Libraries.** Each library jar comes from the first place that has it, by file name and SHA-256, and is recorded
in `origins.json` with where it came from:

1. the project itself (`temp/lib`, `lib/`, a «Build Job» export's `lib/`);
2. the Talend Studio the owner supplies (`EKOS_TALEND_STUDIO`: `plugins/*/lib`, `configuration/.m2/repository`),
   as `studio_libs` already does for fixture B's calendar job;
3. a pinned list in `docker/verify/talend-libs.lock` (Maven Central coordinates + SHA-256), fetched once into a
   local cache by `docker/verify/fetch-talend-libs.sh`, never inside a run. oVirt needs PostgreSQL's driver,
   dom4j, commons-collections and Jackson this way (its `dwh-classpath.sh` takes them from the OS).

A library nobody has stops the build by name. Nothing is downloaded during a build or a run.

### 2. The Linux run (`scripts/talend-sandbox/run.py`)

`run.py <payload> <out>` does what `vm-run.ps1` does, in Docker, and writes the **same** `out/` (`manifest.json`,
`dumps/<step>/<schema>.<table>.csv`, `logs/`, `origins.json`), so `talend verify` reads a Linux run and a VM run
alike:

- **Containers:** `eclipse-temurin:17-jdk` (the image S7's Java-vs-Trino test pulled) for the build and the jobs;
  `postgres:16` for the job's database. One Docker network with `internal: true`, nothing published except the
  database on `127.0.0.1` for the dumps. The project and payload mounted read-only, one writable work volume;
  `cap_drop: ALL`, `no-new-privileges`, memory and PID limits, a wall-clock limit per job. Containers and network
  are removed after each run, on failure too (RFC 0282's hardening, reused).
- **Steps:** create the database, run the plan's `sql`, set the plan's `context_rows`, place the inputs, dump
  (`r1_00_setup`), then for each run and each job: `java <jvm options> -cp <job jar>:lib/* <package>.<job>_<ver>.<Job>
  --context=<ctx> [--context_param k=v …]`, dump after each job. Run 2 replaces the inputs with the plan's edits,
  as today.
- **The plan file is unchanged**, with three optional keys, each copied into the manifest with its reason:
  - `context_params`: values passed with `--context_param` (oVirt's JDBC URLs, pointed at the sandbox database);
  - `timezone`: the JVM's `user.timezone` (the VM ran in the VM's local zone; the manifest now records it);
  - `sources` (oVirt): a project-specific Java source root, as in §1.
- **Windows paths.** Fixture B's jobs read `C:/PROJET_TALEND/ICOMMERCE/<day>` and `C:/Users/pc/Downloads`. On Linux,
  Java resolves `C:/…` as a **relative** path, so the runner places each input under the job's working directory at
  that same text (`work/C:/PROJET_TALEND/…`). No job is changed. The manifest records each such placement. A job
  that writes a path into a table writes the Linux form, and `talend verify` already cuts a file name at either
  separator (RFC 0268).

**The VM stays.** `run.sh` keeps its VM path behind `--vm` for a job that needs Windows (a Windows-only library,
an Access file, a `tSystem` call). The VM path takes the payload that `build.py` writes, so both runners run the
same jars.

### 3. oVirt DWH: the second project

oVirt's ETL reads the engine database (`engine`) through the `dwh_*` views that `ovirt-engine` defines in its own
repository. It writes the history database (`ovirt_engine_history`), whose schema is in this repository
(`packaging/dbscripts/create_tables.sql`, functions, views, the `insert_*` seeds).

- **History database:** created from the repository's own scripts, in the order its setup runs them.
- **Engine database:** only the relations the ETL reads, created as **tables** with the columns the jobs' queries
  name, the union over every query that reads one (RFC 0282's rule). Their rows are **generated** by
  `lakehouse talend gen-inputs --catalog` from the jobs' IR. This is the plan's `data: generated`, said in the
  report. Defining the real views would need the `ovirt-engine` repository's schema and upgrade scripts and the
  engine's own tables. That is out of scope, and recorded (Decision 2).
- **Entries:** `HistoryETL` is a daemon. It loops until a termination file appears. The plan runs its child jobs
  once each, in the order `HistoryETL` calls them (`MinimalVersionCheck`, `ConfigurationSync`, `StatisticsSync`,
  `SampleRunJobs`, `AggregationToHourly`, `AggregationToDaily`, …). `talend plan-verify` proposes that order from the
  `tRunJob` calls, never runs it.
- **Run 2:** a second sample period: the generated engine rows get new timestamps and changed statistics, so the
  aggregation jobs see a second hour and day.
- **Compared:** every enabled gold model that writes a table of `ovirt_engine_history`, after each run.

### 4. Two helper commands (printed, never run)

- `lakehouse talend build-inventory <project>`: per job, which input kind §1 would use, and why not the others. It
  is the table above, per job, and it goes in the devlog.
- `lakehouse talend plan-verify <project>`: a starting plan file. It lists the root jobs (those no `tRunJob`
  calls), and in `tRunJob` order the children of a daemon root. It adds the database each `tDB*Connection` names,
  the context variables a job reads with their defaults, and the input paths the file components name. A person
  edits it. RFC 0282's `pentaho plan-verify` is the model.

### 5. The Studio's code generator (Decision 1, proposed as a time-boxed spike)

Talend Open Studio 8.0.1 is an Eclipse RCP application. Its code generator (`org.talend.designer.codegen`,
`ProcessorUtilities.generateCode`) runs inside the Studio, which has no command-line builder. A small Eclipse
application can be dropped into a **copy** of the owner's Studio (`dropins/`), started with
`-application ekos.talend.codegen -nosplash -data <workspace>`, and asked to import a project and write each job's
Java. It runs in Docker, with no network and Xvfb if the workbench needs a display. If it works, every corpus
project becomes buildable through §1's second path.

This is research: the Studio's repository login, its Maven setup and its component loading may not run without the
workbench. The RFC proposes **one day** on it in this slice, and the exit does not depend on it. If it does not
work, the reason goes in the RFC, and the fallback stays: a customer's own «Build Job» zips (§1.1).

### Not in this slice

- Any translator change, except a defect a run finds that is small enough to fix with its own test. A larger one
  goes to the TODO.
- The verify report in the ledger (`VerificationRun`, S11).
- Fixtures C, D and E. They ship no build, C and D write only files (no model to compare), and E needs Snowflake.
  If the spike in §5 works, C and D are built and run, and their file outputs are listed as not compared.
- A Windows runner in Docker.

## Tests first

1. **Payload:** `build.py` on fixture B gives the same `jobs/` and `lib/` files (by SHA-256) as `run.sh` does today,
   plus `origins.json`. A «Build Job» zip from AODN gives its jar and `lib/`. A job with only `.item` files is
   `not built` with its reason.
2. **Compiled equals shipped:** fixture B's ten plan jobs compiled from `poms/jobs/*/src` with `--rebuild`, run on
   Linux. Every table dump is equal to the dumps of the run with the shipped jars.
3. **Linux equals VM:** fixture B on Linux, runs 1 and 2. Every table dump is equal to the saved VM run
   (`.local/talend-sandbox/runs/b-20261122-1804`), except the columns the run's clock writes. Those are listed by
   name, and are the same columns `talend verify` already leaves out. `talend verify` on the Linux run gives the
   same report as on the VM run (3 equal, the 2 run-2 differences with the jobs' error lines, control passed).
4. **Generated inputs:** fixture B's generated-input run (`b-gen-20261208d`, RFC 0281) repeated on Linux gives the
   same verify report.
5. **Sandbox:** a Java job that opens a socket to the internet, and one that writes outside the work volume, both
   fail inside the container (gated on Docker, as in RFC 0282).
6. **Windows paths:** a job reading `C:/x/in.csv` finds the input the runner placed; the manifest lists the
   placement.
7. **oVirt build:** the 16 jobs compile from `etl_export` with the locked libraries, offline (gated on the corpus).
8. **Plan proposal:** on oVirt, `plan-verify` proposes `HistoryETL`'s children in its `tRunJob` order and the two
   databases. On fixture B, it proposes the ten jobs of today's plan, in the order `jChargeODS` and `jChargeDWH` call them, with
   `jGenerateCalendar`, which nothing calls.

## Exit

- Both repos green (test, clippy, fmt). Corpus-eval rerun and compared only if a translator fix was made.
- **Fixture B verifies without the VM:** one command (`build.py` then `run.py`, then `talend verify`). The same
  report as the VM run, for own and generated inputs, runs 1 and 2.
- **oVirt DWH runs on Linux on generated data.** For every enabled gold model that writes a history table, the
  result is one of: `equal`; `differs`, with the difference explained in the devlog (a translator defect fixed, a
  Talend semantics question, or a defect of the original); or `not verified`, with a named reason. The control
  passes, and the mutation score is reported per model.
- The build inventory for the 16 corpus projects is in the devlog. The spike's result is in this RFC: built, or the
  reason it did not.
- `docs/talend-verify.md` (or its section in the lakehouse docs) describes the Linux path first and the VM as the
  fallback.
- Devlog with the numbers; commits pushed to main.

## Result (2026-12-09, devlog_382; lakehouse devlog_39)

**Fixture B verifies without the VM.** `run.py` runs the ten plan jobs twice (runs 1 and 2) on Linux in
about 20 seconds of job time. Against the saved VM run (`b-20261122-1804`) all **252 table dumps over 21
steps are equal**, with only the two clock columns (`DT_INSERTION`, `DT_REJET`) left out and paths read in
one form (the Linux `/work/C:/…` as the VM's `C:\…`, each run's own day as `{run_day}`). `talend verify` gives
the same report as on the VM run: 3 equal, 12 not verified, control passed, 8 of 11 mutants killed, the same
run-2 differences with the jobs' errors. The generated-input run (`b-gen-20261208d`) repeated on Linux gives
132 of 132 equal dumps and a byte-identical report.

| Test | Result |
|---|---|
| 1 Payload | `build.py` takes each job from a built jar, compiled classes or generated Java; a job of `.item` files only is `not built` with why; `run.sh` (VM) now builds its payload with it |
| 2 Compiled = shipped | fixture B compiled from `poms/jobs/*/src` (`--rebuild`, 5 s, no network): 252 of 252 dumps equal |
| 3 Linux = VM | 252 of 252; verify report identical |
| 4 Generated inputs | 132 of 132; verify report identical |
| 5 Sandbox | a Java job cannot reach the internet, write `/payload` or `/etc`; reaches only its own database |
| 6 Windows paths | `C:/x` placed under the working directory; the manifest has the path the job saw |
| 7 oVirt build | the 16 jobs compile from `etl_export` (release 11) with the project's two library sources |
| 8 Plan proposal | fixture B: the ten jobs in `jChargeODS` / `jChargeDWH` order plus the calendar; oVirt: the four loop passes and the two checks, with each one's child jobs (`calls`) |

**The code generator (Decision 1): it works.** A 60-line Eclipse application
(`docker/verify/talend-codegen`, `ekos.talend.codegen.generate`) logs on to a copy of the project inside the
owner's Talend Open Studio 8.0.1, headless in Docker with no network, and calls the Studio's own
`ProcessorUtilities.generateCode` for every job, as Talend's own `CodeGenInit` application initialises the
generator. `codegen.py` wraps it. Fixture B from its `.item` files alone: **14 of 14 jobs generated, and the
run built from that Java equals the VM run in all 252 dumps.** What it took:

- the Studio's configuration and its code-generator plug-in (it writes its JET stubs there) as copies; the
  install stays read-only; a JDK (17), because the Studio's debug plug-in needs `com.sun.jdi`;
- a first start that only sets up the configuration (the Studio copies its Maven repository into it,
  replacing what is there), then the libraries placed, then generation;
- the libraries the Studio checks for before generating and would download: mapped in `codegen-libs.json`
  to pinned files of `talend-libs.lock` (Maven Central, SHA-256 checked). Talend's `trove.jar` is byte-identical
  to `trove 1.0.2`; Central has no PostgreSQL `8.4-703` driver, so `8.4-702` stands in — the generator only
  checks that a library is there and compiles none into the Java it writes.

On oVirt the generator writes 15 of 16 jobs (`HistoryETL` names a library its own index does not map). On
fixtures C and D, projects written by the commercial Studio 8.0.1 with 2023–2025 patches, the 2021 Open Studio
generates **12 of 50 jobs** (D's `DB_SQL` 5 of 5, `SSS_SOURCE` 7 of 18; none of C's 24). Of the other 38: 21 end
in "Job compile errors" (components newer than this Studio), 15 need libraries the Studio would download (AWS
SDK, MySQL and MariaDB drivers, not mapped), 2 stop on the project's own `Numeric` routine, which this Studio
does not compile. Running C and D was not done: they write only
files, which no model stands for.

**oVirt DWH runs on Linux (Decision 2).** One pass of `HistoryETL` — `MinimalVersionCheck`, then the sample,
hourly and daily loop bodies, with the eight jobs they call — runs to its end on generated data:

- the history database from the project's own 78 scripts, in `dbfunc-common.sh`'s order (0 errors);
- 36 engine relations created by `gen-inputs --create-in engine` with the columns the jobs' queries read and
  write (an `sqlparser` walk), 5 of them with generated rows; ids typed `uuid` where the history tables say so;
- the engine's state the jobs read by name (a heartbeat, the minimal ETL version, the DWH's identity) and the
  history timekeeping moved back so a pass aggregates: two seed files beside the plan, each row with the
  query that reads it;
- `closing_sleep`: each time-keeping job ends in a post-job sleep until the next period; the runner stops it
  only after the JVM's thread dump shows its main thread sleeping in that component.

`ConfigurationSync` writes four history tables (24–44 rows each). **No enabled gold model is compared yet**;
each of the nine has its reason:

| Models | Not verified because |
|---|---|
| 5 (`datacenter_configuration`, `storage_domain_configuration`, `vm_disk_configuration`, `users_details_history`, `history_configuration`) | the job writes the table from a second output too (the entity-closing rows, the other time-keeping jobs), which the translation disables as "two writers"; the run's table holds that writer's rows. `users_details_history` also loads an incremental window (`update_date` after the last sync) where the model's first build loads every row |
| 3 (`datacenter_storage_domain_map`, `tag_relations_history`, `cluster_configuration`) | the model's lookup SQL does not build on Trino: an ambiguous column in a `tMap` lookup (a translator defect, TODO) |
| 1 (`dwh_history_timekeeping`) | its source model does not build (the same lookup defect upstream) |

Run 2 (a second sample period) was not made: with nothing comparable after run 1 it would prove nothing.

**Found by running, and fixed** (each with a test):

1. The generator wrote a 2 GB value: Talend writes `Integer.MAX_VALUE` as a column's length for "no limit",
   and the "value at the declared length" trap took it literally (`MAX_DECLARED_LENGTH`, 65 535).
2. A generated null in a column the job declares not nullable, or copies into a non-nullable Java primitive
   (`id_Short`), kills the job unboxing it; the source cannot hold one. The generator now skips that trap
   there (`GenOptions::not_null`, database inputs only; file inputs keep every trap).
3. A date context variable stored as `pattern;value` (`yyyy-MM-dd HH:mm:ss;2000-01-01 00:00:00`) was pasted
   as text into `date_add`; it is now the timestamp after the `;`.
4. A `tMap` output column with no expression was an untyped `NULL`, which Trino cannot store; it is now a null
   of the column's declared type.
5. The comparer read `timestamptz` printed in a UTC session (`…10:30:00+00`) as different from the naive
   timestamp; a zero offset is now ignored, any other kept.
6. A model whose table another, disabled, writer also writes is `not verified` with that writer named, not
   `differs`. Fixture B's report and the three S6 Pentaho reports are byte-identical with this rule.

**Also learned:** the VM ran on Pacific time — never recorded; a rejected line holds a `java.util.Date`
printed as `PST`. The plan now states `timezone`. The VM's PowerShell read the jobs' UTF-8 error output as
the Windows code page (`DÃ©tail`); the Linux run shows `Détail`.

## Decisions (2026-12-09, owner)

1. **The Studio's code generator:** a one-day spike in this slice (§5); the exit does not depend on it.
2. **oVirt's engine side:** tables with generated rows for the relations the ETL reads; the history database from
   oVirt's own scripts.
3. **Images:** `eclipse-temurin:17-jdk` and `postgres:16`, both already on this machine; nothing new is pulled.
