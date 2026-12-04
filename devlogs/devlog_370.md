# Devlog 370 — A sourced dialect reference, and measuring before building

**Date:** 2026-12-04
**PRs:** none (pushed to main after local gates)
**Branch:** main

---

## Summary

The person asked how to improve SQL generation, with three ideas:
- a SQL-trained local model;
- a local model preparing the work for a cloud model;
- the target engine's syntax, taken from its official documentation.

RFC 0275 measures before it builds. The failures already on disk were sorted first, and **none of
Haiku's 46 BIRD tune failures comes from SQLite's flavour of SQL**. On BIRD-CRITIC, 4 of the
baseline's 14 execution errors are PostgreSQL syntax, and the EKOS agent's sandbox already repairs
nearly all of them.

So the dialect reference was built as a sourced check (`L015`) and as a repair hint, without
expecting it to move Haiku's score.

A free screen of three SQL-trained local models then failed its gate. The best model, OmniSQL-7B,
scored 25%; Haiku in K2 scores 78% on the same 60 questions. The local preparer was not built and
nothing was spent.

---

## RFC 0275 Part A — the dialect reference

### Problem / motivation

Each dialect plugin had about 8 hand-written `generation_notes()` lines: no source, no engine
version. Small models write `YEAR(d)` on SQLite and MySQL's `UPDATE … JOIN` on PostgreSQL. Nothing
checked whether a function existed at all.

### What was built

| Component | What it does |
|---|---|
| `sql-dialect-sdk::reference` | `DialectReference` (engine, version, function list, entries) and `RefEntry` (`write`, `meaning`, `instead_of`, `example`, `url`); `SqlDialectParser::reference()` defaults to `None` |
| SQLite card | function list = the bundled 3.54 engine's `pragma_function_list` plus the documented math functions; 18 entries citing sqlite.org |
| PostgreSQL card | function list = `pg_proc` in `pg_catalog` of the 14.12 BIRD-CRITIC server; 17 entries citing postgresql.org/docs/14 |
| `L015` | a function the engine lacks: an error naming the sourced form when an entry replaces it, a warning otherwise; dropped once the database has run the query |
| `sqlgen::dialect_ref` | reads the missing name from SQLite, PostgreSQL and MySQL error texts, and from syntax errors at `INTERVAL` / `EXTRACT`; returns the entry as a repair hint |
| Cell flags | `dialect-reference` on bench cells (`L015` in loop / agent cells, hints in repair rounds) and BIRD-CRITIC cells (hints after a failed fix); left out of the serialisation when off, so hashes are unchanged |

### Implementation details worth remembering

- `Analysis.functions` holds every call, lower case and unqualified. sqlparser reads `EXTRACT(… FROM
  …)` as `Expr::Extract` and `INTERVAL` as `Expr::Interval`, not as calls, so the walker adds
  `extract` and `keyword:interval` itself.
- A bare `CURRENT_TIMESTAMP` is `FunctionArguments::None` and is not recorded as a call.
- PostgreSQL's live test runs every example inside one rolled-back transaction, with a savepoint
  each and a temporary table for the `UPDATE … FROM` example.

### Decisions

- **Function lists come from the engines, not from the documentation pages.** They are exact for
  the version, and they copy no text.
  - MySQL's documentation is Oracle copyright, so a MySQL card has to be our own words with URLs.
    It is not written yet.
- **Entries are Rust constants, not TOML** as the plan said. They are typed, need no parsing, and
  every test can reach them.
- **No paid `k2-ref` arm on SQLite.** The failure analysis shows there is nothing for it to fix.

---

## RFC 0275 Part C — the failure analysis

| Set | Failures | Caused by the dialect |
|---|---|---|
| BIRD Mini-Dev tune, K2 (Haiku) | 46 scored, all executed | 0. The 14 pattern-flagged ones were read by hand: all are readings of the question or data |
| BIRD-CRITIC flash baseline (Haiku) | 14 execution errors, replayed on the sandbox for the error text | 4: `max(jsonb)`, `date + bigint`, `UPDATE … JOIN`, a view column type change. Also 7 nonexistent objects, 1 missing extension, 1 `ON CONFLICT` without a unique constraint, 1 PostGIS library fault |

---

## RFC 0275 Part B0 — the local screen ($0)

