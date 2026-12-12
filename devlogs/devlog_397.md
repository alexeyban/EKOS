# Devlog 397 — The data-project docs on a real lakehouse project: Pagila demo, four EKOS fixes

**Date:** 2026-12-12
**PRs:** none (pushed to main: 1599591e, 964c204a, 3b24edb8, 6f2bc122, and this docs commit)
**Branch:** main

---

## Summary

The user asked for the EKOS documentation feature (RFC 0292–0297) to be demonstrated on an EKOS
Lakehouse data project. The demo runs everything for real on Pagila: the stack, a read-only source
role, plan and generate, two gold marts from written descriptions, two Dagster runs, the compiled
ledger with the live PostgreSQL catalog, collected run evidence, then `lakehouse docs generate`
and every kind of `docs check` finding. It lives in ekos-lakehouse `docs/demos/data-project/`
(ekos-lakehouse devlog_54).

The demo found four EKOS bugs, all fixed and pushed before the pack was generated:
- the PostgreSQL 18 catalog;
- a revert left the in-between state in the compiled model;
- bronze tables were documented as source tables;
- extension internals were documented as source logic.

---

## Fix 1 — PostgreSQL 18's NOT NULL rows (1599591e)

### Problem / motivation
`ekos build` failed on any PostgreSQL 18 database in `[[databases]]` with
`unknown pg_constraint.contype "n"`. PostgreSQL 18 records every NOT NULL as a `pg_constraint` row
as well as in `pg_attribute.attnotnull`. The lakehouse sandbox runs PostgreSQL 18, so the first
`build` of the demo failed.

### What was built
`constraint_kind("n")` returns `None`, like `t` (constraint triggers): nullability is already read
per column from `attnotnull`. Any other unknown type still fails loudly.

## Fix 2 — a database back in an earlier state (964c204a)

### Problem / motivation
While showing `docs check`, I added a column to `film`, compiled, dropped it again and
recompiled. The column stayed in the compiled model and on the page. Reproduced with plain `ekos`.

### Implementation details worth remembering
- `collect_artifact_ids_for_connector` chose each target's artifact by the newest `created_at`.
- Artifacts are content-addressed. After the drop the catalog is byte-identical to the first
  read, so the build re-finds the first artifact, which still carries its first timestamp. The
  in-between read (with the column) looks newer and wins.
- The live-catalog passes now use `collect_latest_catalog_read_ids`: each database's artifacts are
  those of the newest build index (`IndexArtifact`, keyed `<observer>/<target>`, the database being
  the target's authority) that read it. A database no index names keeps the timestamp choice.
- The test asserts that the old function picks the in-between read, so it proves it reproduces
  the bug.

### Decisions
Rejected alternative: stamp a read time into every catalog artifact. Each build would then write
every object again (tens of thousands of artifacts per build on iDempiere). The build index
already records exactly what the build saw.

## Fix 3 — `[docs-estate] exclude` (3b24edb8)

### Problem / motivation
A lakehouse project observes `pipeline/`. Its bronze SQL (`CREATE TABLE iceberg.bronze_public.x
AS SELECT …`) compiles into `Table` objects named `"iceberg"."bronze_public"."x"`. The data-project
estate then documented 13 of them as *source* tables, under `source/data-model/iceberg-.-bronze/`.
The home page said 84 tables where the database has 71.

### What was built
- `DocsEstateConfig::exclude`: name patterns (`*`, case ignored, quotes dropped).
- `docs_estate::without_excluded` drops matching tables and views, plus the relationships that
  touch them.
- It runs inside `docs_estate::build`, the one place pages, twin and `docs check` read the estate
  from, so the three stay consistent.
- ekos-lakehouse adds `<target catalog>.*` by default, the catalog read from the deployed plan.

## Fix 4 — extension members (6f2bc122)

### Problem / motivation
Pagila's `public` schema holds pgvector. The source logic section had about 100 pages, nearly all
of them `halfvec_*` and `vector_*`: the catalog counted 123 routines, of which 9 are Pagila's own.

### What was built
`owned(filter, catalog, oid)` adds
`NOT EXISTS (… pg_depend … deptype = 'e')`:
- to every per-object query: relations, columns, constraints, indexes, routines, triggers, types;
- to both reconciliation counts.

Census and compiled counts still agree: 71 tables, 8 views, 9 routines, 16 triggers. The
extension itself remains one `Extension` object.

---

## Knowledge Captured

- **PostgreSQL 18 changed `pg_constraint`:** NOT NULL constraints are rows there (`contype 'n'`).
  Any catalog reader that whitelists contypes must know `n`.
- **Never pick the "current" artifact of a target by `created_at` when a source can go back to an
  earlier state.** Content addressing makes the old artifact reappear with its old timestamp.
  The build index (snapshot) is the record of what the latest build saw. Only the live catalogs use
  it so far. The other callers of `collect_artifact_ids_for_connector` still choose by timestamp:
  treasury, governance, Talend, Java, git, crypto, GitHub. Whether a revert reaches any of them was
  not checked.
- **A lakehouse project's ledger mixes source and target.** Bronze SQL compiles into tables in the
  `iceberg` catalog. Anything that treats "all tables" as the source estate needs the exclusion.
- **Extensions install members into whatever schema they were created in.**
  `pg_depend.deptype = 'e'` is the test. Pagila on the pgvector image is the reproducer.
- **The Mermaid C4 output is readable for up to about ten containers.** Above that, a table beside
  it does the work.
- **The data-project pipeline on a real but small lakehouse:**
  - `lakehouse docs generate` writes 243 files (240 pages) + 146 twin files in 1.1 s into an
    empty folder;
  - the whole demo, from no stack to documentation, takes 4 min 25 s.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/pg-live/src/catalog.rs` | `contype 'n'` skipped; `owned()` excludes extension members in every query and both counts; tests |
| `ekos/crates/cli/src/commands/recover.rs` | `collect_latest_catalog_read_ids`, `catalog_database`; live catalogs use them; test |
| `ekos/crates/compiler-core/src/config.rs` | `DocsEstateConfig::exclude` |
| `ekos/crates/cli/src/commands/docs_estate.rs` | `name_matches`, `without_excluded` in `build`; test |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | `[docs-estate] exclude`, extension members, the demo link |
| `TODO.md`, `CLAUDE.md` | demo done; follow-ups (coverage `ZERO dbt` miscount, home purpose, empty `[docs]` header) |
