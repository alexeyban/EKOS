# Devlog 366 — BIRD on PostgreSQL (RFC 0271)

**Date:** 2026-12-02
**PRs:** none (pushed to `main`; tag `v1.8.1`); ekos-text2sql-bird pushed to `main`
**Branch:** main

---

## Summary

The person asked for a Claude Sonnet 5.5 run on BIRD Mini-Dev's PostgreSQL edition, through the
`ekos-text2sql-bird` package.

`ekos eval bench` could not do it: the BIRD adapter refused every non-SQLite suite, and every
data step went through one rusqlite connection. RFC 0271 adds PostgreSQL:

- **the data:** each BIRD database is a schema of one server, read through a role that cannot
  write;
- **the prompt:** names PostgreSQL and quotes identifiers with `"`;
- **the checks:** use the PostgreSQL dialect;
- **the scorer:** compares values the way BIRD's psycopg2 scorer does.

The package gained a loader, a fetch script, a driver, a compose file and a Sonnet cell for
Anthropic's API. The paid run waits for an `ANTHROPIC_API_KEY`, which this environment does not
have. The person approved a $30 cap.

---

## RFC 0271 — BIRD on PostgreSQL

### Problem / motivation

BIRD Mini-Dev ships a PostgreSQL edition:

- 500 questions with PostgreSQL gold SQL, release "Mini-Dev 1024", on Hugging Face at the same
  pinned revision as the SQLite suite;
- a 1 GB `pg_dump` of the same data inside `minidev.zip`.

RFC 0240 §2.7 had left it for "later".

### What was built

