# RFC 0274 — BIRD-CRITIC: fixing SQL a user reports as broken

**Status:** Accepted (2026-12-04)
**Builds on:** RFC 0240 (benchmark adapters), RFC 0242/0243 (the SQL agent and its tools),
RFC 0271 (BIRD on PostgreSQL), RFC 0273 (prompt caching)

## 1. Problem

BIRD-CRITIC 1.0 ("SWE-SQL", bird-critic.github.io, arXiv 2506.18951) is a different task from
BIRD. A task is not "write SQL for a question". It is "here is a user's issue and the SQL that
fails them: fix it". The SQL is not only `SELECT`:

- `CREATE`, `ALTER` and `DROP` statements;
- `INSERT`, `UPDATE` and `DELETE`;
- functions, triggers, enum types and indexes;
- tasks where the bug is that the query is slow.

A task passes when hand-written **test cases** pass. These are Python functions that BIRD's
evaluator runs against a fresh copy of the database. They compare results with the gold fix, read
back the tables a fix changed, or compare plan costs (`EXPLAIN`).

The person asked for EKOS on BIRD-CRITIC with Claude Haiku 5.5. The chosen set is
`bird-critic-1.0-flash-exp`:

- 200 PostgreSQL 14.12 tasks on 12 databases (11 of them BIRD dev databases);
- 64 Query, 64 Personalization, 50 Management and 22 Efficiency tasks;
- a public leaderboard, topped by o1-preview at 38.5%.

`ekos eval bench` cannot run it:

- its unit is a question with gold SQL, scored by EX;
- its database session is read-only by construction (RFC 0271), and here half the fixes write;
- the gold SQL and the test cases are withheld. BIRD sends them by email to whoever asks;
  nothing scores without them.

## 2. Design

### 2.1 Three verbs, one suite directory

`ekos eval critic prepare | run | report`, with suite files in `evals/bench/bird-critic-flash/`:

| File | What |
|---|---|
| `suite.toml` | pinned URLs + SHA-256 of the tasks (Hugging Face revision), the schema file (GitHub commit) and the dumps (Google Drive) |
| `configs/*.toml` | cells, as in RFC 0240 (`ExperimentConfig`-like, own type) |
| `docker-compose.yml`, `env/` | the evaluation server: BIRD's own PostgreSQL 14.12 image and init script, on `127.0.0.1:55460` |
| `score.sh` | runs **BIRD's own evaluator** (pinned commit) in a container on that server |
| `data/` (gitignored) | downloads, unpacked dumps, the gold file, runs |

- **`prepare`** checks the checksums and unpacks the dumps.
  - Given `--server-url`, it creates one working copy per database, `<db>_ekos_sandbox`, from
    BIRD's `<db>_template`.
  - The agent never connects to a template: PostgreSQL refuses `CREATE DATABASE … TEMPLATE t`
    while anyone is connected to `t`, so a connection there would break the evaluator.
- **`run`** writes `data/runs/<cell>-<stamp>/predictions.jsonl` in BIRD's input format
  (`instance_id`, `pred_sqls`, plus the public task fields), and `trace.jsonl` with turns, tool
  calls, tokens and cost per task.
  - It resumes from a run directory (`--resume`).
  - It stops at the cell's `budget-usd`, through the same `MeteredLlmProvider` as `eval bench`.
  - It needs `--allow-metered` for any route that is not Ollama.
- **`report`** joins the evaluator's `*_output_with_status.jsonl` with the trace. It prints the
  success rate overall, per category and per database, plus turns, tokens and cost, and writes
  `report.json`. Given a second run, it prints a paired comparison (McNemar, from
  `bench::stats`).

### 2.2 Scoring is BIRD's evaluator, never ours

The test cases are Python code that `exec`s against a live connection. Reimplementing them would
measure something else. `score.sh` does this:

1. merges the gold file's `sol_sql` / `test_cases` into the predictions, in a file under the run
   directory;
2. runs BIRD's `wrapper_evaluation_postgresql.py --mode pred` from a pinned checkout of
   `bird-bench/BIRD-CRITIC-1`, in a `python:3.10` container with BIRD's `requirements.txt`, on
   the compose network under BIRD's host name `bird_critic_postgresql`.

The success rate is BIRD's own number. `score.sh --gold-mode` runs the gold SQL instead: a check
that the server matches BIRD's (it should pass close to 100%).

### 2.3 The gold never reaches the model

`run` reads tasks through a type with only the public fields. It **refuses** a task file in which
any record has `sol_sql` or `test_cases`, so the gold file cannot be passed by mistake. The gold
file is read only by `score.sh`.

### 2.4 The cells

