# RFC 0272 — BIRD on MySQL

**Status:** Accepted (2026-12-02)
**Builds on:** RFC 0271 (BIRD on PostgreSQL), RFC 0240 (benchmark adapters, BIRD)

## 1. Problem

BIRD Mini-Dev 1024 is published in three editions: SQLite, MySQL and PostgreSQL. Each has the
same 500 questions and its own gold SQL. After RFC 0271, `ekos eval bench` runs two of them, and
the person asked for the third.

## 2. Design

The same shape as RFC 0271. Only the engine differs.

### 2.1 The data: one database per BIRD database, a SELECT-only user

The dump (`MINIDEV_mysql/BIRD_dev.sql`, MySQL 8.4) puts all 75 tables in one database. The
package's loader (`ekos-text2sql-bird/mysql/load-minidev.sh`) does three things:

- restores the dump into `bird`;
- `RENAME TABLE`s each table into a database named after its BIRD database, with the same mapping
  as RFC 0271: one `database_description/<table>.csv` per table;
- creates `bird_reader` with `SELECT` on those databases only.

**`lower_case_table_names=1` is required.**
- The dump names tables in mixed case (`Patient`, `lapTimes`).
- BIRD's setup ran on macOS, where table names compare case-insensitively; MySQL on Linux compares
  them case-sensitively unless the server was initialised with that setting.
- The loader refuses a server with the value 0.

**Checked:** 497 of 500 gold queries run as `bird_reader`.
- Two (327, 329) fail only when the connection is `latin1`. They use
  `COLLATE utf8mb4_bin`, and pymysql connects in `utf8mb4`, so EKOS sets `NAMES utf8mb4`. Both
  then run.
- Question 486's gold query takes 59 s on this machine, past the official 30 s limit. Like the 3
  such dev questions, it cannot be scored.

### 2.2 Suite

```toml
dialect = "mysql"
[mysql]
url-env = "EKOS_BIRD_MYSQL_URL"      # mysql://bird_reader:…@host:port — the value is never written
```

`[postgres]` and `[mysql]` share one type, `ServerSpec` (`PostgresSpec` stays as an alias). New
suite: `evals/bench/bird-mini-dev-mysql`.

### 2.3 Engine

`myexec::MyDb` is built like `pgexec::PgDb`: one thread owns a `mysql` (crate) connection.

The session:
- `USE <db_id>`;
- `SET NAMES utf8mb4`;
- `SET SESSION TRANSACTION READ ONLY`;
- `time_zone = '+00:00'`;
- `max_execution_time` per query (error 3024 → `Timeout`).

The user check reads `SHOW GRANTS`. Anything other than `SELECT` and `USAGE` (a role grant
included) refuses the connection.

The catalogue comes from `information_schema`: `TABLES`, `COLUMNS` with `COLUMN_TYPE`,
`KEY_COLUMN_USAGE` for the primary key and the foreign keys.

**The probe does not wrap the query.** A derived table with two columns of one name is an error in
MySQL, and a join selecting `a.id, b.id` has two. The query runs as written, after
`guard::single_select`, and reading stops after the rows wanted.

### 2.4 Cells compared as pymysql compares them

pymysql reads over the text protocol and converts by column type. EKOS reads the same way.

| MySQL type | pymysql | `Cell` |
|---|---|---|
| `TINYINT` … `BIGINT`, `YEAR` | `int` (a `tinyint(1)` too: no bool) | `Int` |
| `DECIMAL` | `Decimal` | normalised text → `pgexec::decimal_cell` (RFC 0271's rule) |
| `FLOAT`, `DOUBLE` | `float(text)` | the text parsed as `f64` |
| `DATE` / `DATETIME`, `TIMESTAMP` / `TIME` | `date` / `datetime` / `timedelta` | `Date` / `Timestamp` / `Time`; the fraction written with six digits or none |
| binary character set, `BIT` | `bytes` | `Blob` |
| other text | `str` | `Text` |

### 2.5 Profiles, prompt and checks

- **Profile SQL** has a MySQL arm. MySQL's default collation compares text case-insensitively, so
  distinct values and distinct counts use `CAST(x AS CHAR) COLLATE utf8mb4_bin`. They are then
  counted as SQLite and PostgreSQL count them.
- **Raw DDL** is written from the catalogue, as for PostgreSQL.
- **The prompt** names `MySQL`, the baseline's word, and quotes with backticks.
- **The checks** use the `mysql` dialect plugin.

### 2.6 Not in scope

- RFC 0252 data signals; a cell asking for them is refused, as on PostgreSQL.
- MariaDB as the server. Its client is fine: the BIRD image's Debian `default-mysql-client` loads
  MySQL 8.4.

## 3. The package

- `mysql/load-minidev.sh`, `mysql/minidev.sh`.
- `docker-compose.mysql.yml`: `mysql:8.4` started with `--lower-case-table-names=1`.
- `sqlite/minidev.sh`: the SQLite edition, no server.
- `fetch-minidev.sh <edition>` for all three editions.
- `run.sh` takes `MYSQL_URL`.
- The image installs the MySQL client.

## 4. Tests

- **Unit:** grant parsing; text-protocol decoding; decimal normalisation.
- **Live:** `tests/bird_mysql_live.rs` with `EKOS_BIRD_MYSQL_ADMIN_URL`.
  - The administrator is refused.
  - The catalogue.
  - Distinct text counted byte for byte (`'retail'` ≠ `'Retail'`).
  - Sentinels, list columns, the value index.
  - `DECIMAL` / `FLOAT` / `tinyint(1)` / `DATETIME(3)` cells.
  - `AVG` of integers as `Decimal` 87.5 = 87.5.
  - A utf8mb4 collation accepted.
  - A write refused; a timeout; the probe with duplicate column names.
- **End to end:** `prepare` of `bird-mini-dev-mysql` against the loaded server, then a local-model
  sample.