| Component | What |
|---|---|
| `evals/src/bench/pgexec.rs` | `PgDb`: a thread per database owns a `postgres::Client`; the session settings; the role check; the catalogue from `pg_catalog`; the binary decoder |
| `evals/src/bench/sqlexec.rs` | `Db` over `Engine::{Sqlite, Postgres}`; `Dialect` (prompt engine name, dialect plugin); `tables` / `columns` / `foreign_keys` / `preview` / `query_until`; `DbProbe` (was `SqliteProbe`); `Cell::{Decimal, Date, Time, Timestamp}` |
| `evals/src/bench/context.rs` | `SchemaInfo` and raw DDL from `Db`; `ProfileSql` writes the profile and value statements per engine; `Quotes` for the identifiers in prompt text |
| `evals/src/bench/{suite,bird,mod}.rs` | `[postgres] url-env`; `BenchAdapter::open_database`; a PostgreSQL suite extracts only `database_description/*.csv` and writes no data signals |
| `evals/bench/bird-mini-dev-pg/` | The suite and `configs/k2-sonnet.toml` (Anthropic API, $30 cap, Anthropic's list price set in the cell) |
| `evals/tests/bird_pg_live.rs` | The live suite: a fixture schema and role, removed afterwards |
| ekos-text2sql-bird | `pg/load-minidev.sh`, `pg/fetch-minidev.sh`, `pg/minidev.sh`, `run.sh` with `PG_URL`, `docker-compose.pg.yml`, the `minidev-pg` entrypoint verb, `cells/k2-sonnet-anthropic.toml`, `postgresql-client` in the image |

The PostgreSQL session:

- `search_path` = the db_id;
- `default_transaction_read_only = on`;
- `TimeZone = UTC`;
- `statement_timeout` set per query.

### Implementation details worth remembering

- **One schema per BIRD database.** The dump puts all 75 tables in `public`. The loader moves
  each table into a schema named after its database. The mapping comes from the package itself:
  `dev_databases/<db>/database_description/<table>.csv`, 75 files for 75 tables, one to one.
  Queries name no schema, so with `search_path` = db_id the gold SQL runs unchanged. All 500 gold
  queries ran as `bird_reader` with no error and no empty result.
- **The role is the lock.**
  - `bird_reader` has only `SELECT` and `USAGE`: no `CREATE` on `public`, no `TEMP`.
  - Even after `SET default_transaction_read_only = off` it gets "permission denied".
  - `PgDb::connect` refuses a role with schema `CREATE`, table write privileges or superuser.
    The live test checks this against the superuser.
- **psycopg2's equality, cell by cell (RFC §2.4):**
  - `numeric` is a `Decimal`: integral → `Int`; exactly a binary fraction (5^k divides the digits)
    → `Cell::real`; otherwise `Decimal(text)`, so `0.1::numeric` ≠ `0.1::float8`, as in Python;
  - `float4` is the shortest text parsed as a double: Rust's `f32` `Display` gives the same digits
    as PostgreSQL 12+;
  - `bool` is an `int`;
  - `date`, `time` and `timestamp` are their own variants;
  - `timestamptz` is UTC text with `+00:00`, never equal to a naive timestamp.
- **Everything is read in binary.** A `Raw` `FromSql` accepts every type, and the bytes are decoded
  by hand (the numeric base-10000 format, days and microseconds since 2000-01-01). No new
  dependency was needed.
- **The SQLite path did not move.** Profiles and value indexes were rebuilt with the new code for
  seven BIRD dev databases and compared with the stored files: the value indexes are
  byte-identical. One example value differs:
  - `student_club.budget.remaining`: `-0.19999999999999901` now against `-0.199999999999999`
    stored;
  - that is SQLite's own `CAST(real AS TEXT)`, which changed with the libsqlite3-sys 0.39 upgrade
    (4618f386, 2026-11-09, after the file was written).
- **A free end-to-end check before any paid call:** an 8-question run with a local Ollama model
  (`qwen2.5-coder:3b`) went through the agent, the PostgreSQL probes and the scorer. The 3B model's
  errors were real PostgreSQL errors (`AVG(date)`, a wrong alias, `text - text`), each caught by
  E000/L001.
- `prepare` through the package's `run.sh` and through the EKOS suite gave the same ledger
  fingerprints for all 11 databases.

### Decisions

- **EKOS does not load data.** Loading needs a writable role, and nothing in EKOS writes to a
  source database. The loader is a script in the package; EKOS only reads.
- **Schemas, not a table allowlist in `public`.** With a schema per database, the catalogue
  queries are scoped by the schema name, and a question cannot see another database's tables, as
  on SQLite.
- **Prompt quoting follows the engine (`Quotes`).** The pack had always written backticks. The
  model copies identifiers from the prompt, and PostgreSQL rejects backticks. SQLite prompts keep
  backticks, so their text and every prompt hash stay as they were.
- **No data signals on PostgreSQL** (RFC 0252 §8 is SQLite SQL). A cell asking for them is
  refused by name.

---

## The release: v1.8.1

The tag `v1.8.1` is on 0909030b, pushed after CI, the audit and SonarCloud were green on it.

| | Outcome |
|---|---|
| `release.yml` | Published 17 assets on the first run. The Linux musl binary was downloaded, checked against `SHA256SUMS` and run: `ekos 1.8.1`, and `prepare` of all 11 Mini-Dev databases from scratch against the loaded server |
| `wheels.yml` | **`ekos` 1.8.1 is on PyPI.** "Publish ekos-bin to PyPI" failed with `400 Non-user identities cannot create new projects`: `ekos-bin` has never existed on PyPI, and trusted publishing cannot create a project. Its owner has to register it (a pending publisher) first |
| ekos-text2sql-bird | `docker-compose.pg.yml` builds `ekos-bird-pg` with EKOS 1.8.1 (SHA-256 pinned). The default image stays on 1.3.0, the submission's release. `PREPARE_ONLY=1 docker compose -f docker-compose.pg.yml run --rm bird minidev-pg all` loaded the dump into the compose server and prepared all 11 databases |

---

## Knowledge Captured

- **PostgreSQL `ORDER BY 1 COLLATE "C"` collates the literal `1`**, not the first column
  ("collations are not supported by type integer"). Ordering by the expression instead fails under
  `SELECT DISTINCT` ("ORDER BY expressions must appear in select list"). Put the collation on the
  selected value (`SELECT DISTINCT x::text COLLATE "C" AS v … ORDER BY v`).
- **`pg_index.indkey` is an `int2vector`, whose subscripts start at 0.**
  `array_position(indkey::int2[], attnum)` returns 0 for the first key column, which read as "not
  a key". The first `prepare` built packs with no primary keys until the live test caught it. Use
  `unnest(indkey) WITH ORDINALITY`.
- **BIRD's Soft-F1 compares rows position by position.** A correct answer whose rows come back in
  another order scores Soft-F1 0. On PostgreSQL, hash aggregation reorders `GROUP BY` output more
  often than SQLite does. That is the official formula, not a scorer bug.
- **Mini-Dev 1024's PostgreSQL questions are 460 "challenging", 32 "moderate" and 8 "simple"**:
  not the dev set's mix. Do not compare the result with the dev figures.
- **EKOS's built-in price table is OpenCode Zen's.** Anthropic's own price for Sonnet 5.5 differs
  on cache reads ($0.10 against $0.20), so a direct-API cell states `[llm.prices]`.
- The first push failed the audit: `tests/integration/Cargo.lock` lacked the new `postgres`
  dependency. A new dependency of a workspace crate needs `cargo update --workspace` in
  `tests/integration` and `benchmark` as well; `scripts/audit.sh` catches it locally.
- The dump restores in about 21 s on this machine; the loader with `ANALYZE` takes 31 s.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0271-bird-on-postgresql.md` | The RFC |
| `ekos/crates/evals/src/bench/pgexec.rs` | New: the PostgreSQL engine and decoder |
| `ekos/crates/evals/src/bench/sqlexec.rs` | `Db` over two engines, `Dialect`, catalogue methods, `DbProbe`, new `Cell` variants |
| `ekos/crates/evals/src/bench/context.rs` | Catalogue through `Db`, `ProfileSql`, `Quotes` |
| `ekos/crates/evals/src/bench/{bird,suite,mod,data_signals}.rs` | Dialect-aware prepare / extract / prompt / checks; `[postgres]`; `open_database` |
| `ekos/crates/evals/Cargo.toml`, `ekos/Cargo.lock` | `postgres`, `ekos-plugin-sql-dialect-postgres` |
| `ekos/crates/evals/tests/bird_pg_live.rs`, `bench_fixture.rs` | Live suite; `connection()` now returns a `Result` |
| `ekos/crates/cli/src/commands/{eval_bench,sql_check}.rs` | `open_database`; data signals refused on PostgreSQL; `DbProbe` |
| `evals/bench/bird-mini-dev-pg/` | Suite and Sonnet cell |
| `docs/REFERENCE.md`, `CHANGELOG.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | BIRD on PostgreSQL |
