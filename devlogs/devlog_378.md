# Devlog 378 — RFC 0280: any database engine as a translator source

**Date:** 2026-12-07
**PRs:** none (direct to `main`); ekos-lakehouse devlog_35 (the code)
**Branch:** `main`

---

## Summary

Slice S4 of the Talend / Pentaho completion plan (RFC 0278). The translators read a table only through a
PostgreSQL connection. RFC 0280 replaces that check with three pieces:

- a source map that binds each connection to a lakehouse source;
- one engine type for Pentaho and Talend;
- a SQL rewriter per engine: PostgreSQL, MySQL, SQL Server, Oracle, and the shared core for Snowflake and H2.

Every difference the rewriter allows was run on the real engine against its Trino rewrite. The code is all in
ekos-lakehouse (devlog_35 there); EKOS holds the RFC and its result.

| Number (corpus scoreboard) | Before | After |
|---|---|---|
| Pentaho translated, native | 2 071 / 5 860 (35 %) | 3 562 / 6 802 (52 %) |
| MARLO-BI, native | 19 / 1 440 (1.3 %) | 808 / 1 440 (56 %) |
| Pentaho enabled gold · silver models, native | 58 · 887 | 263 · 1 484 |
| Talend enabled gold · silver models | 46 · 360 | 48 · 383 |
| `is_postgres` in the translators | 4 | 0 |

`dbt parse` still passes for all 125 corpus packages, and `compare` reports no regression.

---

## RFC 0280 — decisions

- **Bindings match by connection name first.** Database names are often run-time variables (`${ORI_DBNAME}`).
- **Two sources landing the same silver model name are refused, never renamed.** This costs breadboard's JD
  Edwards tables, which are read through both Oracle and SQL Server. Silver names that include the source are a
  follow-up (TODO).
- **Case-insensitive collations are stated, not hidden.** MySQL and SQL Server queries are `rewritten` with a
  note, and the proposal asks one question per source.
- **Checked by execution, not by reading documentation.** Trino's `system.query` table function runs the original
  text in its own engine, so one Trino client compares both sides.

---

## Knowledge Captured

- **RFC 0204's PostgreSQL whitelist had two wrong entries,** `concat` and `greatest` / `least`. PostgreSQL skips
  NULL arguments and Trino returns NULL. Only an execution test showed it; the corpus scoreboard cannot.
  `concat` is now wrapped in `coalesce(…, '')`; `greatest` / `least` are refused.
- **Trino's one-argument `rtrim` / `ltrim` strip tabs and line breaks.** PostgreSQL, MySQL and SQL Server strip
  spaces only. `rtrim(x, ' ')` is the faithful form.
- **SQL Server truncates a cast to an integer** and Trino rounds it. **MySQL `/` keeps 4 more decimals** than its
  operands: `7 / 3.0` is 2.3333, against Trino's 2.333333.
- **Talend folds run-time Java into SQL text** (`'{{(String)globalMap.get("lastEtlTime")}}'`). Jinja reads that,
  so the rewriter refuses it before it reaches a model.

---

## Files Changed

| File | Change |
|---|---|
| `ekos/docs/rfcs/0280-any-engine-as-a-source.md` (new) | RFC, accepted, with its result |
| `TODO.md` | S4 ticked; follow-ups |
| `CLAUDE.md` | RFC 0280 pointer; latest devlog; highest RFC |
| `docs/generated/ekos-self-documentation.html` | sources on any engine, in the Pentaho → dbt section |
| `devlogs/devlog_378.md` | this |