60 tune questions (the dev slice), EKOS pack, BIRD's baseline prompt, n = 1, one repair round,
context 10,240 tokens, no evidence hints (as in K2).

| Model (Q4_K_M) | EX | Correct · exec error · wrong | Mean / P95 latency |
|---|---|---|---|
| XiYanSQL-QwenCoder-3B-2504 | 8.3% | 5 · 17 · 38 | 24 s / 92 s |
| OmniSQL-7B | 25.0% | 15 · 7 · 38 | 132 s / 346 s |
| Arctic-Text2SQL-R1-7B | 21.7% | 13 · 5 · 42 | 138 s / 382 s |
| Union of the three | 33.3% | | |
| K2, Haiku 5.5 | 78.3% | 47 correct | |

- **The gate (about 40%) fails, even for the union of the three.**
- Local models are right where K2 is wrong on 3 questions (ids 1, 123, 181). That is the most any
  preparer could add on this slice, before counting the answers its drafts would spoil.
- **One of 29 execution errors is a dialect error** (`STR_TO_DATE` on SQLite). The rest are columns
  read from the wrong table, a quoted name with a space, and one truncated output. So the `-ref`
  cells were not run.
- **Decision:** no preparer, no paid arms. The published scores for OmniSQL and Arctic (60–70% on
  BIRD dev) come from full-precision weights, several candidates with a vote, and the evidence
  hints. A Q4 build with one candidate on a 4 GB GPU, without hints, is a different setup.

---

## Knowledge Captured

- **The tests caught four wrong entries before any run.** Entries written from memory said SQLite
  lacks `current_date()` and `if()`, and PostgreSQL lacks `convert()` and `decode()`. All four
  exist. Checking every replaced name against the engine's own catalogue is what makes an entry
  trustworthy.
  - The bundled SQLite is 3.54, which also has `concat`, `string_agg`, `format`, `timediff` and
    `unhex`. Advice written for an older SQLite, such as "use `||`, there is no `concat`", is now
    wrong.
- **BIRD-CRITIC's evaluator report holds no error messages.** `scored_output_with_status.jsonl`
  has an empty `error_message`. To see why a fix failed, replay it on the `_ekos_sandbox` copy
  inside `BEGIN … ROLLBACK`.
- **A 7B model does not fit a 4 GB GPU, and a 3B model only partly at a 16k context.**
  XiYanSQL-3B offloaded 30 of 37 layers and took 186 s per question with three candidates. The
  screen uses a 10,240-token context (cell C's), which still fits these prompts (about 5.6k
  tokens), and one candidate.
- **A 7B text-to-SQL model on a GTX 1650 takes about 130 s per question** (P95 about 6 minutes).
  Most layers run on the CPU. A 60-question screen takes about 2 h 15 min per model.
- **The reports' `schema_recall` is 1.0 for every local run.** It measures the context pack, not the
  model's query, so it says nothing about the model's linking.
- **`ollama list` and `ps` look alike.** A model name seen while a pull is still running is not a
  downloaded model. Check `GET /api/tags` before running a cell, or every question fails with a
  404.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0275-dialect-reference-and-local-preparer.md` | new RFC |
| `ekos/crates/sql-dialect-sdk/src/{lib.rs,reference.rs}` | `DialectReference`, `RefEntry`, `reference()` |
| `ekos/plugins/sql-dialect-sqlite/{src/reference.rs,reference/functions.txt,tests/reference.rs,Cargo.toml,src/lib.rs}` | the SQLite card |
| `ekos/plugins/sql-dialect-postgres/{src/reference.rs,reference/functions-14.txt,tests/reference.rs,Cargo.toml,src/lib.rs}` | the PostgreSQL 14 card |
| `ekos/crates/sqlgen/src/{analyze.rs,lint.rs,agent.rs,dialect_ref.rs,lib.rs}` | `functions`, `L015`, `Toolbox.reference`, repair hints |
| `ekos/crates/evals/src/bench/{mod.rs,bird.rs,critic.rs,fixture.rs}` | `dialect-reference` flags, hints |
| `ekos/crates/cli/src/commands/sql_check.rs` | `L015` in `ekos sql check` |
| `evals/bench/bird-mini-dev/configs/local/*.toml` | local screen cells |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | docs |
