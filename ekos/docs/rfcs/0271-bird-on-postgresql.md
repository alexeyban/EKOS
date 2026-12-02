# RFC 0271 — BIRD on PostgreSQL

**Status:** Accepted (2026-12-02)
**Builds on:** RFC 0240 (benchmark adapters, BIRD), RFC 0241 (text-to-SQL quality), RFC 0242/0243
(checks, agent, dialect facts), RFC 0244 (BIRD-Test submission package)

## 1. Problem

`ekos eval bench` runs BIRD on SQLite only. `BirdAdapter::prepare` refuses any other suite dialect
(RFC 0240 §2.7 said "the PostgreSQL variant later"). Every step that touches data goes through one
SQLite connection, `sqlexec::Db`:

- the catalogue (`sqlite_master`, `PRAGMA table_info` / `foreign_key_list`);
- the column profiles and the value index (`typeof`);
- the agent's probes (`SqliteProbe`);
- the scorer.

BIRD Mini-Dev ships a PostgreSQL edition: 500 questions with PostgreSQL gold SQL, and a `pg_dump`
of the same data. A PostgreSQL run measures what EKOS adds on the engine most of its users run,
with that engine's own dialect facts (NULLs sort last, `::` casts, strict typing). The person who
asked for it wants Claude Sonnet 5.5 on Mini-Dev PostgreSQL, run through the
`ekos-text2sql-bird` package.

## 2. Design

### 2.1 The data: one schema per BIRD database, a read-only role

The dump restores all 75 tables into `public` of one database. The official evaluator connects to
that database and runs pred and gold unqualified. EKOS does not load data: loading is the
package's script (`ekos-text2sql-bird/pg/load-minidev.sh`). That script:

1. restores the dump as published;
2. moves each table into a schema named after its BIRD database. The mapping is read from the
   package's own `dev_databases/<db_id>/database_description/<table>.csv`: 75 files for 75
   tables, one to one;
3. creates `bird_reader`, a role with `SELECT` on those schemas and nothing else (no `CREATE`, no
   `TEMP`, `default_transaction_read_only = on`).

EKOS connects as `bird_reader` with `search_path = <db_id>`. The gold SQL names no schema, so it
runs unchanged. Checked: all 500 gold queries ran with no error and no empty result. Each question
sees only its own database's tables, as on SQLite.

### 2.2 Suite

```toml
dialect = "postgres"
[postgres]
url-env = "EKOS_BIRD_PG_URL"     # postgresql://bird_reader:…@host:port/bird — the value is never written
```

- `[databases]` stays the Mini-Dev archive.
- For a PostgreSQL suite, `prepare` extracts only `database_description/*.csv` and never a
  `.sqlite`.
- The questions are `mini_dev_postgresql.jsonl` at the same pinned Hugging Face revision as the
  SQLite suite.
- New suite: `evals/bench/bird-mini-dev-pg`, with the same split seed and fraction as
  `bird-mini-dev`.

### 2.3 `Db` gets a second engine

`sqlexec::Db` becomes one type over two engines, `Sqlite` (unchanged) and `Postgres`.

The PostgreSQL engine:

- **Thread:** one worker thread per database owns a `postgres::Client`, because the driver panics
  inside an async runtime (RFC 0243 §5). Calls are sent as closures.
- **Session settings:**
  - `search_path` = the db_id;
  - `default_transaction_read_only = on`;
  - `TimeZone = UTC`, so timestamp text is the same on every machine;
  - `statement_timeout` = the cell's limit, set per query.
- **Refusal:** the engine refuses to open when the role can write (table `INSERT/UPDATE/DELETE/
  TRUNCATE` or schema `CREATE`), the same rule as RFC 0243's probe.
- **Catalogue:** read from `pg_catalog`, limited to the schema: tables by name, columns by
  `attnum` with `format_type`, the primary-key position, foreign keys from `pg_constraint`.
- **Raw DDL:** for `raw-ddl` cells, synthesised from that catalogue, since PostgreSQL stores no DDL
  text.

What callers reach:

- `Db::query`, `Db::time` and the probe work on both engines;
- `Db::connection()` (the rusqlite handle) returns an error for PostgreSQL;
- the catalogue moves into `Db::tables` / `columns` / `foreign_keys`, so `SchemaInfo`,
  `project_schema`, `sqlgen_schema` and `raw_ddl` serve both engines.

