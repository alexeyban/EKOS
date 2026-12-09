# Devlog 382 — RFC 0284: the Talend Linux runner (S8)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Slice S8 of the Talend/Pentaho completion plan (RFC 0278). Talend jobs now build and run on Linux, in
Docker, and fixture B verifies without the Windows VM: all 252 table dumps of runs 1 and 2 equal the saved VM
run, and `talend verify` gives the same report. The time-boxed spike on the Studio's code generator worked:
a small Eclipse application runs Talend Open Studio's own generator headless, and fixture B built from its
`.item` files alone writes the same 252 dumps. oVirt DWH runs one pass of its history ETL on generated data,
but none of its nine enabled gold models is comparable yet, each for a named reason. All the code is in
ekos-lakehouse (devlog_39); EKOS carries the RFC and the docs.

---

## RFC 0284 — Talend Linux runner

### Problem / motivation

`talend verify` ran the jobs only in the owner's libvirt VM, so only one project (fixture B, which ships its
Studio-built jars) had ever run, and nothing could run it in CI or on a customer's Linux host. Talend Open
Studio 8.0.1 has no command-line builder.

### What was built (ekos-lakehouse)

| Component | What it does |
|---|---|
| `scripts/talend-sandbox/build.py` | a run payload per plan: built jar → compiled classes → the Studio's generated Java compiled with `javac` offline; libraries from the project, the Studio, or `talend-libs.lock` |
| `scripts/talend-sandbox/run.py` | the Linux runner: each job in `eclipse-temurin:17-jdk` inside a throwaway `postgres:16`'s network namespace, no route out; same `out/` as the VM runner |
| `scripts/talend-sandbox/codegen.py` + `docker/verify/talend-codegen` | the Studio's code generator, headless |
| `scripts/talend-sandbox/compare_runs.py` | two runs compared table by table |
| `lakehouse talend build-inventory`, `plan-verify` | per job how it can be built; a starting plan in `tRunJob` order |
| `talend gen-inputs --catalog --create-in` | rows for database sources, DDL for relations no script defines |
| `talend verify` | synthetic source plan, sources landed from the setup dump |

### Numbers

- Fixture B on Linux vs the VM: **252/252 dumps equal**; verify report identical (3 equal, 12 not verified,
  control passed, 8/11 mutants killed). Generated inputs: 132/132, report byte-identical.
- Compiled from the shipped generated Java: 252/252. Generated from `.item` files by the Studio headless:
  14/14 jobs, 252/252.
- oVirt: 16/16 jobs compile from `etl_export`; one `HistoryETL` pass (4 entries, 8 child jobs) ends with exit 0;
  9 enabled gold models not verified (5 two-writer tables, 3 ambiguous lookup SQL, 1 upstream).
- Code generator on C and D (commercial Studio 8.0.1, 2023–2025 patches): 12 of 50 jobs (21 compile errors, 15 unmapped libraries, 2 the project's `Numeric` routine).
- Corpus scoreboard: totals unchanged (Talend 2 368 / 3 521), no regression; oVirt 87 silver models enabled (86).

### Decisions

- Owner (2026-12-09): a one-day spike on the code generator in this slice; oVirt's engine side as generated
  tables, not ovirt-engine's real schema.
- A job's `localhost:5432` is the sandbox database by sharing its network namespace, so no context changes.
- A table written by a second, disabled output is *not verified* (shared harness rule), not *differs*: the
  run's table holds that writer's rows.

---

## Knowledge Captured

- **The Windows VM ran on Pacific time**, never recorded: a rejected line holds a `java.util.Date` printed
  as `PST`. A Talend job's output can depend on the JVM's time zone; a plan states `timezone`.
- **On Linux `C:/x` is a relative path**: a Windows job finds its inputs if they sit at that text under the
  working directory; `getAbsolutePath()` then writes `/work/C:/x/...` into tables.
- **Talend Open Studio's generator runs headless.** Recipe from its own `CodeGenInit` application:
  `CommonsPlugin.setHeadless(true)`, a `RepositoryContext` with a user, the `local` repository factory,
  `initialize`, `logOnProject`, `ProcessorUtilities.generateCode(item, context, false, false)`. It needs a JDK
  (the debug plug-in loads `com.sun.jdi`), a writable configuration copy and a writable copy of
  `org.talend.designer.codegen_*` (it writes JET stubs into its own plug-in), and an Eclipse project
  registered for the copied project folder (`IProject.create/open`) or `readProject` returns nothing.
- **The library check before generation** wants every library a job's components name in the Studio's
  Maven store. The first start copies the Studio's repository into the configuration, replacing what is
  there; a jar's coordinates may appear in `MavenUriIndex.xml` only after a logged-on run (JBoss Marshalling),
  so `codegen-libs.json` can state them. Talend's `trove.jar` is Central's `trove 1.0.2` byte for byte.
- **Talend writes `length="2147483647"` for "no limit"**: a generator writing a value at the declared length
  produced a 2 GB CSV.
- **oVirt's time-keeping jobs end in `Thread.sleep` until the next period** (post-job `tJava_1` / `tJava_4`):
  a one-pass run must stop them; the runner checks the JVM's thread dump (`jcmd 1 Thread.print`) first.
- **oVirt's history database** builds from its own scripts only in `dbfunc-common.sh`'s order (in ovirt-engine):
  pre-upgrade scripts and the seed data before the upgrades, else `update_enum_translator` is missing.
- A `TaskStop` of a backgrounded shell does not reach `run.py`'s SIGTERM handler: its containers stay; remove
  `ekos-talend-*` by hand.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0284-talend-linux-runner.md` | new RFC, accepted, with result |
| `TODO.md` | S8 done, follow-ups |
| `CLAUDE.md` | highest RFC 0284 |
| `docs/generated/ekos-self-documentation.html` | the Linux runner and the code generator |
| `devlogs/devlog_382.md` | this file |
