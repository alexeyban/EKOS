# Devlog 372 — Text-to-SQL follow-ups: live conventions, a MySQL reference, reference topics

**Date:** 2026-12-05
**PRs:** none (pushed to main after local gates)
**Branch:** main

---

## Summary

RFC 0277 closes the three open items RFC 0275 and RFC 0276 left in `TODO.md`. None needed a model
call; spend was $0.
- **Live conventions.** The data conventions that gained 2–4 points on BIRD were built only by the
  bench's `prepare`. `ekos profile run` now reads them from a project's live databases, and
  `ekos sql generate` shows them.
- **MySQL reference.** MySQL now has a sourced dialect reference, so `L015` covers it.
- **Reference topics.** `ekos_sql_check` returns reference entries by topic.

---

## RFC 0277 Part 1 — conventions on live databases

### What was built

| Component | What it does |
|---|---|
| `observation-sdk::conventions` | Pure SQL per `Flavor`, with parsers: one counts query per table (rows; per text column non-null, distinct, empty, spaces, longest), a per-column format count over distinct values, a placeholder `GROUP BY` limited to texts that carry nothing, and a grain query for short code columns |
| `sqlgen::conventions::classify_format_counts` | `classify_format`'s rule over counts; no exceptions listed |
| `sqlgen::MeasuredTable`, `Schema::add_measured`, `Schema::add_repeated_group_notes` | The measured stats onto the live tables of their database; numbered column groups as table notes |
| `ekos profile run` signal `conventions` | `Measure::conventions` → `<state>/profile/conventions.json`; on by default only for `p2` databases; a database not read keeps its last tables |
| `sql_check::schema_for` | Reads the file and adds the notes, for `sql generate`, `sql check` and `ekos_sql_generate` |

### Implementation details worth remembering

- **Patterns are written without backslashes** (`[.]`, not `\.`). ClickHouse string literals treat
  a backslash as an escape, and PostgreSQL, Oracle and DuckDB do not, so one text now serves all
  four.
- **RE2's `[[:alnum:]]` is ASCII only, while PostgreSQL's follows the locale.** The placeholder
  query also requires `^[ -~]+$`, so `'é'` is never a candidate on any engine. The Rust side
  checks every candidate with `is_placeholder` again.
- **Blank counts per engine:**
  - Oracle stores `''` as NULL. Its empty count is the literal 0, and a text of spaces is
    `x IS NOT NULL AND TRIM(x) IS NULL`.
  - SQL Server and Informix pad with spaces when they compare, so `'  ' = ''` is true. Their blank
    counts are left out rather than reported wrong.
- **Text expressions per engine.** PostgreSQL `uuid` / `name`, ClickHouse `Enum8` / `UUID` and
  DuckDB `UUID` are in the text family, so each column goes through `::text`, `toString()` or
  `CAST(… AS VARCHAR)` before `TRIM`.
- **A grain query counts every other column.** A LOB or JSON column is counted through
  `CASE WHEN … IS NOT NULL` (Oracle refuses `COUNT(clob)`).
- **Checked on four engines.** Each engine's SQL was run on one fixture table holding a time, `'-'`,
  `'n/a'`, `''`, a text of spaces, `'é'`, and `'D'` / `'S'` rows that do and do not fill a column:
  - PostgreSQL 16 (BIRD testbed);
  - DuckDB CLI;
  - ClickHouse 24.8;
  - Oracle XE 21 (CLOB included).

  All four returned the same counts, except Oracle's `''`, which is NULL there.
- **End to end on BIRD in PostgreSQL** (`california_schools`, `formula_1`, a temporary read-only
  role, then dropped). It found what the bench's `prepare` finds on SQLite:
  - `satscores.rtype`'s `'D'` rows never fill `sname`;
  - `q1`–`q3`, `laptimes.time` and `fastestlaptime` hold times as text;
  - `positiontext` holds integers as text.

  16 tables in 3 s.

### Decisions

- **A separate file, not `current.json`.** `DataSignals` feeds semantics folding, and its fields
  are signed for review. Conventions are for SQL generation only.
- **Twins are not read live.** They would need value sets from two tables. `ekos relationships
  discover` already compares salted signatures for joins.
- **The bench is untouched.** It builds its own schema from its own profile, so no cell's hash or
  prompt moves.

---

## RFC 0277 Part 2 — MySQL 8.4 reference

- **No function catalogue.** MySQL has no `pg_proc` for built-ins. The list comes from the server's
  own help tables (`mysql.help_topic`, the function, comparison and cast categories). Names like
  `IF FUNCTION` and `JSON_MERGE_PATCH()` are cut to the identifier, giving 399 names.
- **The version is 8.4, not the 8.0 the TODO said.** The BIRD MySQL suite runs 8.4.13, the current
  LTS, and it is what the live test checks against.
- **The entries.** 18 entries plus the six RFC 0276 shapes, in our own words, each with a
  `dev.mysql.com/doc/refman/8.4/en/` URL. MySQL has no `WITH TIES` or `FULL OUTER JOIN`, so those
  shapes use `RANK()` and a `UNION` of two one-sided joins. The examples use `UNION ALL SELECT`
  derived tables, not `VALUES`.
- **The live test passed** on the local 8.4.13 server: the list matches, and every example runs.

---

## RFC 0277 Part 3 — `ekos_sql_check` `topics`

`topics` (a list, or `"all"`) adds `reference`:
- the engine and its version;
- the matching entries;
- the topics that exist, and the unknown ones asked for.

A dialect without a reference answers with a note. Without `topics` the answer is unchanged.

---

## Knowledge Captured

- **MySQL's built-in functions are listed only in its help tables.** `information_schema.ROUTINES`
  holds stored routines, not built-ins. `mysql.help_topic` is filled in the official Docker image.
- **Rows per value fires on person-name columns** (`admfname1` ≈ 5.0 rows per value). This is the
  bench's rule unchanged. On a real estate it says something true, but rarely useful: watch it
  when live notes are read.
- **A temporary role for a live run.** `ekos profile run` refuses a writable role. The BIRD PG
  testbed has only `postgres` and `bird_reader`. Create a scratch `LOGIN` role with
  `CONNECT`/`USAGE`/`SELECT` grants, and revoke and drop it afterwards.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0277-sql-knowledge-follow-ups.md` | new RFC |
| `ekos/crates/observation-sdk/src/{conventions,lib}.rs` | conventions SQL per engine |
| `ekos/crates/sqlgen/src/{conventions,schema,lib}.rs` | `FormatCounts`, `classify_format_counts`, `MeasuredTable`, `add_measured`, repeated-group notes |
| `ekos/crates/cli/src/commands/{profile,sql_check,mcp}.rs`, `cli/src/app.rs` | signal `conventions`, `conventions.json`, schema wiring, `topics` |
| `ekos/plugins/sql-dialect-mysql/{src/reference.rs,src/lib.rs,reference/functions-8.4.txt,tests/reference.rs,Cargo.toml}` | MySQL reference |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | docs |
