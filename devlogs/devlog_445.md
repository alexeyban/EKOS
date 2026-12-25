# Devlog 445 — Phase 8, stage A: the generated models on Ballista and Sail; RFC 0327 drafted

**Date:** 2026-12-25
**PRs:** none (pushed to `main`; ekos-lakehouse `809ecfb`, `c0a627f`, `af7c28e` `51d0908`)
**Branch:** main

---

## Summary

Stage A of the Phase 8 plan (`~/Pictures/Distributed engine profile Phase 8 plan.md`) ran: Ballista and Sail as
three containers on one server, under the models EKOS Lakehouse generates for the `native` profile. Ballista built
with the native engine's functions runs all 853 models of the iDempiere demo unchanged, with rows equal to the
native build, and reconciliation V1–V3 passes on it with the planted change found. The upstream Ballista images run
848 of the 853; Sail runs none as written, because Spark SQL reads a double-quoted name as text. RFC 0327, the
`distributed` profile, is drafted from this and waits for stages B and C. Everything ran on one host: none of it
is a benchmark.

---

## The spike (ekos-lakehouse `spikes/distributed`)

### Problem / motivation

Whether a Rust cluster can be one more value of the engine setting, with the plan, the models and reconciliation
untouched. "Unchanged" was the claim under test.

### What was built

| Part | What it is |
|---|---|
| `docker-compose.ballista.yml`, `sail/` | The upstream Ballista 56.0.0 images; Sail 0.8.0 on a three-node kind cluster |
| `docker-compose.estate.yml` | The Phase 4 base on a copy of an estate the native profile had built |
| `models/` | `prepare.py` (the data files of each bronze table's snapshot), `run_models.py` (every model as one query on a cluster), `compare.py` (rows against the native build) |
| `cluster/` | Ballista 54.1.0's scheduler, executor and a client, built with `lakehouse-engine`'s functions; the client also runs V1–V3 through `ekos-migrate-validate` and commits a query's rows to Iceberg |
| `iceberg/`, `tpch/` | One Iceberg table per engine read back by the others; the 22 TPC-H queries at scale factor 10 |
| `README.md`, `FINDINGS.md` | Versions, commands, 30 numbered findings; the summary and the go or no-go |

### Results

| | Ballista, upstream images | Sail | Ballista with the engine's functions |
|---|---|---|---|
| Models as written, of 853 | 848 | 0 | 853 |
| After listed changes | 4 (two functions renamed) | 852 (names in backticks) | — |
| Fail | 1 (masking, `hmac_sha256`) | 1 (the same model) | 0 |
| Rows equal to the native build | 852 of 852 | 848; 4 differ in one column's type | 853 of 853 |
| V1–V3; planted change | not run | not run (no canonical form for Spark SQL) | 853 of 853; 468 of 468 |
| TPC-H, scale factor 10 | 22 of 22 | 22 of 22 | — |

### Decisions

- **Reference by building, not by reusing.** The comparison is against `ekos-lake build` of the same translated
  files, run in the same session, not against the silver an earlier build left in the catalog.
- **A custom build was made in stage A,** though the plan only asks for a run. Without it the answer to "unchanged"
  would have been "848 of 853 and no reconciliation", which does not say whether the five are a wall or a gap.
- **Ballista 54.1.0 for the custom build,** because `lakehouse-engine` is on DataFusion 54.2. The upstream-image
  runs stayed on 56.0.0.
- **RFC 0327 is a draft.** The plan writes the RFCs after P8.2–P8.4, which in full are stages B and C. Its
  sections 5 to 7 are proposals and section 8 lists what has to pass first. RFC 0328 (Spark SQL dialect) is not
  written: it is lane B and depends on none of this.

---

## Knowledge Captured

- **The native models are not plain DataFusion SQL.** Five of iDempiere's 853 call functions `lakehouse-engine`
  registers (`ekos_date_trunc`, `ekos_sum`, `ekos_lower`, `ekos_text`, `to_utf8`, `to_hex`, `hmac_sha256`). Any
  other engine needs them or an emitter. The masking model is the one with no stock substitute.
- **Ballista: a function has to be in the client, the scheduler and the executors.** Hooks:
  `SchedulerConfig::with_override_session_builder`, `ExecutorProcessConfig::override_function_registry`.
  `SessionContext::remote_with_state` (54.1.0) replaces the state's functions with Ballista's own list
  (`upgrade_for_ballista`), so register on the returned context.
- **Ballista option names change between releases:** task slots are `--vcores` in 56.0.0, `--concurrent-tasks` in
  54.1.0. An executor given the wrong one exits; the client then waits forever (`no alive executors` in the
  scheduler's log only).
- **A Ballista client must be on the cluster's network** (it fetches result partitions from executors by name) and
  needs the object store itself, because planning lists files on the client.
- **`lakehouse-engine::write::{replace_as, append}` take a record-batch stream,** so a Ballista query can be
  committed to Iceberg by the client with Phase 4's commit code. Reading works by registering the snapshot's data
  files (`write::live_files`) when there is no delete file.
- **Sail has no cluster mode outside Kubernetes;** kind with three nodes works, a fourth node's `kube-proxy` fails
  on the default `fs.inotify.max_user_instances`. Workers are per client session and stay for
  `SAIL_CLUSTER__WORKER_MAX_IDLE_TIME_SECS`; with a long value the third session's pods stay `Pending` and the
  query waits without an error.
- **Sail and Iceberg:** `SAIL_CATALOG__LIST='[{name=…, type="iceberg-rest", uri=…, warehouse=…}]'` works against
  Lakekeeper. It places a table at `<warehouse>/<table name>/` without the namespace; `DROP TABLE` leaves the
  files and the name cannot be created again.
- **Spark SQL reads `"x"` as text.** Every generated model fails on Sail at the first quoted name after `AS`.
- **A decimal average is cut by DataFusion and rounded by Spark** (TPC-H query 1, last digit).
- **The host's C library is newer than Debian's images:** binaries built on this machine (glibc 2.43) run in
  `ubuntu:26.04`, not in `python:3.12-slim`.
- **A stopped Compose project's volumes can be copied, not shared:** the spike runs on copies
  (`ekos-distributed-estate-*`) of `ekos-equivalence_ln-*`; `compose up` does not recreate a running container
  when only an external volume's name changed, it needs `--force-recreate`.
- **RFC numbers:** the plan's 0295–0296 were taken; the profile is RFC 0327 and the Spark dialect will be 0328.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0327-distributed-engine-profile.md` | New: the `distributed` profile, draft |
| `TODO.md` | Phase 8 section: stage A done, what stages B to D still owe |
| `CLAUDE.md` | Latest devlog, highest RFC number, RFC 0327 |
| `devlogs/devlog_445.md` | This file |
| ekos-lakehouse `spikes/distributed/` | The spike: compose files, scripts, the custom Ballista build, `README.md`, `FINDINGS.md` |
