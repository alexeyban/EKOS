# Devlog 402 — coverage counts a lakehouse pipeline's dbt models and SQL steps; `[docs.twin]` alone

**Date:** 2026-12-14
**PRs:** direct to main
**Branch:** main

---

## Summary
Two follow-ups from the Pagila data-project demo (devlog_397). `ekos coverage` reported
`ZERO dbt` for a pipeline whose 24 dbt files compiled into 57 objects, and counted 77 SQL
transformation steps as nothing. `ekos docs twin` / `lakehouse docs twin` wrote an empty
`[docs]` header above `[docs.twin]`. Both fixed. The 13.6 MB `SequenceDiagrams.md` follow-up was
already done by RFC 0298 (a14ca41f: 30 sequences drawn, the rest counted); TODO ticked.

---

## Coverage

### Problem / motivation
Pagila demo, before: `SQL 57 files, 31 objects, 19 edges`, `dbt 24 files, 0 objects — ZERO`,
253 unattributed objects. After: `SQL 90 / 6 ok`, `dbt 57 / 19 ok`, 135 unattributed (the live
catalog and git, which have no coverage row), no finding.

### Causes
| Cause | Fix |
|---|---|
| The dbt analyzer writes evidence paths relative to the dbt project (`models/silver/x.sql`, `models/bronze_sources.yml`); the classifier knows the dbt root only as a workspace path (`pipeline/dbt/`), so models read as plain SQL and YAML as nothing | `coverage.rs::evidence_kinds`: an object stamped `dbt_project` counts as dbt for evidence at its own `source_path` or in a YAML file; an edge whose `from` is such an object, likewise |
| A transformation step cites `file.sql#<statement>`, which matched no kind | `Classifier::classify` drops the `#…` part first |

### Decisions
- The dbt analyzer's paths were left as they are: they key evidence already in ledgers, and other
  readers use them. Coverage reads the analyzer's own stamp instead of guessing a root.
- Other evidence of a dbt object is still classified normally, so a table fused from hand-written
  DDL and a dbt model keeps counting in both rows.

---

## `[docs.twin]`
`docs_twin::with_twin` inserted a new `docs` as an explicit table; it is now implicit, so a file
without `[docs]` gets `[docs.twin]` alone (test pins the exact text).

---

## Knowledge Captured
- `toml_edit`: `or_insert(Item::Table(Table::new()))` for a parent table that only exists to hold
  a sub-table writes an empty `[parent]` header; `Table::set_implicit(true)` avoids it.
- Coverage's evidence `source` is whatever the analyzer chose; it is not always
  workspace-relative. dbt is project-relative; transformation steps add `#n`.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/cli/src/coverage.rs` | `evidence_kinds`, `dbt_path`; test `dbt_objects_count_as_dbt_whatever_their_paths_are_relative_to` |
| `ekos/crates/cli/src/detect.rs` | `classify` ignores `#…`; test line |
| `ekos/crates/cli/src/commands/docs_twin.rs` | implicit `[docs]`; test |
| `TODO.md`, `CLAUDE.md` | follow-ups ticked; latest devlog number |