Profiles and the value index run their statistics through `Db::query` with per-engine SQL. The
SQLite SQL text stays byte-identical, so existing profiles, prompts and cache keys do not move.
On PostgreSQL:

- "text" and "numeric" come from the declared type, since there is no `typeof`;
- distinct values are ordered `COLLATE "C"`, to match SQLite's binary order.

### 2.4 Cells compared as psycopg2 compares them

The official scorer:

- runs both queries through psycopg2;
- `fetchall()`s each result;
- compares `set(pred) == set(gold)` with Python equality and hashing.

The PostgreSQL decoder reproduces that:

| PostgreSQL type | psycopg2 value | `Cell` |
|---|---|---|
| `int2/4/8` | `int` | `Int` |
| `bool` | `bool` (`True == 1`) | `Int(1/0)` |
| `float8` | `float` | `Cell::real` (integral → `Int`) |
| `float4` | `float(text)`: PostgreSQL prints the shortest text, Python parses it | the `f32`'s shortest text parsed as `f64` |
| `numeric` | `Decimal`, equal to an `int` or `float` only when exactly that value | integral → `Int`; exactly a binary fraction → `Cell::real`; else `Decimal(normalised text)` |
| `text`, `varchar`, `bpchar`, `name` | `str` | `Text` |
| `date` / `time` / `timestamp` | `date` / `time` / `datetime`, never equal to a `str` or to each other | `Date` / `Time` / `Timestamp`, ISO text |
| `timestamptz` | aware `datetime`, equal by instant | `Timestamp`, UTC ISO text with `+00:00` |
| `bytea` | `memoryview` | `Blob` |
| other | — | an execution error naming the type (none occurs in Mini-Dev) |

- Soft-F1 and R-VES are computed on these rows as on SQLite.
- The official scorer runs pred and gold on one connection, so a pred error also fails the gold
  query. It scores 0 either way; here the pred error is recorded and the gold query runs alone.

### 2.5 Prompt and checks

- The prompt's `{engine}` is `PostgreSQL`, the official baseline's word for that edition.
- The checks and the agent use the `postgres` dialect plugin: its `facts()` and
  `sqlparser_dialect()`, the same as `ekos sql check --database <pg>`.
- Every query the model asks to run passes `guard::single_select` before it reaches the server.
- The project source is the same `schema.sql` (DDL + `COMMENT ON COLUMN` from the dictionary),
  read with the `postgres` dialect rule it already uses.

### 2.6 Not in scope

- RFC 0252 data signals on PostgreSQL. `prepare` skips them, and a cell with `data-signals = true`
  on a PostgreSQL suite is refused.
- MySQL.
- `bird-dev` on PostgreSQL: BIRD publishes no PostgreSQL edition of the full dev set.

## 3. The package (`ekos-text2sql-bird`)

- `pg/load-minidev.sh` (§2.1).
- `docker-compose.pg.yml`: a `postgres:16` service, plus the image running the loader and then
  `run.sh`.
- `run.sh` takes `PG_URL` and writes a `dialect = "postgres"` suite.
- `cells/k2-sonnet-anthropic.toml`: the K2 method, Claude Sonnet 5.5 through Anthropic's API, with
  a spending cap.
- The image pins the EKOS release that contains this RFC.

## 4. Tests

- **Unit, no server:**
  - numeric decoding: exact binary fractions, `1.50` = `1.5`, `0.1` stays a `Decimal`;
  - `float4` shortest text;
  - the suite refusing a missing `url-env`;
  - the allowlist taking no `.sqlite` for a PostgreSQL suite;
  - the SQLite profile SQL unchanged (the existing profile tests).
- **Live, `EKOS_BIRD_PG_URL` set:**
  - a writable role is refused;
  - catalogue, profile and value index on a two-table fixture;
  - the decoder against psycopg2's equalities;
  - a timeout is reported as `Timeout`;
  - the probe refuses a non-SELECT.
- **End to end:** `prepare` on `bird-mini-dev-pg` against the loaded server, then a 20-question
  run.

## 5. Cost

The run calls a metered model. The person approved a $30 cap for the full 500 questions with
Sonnet 5.5 (≈ $0.048 per question measured on dev, so about $24), and `budget-usd` enforces it.