- **`baseline-haiku`** — BIRD's published baseline:
  - the `baseline_v1` prompt, word for word (`baseline/src/baseline_prompt.py` at the pinned
    commit);
  - the schema text from `flash_schema.jsonl`'s `preprocess_schema` (DDL plus three rows per
    table);
  - one call; every ```` ```sql ```` block becomes one entry of `pred_sqls`, as in BIRD's
    `sql_response_extract`.

  This is the method the leaderboard's models were run with, so the number compares directly.
- **`ekos-haiku`** — the same prompt, plus a tool loop with a sandbox (§2.5):
  - **`run_sql {"sql"}`**: runs the task's `preprocess_sql`, then the statements, in one
    transaction on `<db>_ekos_sandbox`, and rolls it back. The model sees each statement's
    outcome: rows affected, the first rows of a result, or the error.
  - **`explain {"sql"}`**: the planner's total cost of a statement, after the same
    `preprocess_sql`.
  - **Every submission is checked.** The submitted fix runs in the sandbox; a statement that
    fails goes back to the model with the error while turns remain.
  - **The first clean fix is shown back once**, with what it did (the last statement's rows, rows
    affected). For an Efficiency task this includes its plan cost next to the original SQL's.
    The model is asked whether the fix does exactly what the user asked, and may revise it
    (RFC 0242's K2 verify step).

  Cache: the prompt up to the end of the schema is marked as the stable prefix (RFC 0273).

No EKOS ledger is built for these databases in this RFC. The schema text BIRD gives already holds
DDL and sample rows. What EKOS adds here is the agent loop and the sandbox. A ledger-built pack
(profiles, value lookup, RFC 0241) is a follow-up cell, to be measured against `ekos-haiku`.

### 2.5 The sandbox

`bench::critic_pg::Sandbox` is the second writable PostgreSQL session in EKOS, after RFC 0164's
`PgSandbox`. It holds benchmark data only. Its guards:

1. **Connection:** the URL comes only from an environment variable a cell names
   (`EKOS_BIRD_CRITIC_URL`), never from a file.
2. **Server:** before any statement it checks that the server is a BIRD-CRITIC evaluation server
   (the database `<db>_template` exists with `datistemplate`) and that it is connected to
   `<db>_ekos_sandbox`. Otherwise it refuses.
3. **One transaction per run, always rolled back** (also on error), then `DISCARD ALL`.
   `statement_timeout` is 30 s and `lock_timeout` 5 s.
4. **Statements that would end or escape the transaction are refused, not run.** The statements
   are split at top-level `;` (quotes, dollar quotes and comments respected). A statement is
   refused when its first keyword is one of:
   - `BEGIN`, `START`, `COMMIT`, `END`, `ROLLBACK`, `ABORT`, `SAVEPOINT`, `RELEASE`, `PREPARE`
     (`TRANSACTION`), `VACUUM`, `CHECKPOINT`, `REINDEX`, `CLUSTER`, `ALTER SYSTEM`, `LOAD`,
     `COPY` (`… PROGRAM` / server files), `LISTEN`;
   - `CREATE`/`DROP` `DATABASE` | `TABLESPACE` | `ROLE` | `USER`, `ALTER ROLE`/`USER`/`DATABASE`;
   - `CREATE INDEX CONCURRENTLY`.

   The model is told the statement "cannot be tested inside a transaction". A fix containing one
   still counts as clean; the evaluator runs it for real on its own copy. `COMMIT` inside a
   `DO` block or a procedure fails inside an explicit transaction ("invalid transaction
   termination"), so it cannot escape either.
5. The postgres driver runs on its own thread: it panics inside a tokio runtime. This is the
   RFC 0271 `PgDb` pattern.

### 2.6 The answer format

`pred_sqls` holds one entry per ```` ```sql ```` block of the final reply, trimmed, as in BIRD's
extractor. The prompt asks for one statement per block.

- Trailing `;` is kept: psycopg2 accepts it.
- A reply with no block gives `pred_sqls = []`, a fail. It is counted and reported apart
  (`no_sql`).

## 3. What is not in this RFC

- BIRD-CRITIC `open` (MySQL, SQL Server, Oracle) and `postgresql` (530 tasks). The suite format
  takes them, but they are not run here.
- A ledger-built context pack for the critic databases.
- Submitting to the leaderboard. Flash is public, and the person decides on any submission.

## 4. Tests

- **Sandbox guard:** the splitter (dollar quotes, `E''` strings, comments, `BEGIN` inside a `DO`
  body or a `CASE … END`) and the refusal list.
- **Answer extraction:** parity with BIRD's regex on the cases it covers.
- **Prompt:** byte-equal to `baseline_v1` filled from a fixture record.
- **Leakage:** a task file with `sol_sql` is refused.
- **Report:** status file + trace → per-category rates.
- **Live, `EKOS_BIRD_CRITIC_LIVE=1`:** against the compose server:
  - a write inside `run_sql` is gone afterwards;
  - a `COMMIT` is refused;
  - a connection to a non-sandbox database is refused.
