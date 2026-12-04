# Devlog 369 — BIRD-CRITIC: fixing SQL a user reports as broken (RFC 0274)

**Date:** 2026-12-04
**PRs:** none (pushed to `main`)
**Branch:** main

---

## Summary

The person asked for EKOS on BIRD-CRITIC with Claude Haiku 5.5. BIRD-CRITIC (bird-critic.github.io,
"SWE-SQL") gives a user's issue and the SQL that fails them; the answer is the fix, and BIRD's own
Python test cases score it on a fresh database copy. The person chose flash-exp (200 PostgreSQL
14.12 tasks) and a $5 cap on `ANTHROPIC_API_KEY`.

RFC 0274 adds `ekos eval critic prepare | run | report` and a suite `evals/bench/bird-critic-flash`.
The suite holds pinned files, BIRD's PostgreSQL server in compose, two cells, and `score.sh`, which
runs BIRD's own evaluator. The EKOS cell is the agent with a rolled-back sandbox.

Results:

| Setup | Success rate | Cost |
|---|---|---|
| BIRD's gold SQL on our server | 199/200 | — |
| `baseline-haiku` (BIRD's prompt, one call) | **47.5%** | $0.22 |
| `ekos-haiku` (sandbox agent) | **54.0%** | $0.36 |

$0.59 of the $5 cap was spent in all, smoke tests included.

---

## RFC 0274 — BIRD-CRITIC

### Problem / motivation

`ekos eval bench` is built around a question, gold SQL and EX on a read-only session. BIRD-CRITIC
breaks all three:

- half the fixes write (DDL, DML, triggers, functions);
- passing means BIRD's test cases pass, and those are Python that BIRD's evaluator `exec`s;
- `sol_sql` and `test_cases` are withheld from the public data; BIRD mails them on request.

### What was built

| Component | What |
|---|---|
| `evals/src/bench/critic.rs` | public task type, gold refusal, BIRD's `baseline_v1` prompt, its answer extractor, statement splitter and refusal list, `Sandbox` trait, the agent loop, the report |
| `evals/src/bench/critic_pg.rs` | `PgSandbox`: a thread per database, `<db>_ekos_sandbox` copies only, one rolled-back transaction per run, plan cost as BIRD's `performance_compare_by_qep` |
| `cli/src/commands/eval_critic.rs` | `prepare` (download + checksums, unzip, `--server` copies), `run` (resume, trace with transcript, suite spend cap), `report` (per category / database, McNemar) |
| `evals/bench/bird-critic-flash/` | `suite.toml`, cells `baseline-haiku` / `ekos-haiku`, compose (BIRD's PG 14.12 image + init script, evaluator image), `score.sh` |

### Implementation details worth remembering

- **The evaluator's host name is hard-coded** (`bird_critic_postgresql`, root/123123). The compose
  server carries that name as a network alias. `score.sh` runs the evaluator with
  `run --no-deps`, so scoring never rebuilds or restarts the server.
- **BIRD's gold file holds only `instance_id`, `sol_sql` and `test_cases`.** `score.sh` takes the
  task fields from the run's predictions and adds the gold to them.
- **Three spend controls.**
  - A cell's `budget-usd` is per process (`Budget` starts at 0 every run).
  - The suite's `[spend] cap-usd` sums `data/llm/llm-usage.jsonl` and gives each run what is left.
  - A run stops on a budget error and resumes with `--resume <run-dir>`.
- **The sandbox's escape guard is lexical.** The first keyword of each top-level statement is
  checked; the splitter respects quotes, `E''`, dollar quotes and nested comments. `COMMIT` inside
  a `DO` block needs no guard: PostgreSQL refuses it inside an explicit transaction ("invalid
  transaction termination"). The live test checks that.
- **Never connect the agent to a `*_template` database.** `CREATE DATABASE … TEMPLATE t` fails
  while anyone is connected to `t`, so the evaluator's reset would break. Hence the
  `_ekos_sandbox` copies.

### Decisions

- **Scoring is BIRD's evaluator, never a port.** The test cases are arbitrary Python against a
  live connection.
- **No ledger pack in this cell.** BIRD's schema text already holds DDL plus three rows per table.
  The pack is a follow-up cell.
- **`max-tokens` 8192, not BIRD's 512.** Haiku 5.5 thinks by default, and thinking counts against
  the cap.

---

## Knowledge Captured

- **Where the agent's gain comes from.** It passed 27 tasks the baseline failed and failed 14 the
  baseline passed (McNemar p = 0.06). In 22 of the 27, the agent's *first* answer was already
  right. So most of the gain comes from two things: showing what the problematic SQL does now on
  the real data, and the instruction to answer with fix statements only.
- **The verify step cut both ways.** Its rewrite fixed 5 tasks and broke 5 others.
- **By category:**

  | Category | Baseline | Agent |
  |---|---|---|
  | Efficiency | 27% | 55% |
  | Management | 58% | 68% |
  | Query | 42% | 45% |
  | Personalization | 52% | 52% |

  Execution errors at scoring fell from 14 to 1.
- **BIRD's data paths are all public-only.** Neither `load_dataset(...)`, `pull_data.py`, the HF
  repos with their whole git history, nor the Drive dumps carry `sol_sql` or `test_cases`. The
  gold comes only from the email (`bird_critic_tc_gt_<date>.zip` → `flash_sol.zip`,
  `pg_sol.zip`, `open_sol.zip`, `sqlite_sol.zip`).
- **The gold run fails on instance 189 (formula_1)** with an execution error on our server.
  Nothing scores 200/200.
- **A Docker Hub 504 broke `compose run --build`**, because the build re-pulls the server's base
  image. Build only the service you need.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0274-bird-critic.md` | new RFC |
| `ekos/crates/evals/src/bench/{critic,critic_pg}.rs`, `mod.rs` | the task, prompt, sandbox, agent and report |
| `ekos/crates/cli/src/commands/eval_critic.rs`, `mod.rs`, `app.rs`, `catalogue.rs` | `ekos eval critic`; catalogue rows |
| `ekos/crates/cli/src/commands/eval_bench.rs` | `download` shared |
| `evals/bench/bird-critic-flash/*` | suite, cells, compose, env, `score.sh` |
| `README.md`, `README.ja.md`, `README.zh-CN.md` | result row |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md` | RFC 0274 |
