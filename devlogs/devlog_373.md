# Devlog 373 — Live twin columns; conventions measured on BIRD in PostgreSQL and MySQL

**Date:** 2026-12-05
**PRs:** none (pushed to main after local gates)
**Branch:** main

---

## Summary

This closes the two items RFC 0277 left open. The live profile now finds twin columns, without
moving a value out of the database. On the BIRD PostgreSQL and MySQL suites the data conventions
were measured against K2 (Haiku 5.5, tune, 198 questions):
- **PostgreSQL:** +5.6 points (70.2% → 75.8%), close to SQLite's +4.6.
- **MySQL:** −1.5 points at first. The integer note told the model to write `CAST(x AS INTEGER)`,
  which MySQL refuses. With `SIGNED` the result is +1.5, with no difference shown.

The work spent $1.15 of the $2 the person approved.

---

## RFC 0277 amendment — twin columns on live databases

### What was built

| Component | What it does |
|---|---|
| `observation-sdk::conventions` | An 8th format count (distinct values starting with four digits, to skip date-like columns); `shared_values_sql`: the smaller column's distinct non-blank values `LEFT JOIN` the larger's, returning two counts (`join_use_nulls` on ClickHouse) |
| `profile.rs` `Measure::twins` | Candidates: 3–2000 distinct, not unique, not a key name, not mostly dates. Each gets an RFC 0252 salted MinHash signature; pairs in different tables of one schema that pass `twin_names` and have estimated containment ≥ 0.5 are checked exactly (≤ 40 per database). A share ≥ `TWIN_SHARE` (0.8) marks both columns. At most 3 twins per column |
| `run()` | Reads the project salt (`relationships::salt`) only when a database wants conventions |

### Decisions

- **Same schema only.** The first live run paired `frpm."Low Grade"` with
  `formula_1.driverstandings.positiontext`: small integers in two unrelated BIRD databases. A note
  names the other table without its schema, so a cross-schema twin could not be used anyway.
- **Signatures first, then an exact count.** A signature alone over-reports on small domains. The
  exact count returns two numbers and no values.
- **Result:** on `california_schools` the live run finds exactly the bench's 17 twin columns.

---

## RFC 0277 §6 — measurement

| Suite | K2 | K2 + conventions | Difference | 95% CI | McNemar p |
|---|---|---|---|---|---|
| SQLite (RFC 0276) | 74.7% | 79.3% | +4.6 | | |
| PostgreSQL 16 | 70.2% | 75.8% | +5.6 | [+0.5, +11.1] | 0.061 |
| MySQL 8.4, `CAST AS INTEGER` | 72.2% | 70.7% | −1.5 | [−7.1, +4.0] | 0.74 |
| MySQL 8.4, `CAST AS SIGNED` | 72.2% | 73.7% | +1.5 | [−3.5, +6.6] | 0.70 |

- **What was measured.** The cells are `evals/bench/bird-mini-dev-{pg,mysql}/configs/anthropic-haiku/{k2,k2-know}`,
  copies of the SQLite Haiku cells with `budget-usd = 0.5`. The conventions are the bench's own,
  built at `prepare` per engine (profile v6), not the `ekos profile run` path. Both use the same
  `sqlgen::conventions` rules.
- **Questions 30, 211 and 226** (ties; `k_symbol` of spaces) flip to right on both engines.
- **The fix.** `Conventions::notes(quote, integer)` takes the engine's integer cast type
  (`INTEGER_CAST`, `MYSQL_INTEGER_CAST`). The bench's `Shown::integer_cast` comes from the suite's
  dialect. SQLite and PostgreSQL prompts are unchanged. The live path keeps `INTEGER`: it reads no
  MySQL, and every engine it reads accepts that type.
- **Also fixed:** the missing-URL error of a MySQL suite called its server "PostgreSQL".

---

## Knowledge Captured

- **MySQL's `CAST` takes `SIGNED` / `UNSIGNED` for integers.** `INTEGER` is a syntax error (1064).
  `REAL`, `DOUBLE` and `DECIMAL(p,s)` are accepted (checked on 8.4.13). A note that shows the model
  a cast must use the engine's own type, or it teaches a failing query.
- **The re-run's LLM cache hit 173 of 447 calls.** Questions whose prompts held no integer note sent
  byte-identical requests, so their answers were reused. The paired comparison is still valid; the
  run cost $0.16 instead of $0.25.
- **`ekos eval bench compare A B`** is the paired report (bootstrap CI, McNemar, flipped ids). There
  is no `report --against`.
- **BIRD reports under `evals/reports/bench/` are gitignored.** Results live in the RFC and the
  devlog.
- **Temporary roles for the run.** `ekos_conv_ro` was created on both BIRD testbeds with
  `SELECT`-only grants, then dropped after the runs.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/observation-sdk/src/conventions.rs` | date-like count, `shared_values_sql`, tests |
| `ekos/crates/cli/src/commands/profile.rs` | `Measure::twins`, salt, candidates, test `twins_are_proposed_by_signature_and_checked_exactly` |
| `ekos/crates/sqlgen/src/{conventions,schema}.rs` | integer cast type per engine; test `the_integer_cast_is_the_engines_own` |
| `ekos/crates/evals/src/bench/{context,bird,suite}.rs` | `Shown::integer_cast`; the URL error names both engines |
| `evals/bench/bird-mini-dev-{pg,mysql}/configs/anthropic-haiku/` | the four measured cells |
| `ekos/docs/rfcs/0277-sql-knowledge-follow-ups.md` | twins amendment, §6 measurement |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | docs |
