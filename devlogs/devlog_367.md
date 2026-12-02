# Devlog 367 — BIRD on MySQL (RFC 0272)

**Date:** 2026-12-02
**PRs:** none (pushed to `main`); ekos-text2sql-bird pushed to `main`
**Branch:** main

---

## Summary

The person asked for MySQL and SQLite "query engines" next to RFC 0271's PostgreSQL. BIRD
Mini-Dev 1024 has three editions with the same 500 questions:

- **SQLite** already ran (suite `bird-mini-dev`); the BIRD package only lacked a Mini-Dev runner,
  which is now `sqlite/minidev.sh`.
- **MySQL** is new (RFC 0272): an engine in `ekos eval bench`, the suite `bird-mini-dev-mysql`, and
  a loader, driver and compose file in the package.

All three editions now run.

---

## RFC 0272 — BIRD on MySQL

### What was built

| Component | What |
|---|---|
| `evals/src/bench/myexec.rs` | `MyDb`: a thread per database; `SHOW GRANTS` check; the session settings; `information_schema` catalogue; text-protocol decoding as pymysql |
| `sqlexec.rs` | `Engine::Mysql`, `Dialect::Mysql` (`MySQL`, the `mysql` dialect plugin) |
| `context.rs` | MySQL arms of `ProfileSql`: distinct text with `COLLATE utf8mb4_bin`, `TRIM(x) = ''`, `CAST(MIN(…) AS DOUBLE)`; raw DDL from the catalogue in each engine's quoting |
| `pgexec.rs` | `normalise_decimal` (server decimal text → the form `decimal_cell` reads) |
| `suite.rs` | `ServerSpec` (`PostgresSpec` kept as an alias), `[mysql]` |
| `evals/bench/bird-mini-dev-mysql/` | Suite and a Sonnet 5.5 cell |
| `tests/bird_mysql_live.rs` | Live suite (`EKOS_BIRD_MYSQL_ADMIN_URL`) |
| ekos-text2sql-bird | `fetch-minidev.sh <edition>` (replaces `pg/fetch-minidev.sh`), `mysql/load-minidev.sh`, `mysql/minidev.sh`, `sqlite/minidev.sh`, `docker-compose.mysql.yml`, `MYSQL_URL` in `run.sh`, the `minidev-mysql` / `minidev-sqlite` entrypoint verbs, `default-mysql-client` in the image |

The MySQL session:

- `USE <db_id>`;
- `SET NAMES utf8mb4`;
- `READ ONLY`;
- `time_zone = '+00:00'`;
- `max_execution_time` per query.

### Checked

- The dump loads in 1 min 50 s, and 75 tables move into 11 databases.
- **497 of 500 gold queries** run as `bird_reader`:
  - 327 and 329 failed only because the shell client connected in `latin1`, and run under
    `utf8mb4`;
  - 486 takes 59 s, past the 30 s limit.
- **Writes are refused:** `DELETE` and `CREATE` are denied to the user.
- **The live suite passed on its first run**, including the `caching_sha2_password` login without
  TLS.
- **`prepare` of all 11 databases** is clean, and the leakage scan is clean.
- **An 8-question local-model run** (`qwen2.5-coder:3b`, free) went through the agent, the MySQL
  probes and the scorer. Its four execution errors were the model's wrong column names.

### Decisions

- **The probe does not wrap.** MySQL refuses `SELECT * FROM (<query>) x` when the query selects
  two columns of one name, which joins often do. The query runs as written, after the single-SELECT
  guard, and the reader stops after the rows wanted. Dropping the iterator reads the rest off the
  connection, and the time limit bounds that.
- **Text protocol, not prepared statements.** pymysql's `cursor.execute` uses the text protocol,
  and its conversions (`float(text)`, `Decimal(text)`) are what the scorer compares. Reading the
  same text gives the same values without guessing at a binary-to-text step.
- **Debian's MariaDB client in the image.** Checked against MySQL 8.4: it logs in with
  `caching_sha2_password` and loads the dump. No MySQL APT repository is needed.

---

## Knowledge Captured

- **`lower_case_table_names` can only be set when a MySQL data directory is created**, so a
  container must start with `--lower-case-table-names=1` from the first run. BIRD's MySQL dump
  names tables in mixed case, and its gold SQL was written on macOS, where names are
  case-insensitive.
- **A shell client's default character set changes the answers.** The MariaDB client connects in
  `latin1`, and `COLLATE utf8mb4_bin` is then invalid. Any loader or check script must pass
  `--default-character-set=utf8mb4` when it runs gold SQL.
- **MySQL counts distinct text case-insensitively** under the default `utf8mb4_0900_ai_ci`. A
  profile that should match SQLite's must collate as binary.
- **`AVG` of integers is a `DECIMAL` in MySQL** (`87.5000`), which pymysql returns as a `Decimal`.
  It still equals the float 87.5, because 87.5 is a binary fraction.
- A background `cd` inside `( … ) &` does not change the directory of the commands after it: the
  first `mkdir` of the suite landed under `ekos/`.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0272-bird-on-mysql.md` | The RFC |
| `ekos/crates/evals/src/bench/myexec.rs` | New: the MySQL engine |
| `ekos/crates/evals/src/bench/{sqlexec,context,pgexec,suite,bird,mod}.rs` | The MySQL engine wired in |
| `ekos/crates/evals/Cargo.toml`, the four `Cargo.lock`s | `mysql` 28 (`minimal-rust`, no TLS), `ekos-plugin-sql-dialect-mysql` |
| `ekos/crates/evals/tests/bird_mysql_live.rs` | Live suite |
| `evals/bench/bird-mini-dev-mysql/` | Suite and cell |
| `docs/REFERENCE.md`, `CHANGELOG.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | BIRD on MySQL |
