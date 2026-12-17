# RFC 0323 — MySQL and MariaDB: dialect, stored programs, DDL replay, schema history, live catalog

**Status:** Accepted (2026-12-17)
**Depends on:** RFC 0031 (dialect plugins), RFC 0146 (measured dialect, `COMMENT` as descriptions),
RFC 0163 (procedural IR), RFC 0176 (per-statement fallback), RFC 0210 (Oracle dialect and schema
history — the pattern followed here), RFC 0211 / 0235 (live catalogs), RFC 0243 (SQL checks)
**Program:** Stage 3.0 of the EKOS Data Platform program's Phase 3 (RFC 0299). Drafted as "RFC 0292"
in the Phase 3 plan; filed as 0323 because 0292–0298 were taken by the data-project docs RFCs.
**Companions:** RFC 0324 (PHP connector), RFC 0325 (Dolibarr reference estate), and in ekos-cdc
RFC 0306 (MySQL and MariaDB connector), which consumes the DDL-replay crate built here.

## 1. Problem, and the baseline

EKOS read MySQL through a thin plugin (`ekos-plugin-sql-dialect-mysql`, RFC 0031): `sqlparser`'s
`MySqlDialect` plus a line-based `DELIMITER` stripper. Nothing else was MySQL-aware. A MySQL estate
compiled into the ledger lost its stored programs, its schema history and every statement the base
grammar rejected. Two things depend on closing that gap: ekos-cdc's MySQL connector, which follows
table structure by replaying DDL from the binlog, and the Dolibarr reference estate (RFC 0325).

### 1.1 Corpus (decision M5 of the Phase 3 plan)

Pinned by `deploy/fixtures/mysql/corpus.sh`, fetched, never vendored:

| Corpus | Version | What it is |
|---|---|---|
| Dolibarr | 24.0.4 (`48656203`) | `htdocs/install/mysql`: 749 table and key scripts, 100 data scripts, 30 version-to-version migration scripts plus `repair.sql` — 881 files |
| Sakila | `sakila-db.tar.gz` (SHA-256 `7e4ca26e…`) | schema with 3 procedures, 3 functions, 6 triggers; data dump |
| employees | datacharmer/test_db `56a76a99` | MySQL files only: schema, partitioned schemas, checksum scripts, Sakila's MV variant |
| dumps | generated | `mysqldump` (MySQL 8.4) and `mariadb-dump` (MariaDB 11.4) of Sakila with routines, triggers and events: executable comments, `DEFINER=`, `;;` terminators |

### 1.2 Baseline under the old dialect (measured 2026-12-17, `mysql_census`)

| Corpus | Statements | Rejected | Causes, by count |
|---|---:|---:|---|
| Dolibarr | 56,752 | 801 (1.4 %) | `ALTER TABLE … DROP INDEX/KEY/FOREIGN KEY` 289; `DOUBLE(p,s)` / `FLOAT(p,s)` 267 in `ALTER` + 137 `CREATE TABLE`s lost; installer placeholders `__ENCRYPT('x')__` 115; the rest `CHANGE`, prefix lengths, multi-table `UPDATE` |
| Sakila | 151 | 35 (23 %) | every stored-program body split at its inner `;` |
| dumps | 830 | 48 (5.8 %) | the same, plus `GTID_PURGED`, `CREATE DATABASE` options, `SRID` |
| employees | 445 | 106 (24 %) | stored programs, client `source` lines, `@v :=`, `ALTER … PARTITION BY` |

Two causes hid more than the count shows. Dolibarr writes 271 statements behind installer
directives (`-- VMYSQL4.1 ALTER TABLE …`), which its `run_sql` un-comments on MySQL and every reader
treated as comments; and 38 Dolibarr `CREATE TABLE` statements were lost to `DOUBLE(24,8)`.

## 2. Design

### 2.1 `crates/mysqlpsm` (`ekos-mysqlpsm`): lexer, script, DDL rewrites, stored programs

- **`lex`** — MySQL tokens with byte spans: `'…'` and `"…"` strings with backslash escapes and doubled
  quotes, backtick names, `#` and `-- ` comments (`--` followed by whitespace; and a line *starting*
  `--word`, which the server would read as code but installers drop — Dolibarr writes
  `--Dictionary of …`), non-nesting `/* */`, executable comments `/*!50100 … */` read as code, `/*M! … */`
  as code under the `mariadb` flavour only, `@var` / `@@scope.var`, and the operators `:=`, `<=>`, `->>`.
  `mask_comments` is same-length.
- **`script`** — statements as the `mysql` client reads them: `DELIMITER` (any terminator, also
  inside `mysqldump`'s executable comments), `source` lines as client commands, and Dolibarr's
  `-- VMYSQL…` markers as whitespace. `same_length` gives the text a grammar reads, every offset kept.
- **`ddl::rewrite`** — line-preserving rewrites for `sqlparser` 0.53, one per measured cause:

  | Form | Rewrite |
  |---|---|
  | `DOUBLE(24,8)`, `FLOAT(6,2)`, `REAL(p,s)` | `(p,s)` blanked; the type as written is kept by `create_tables` |
  | `ALTER TABLE t DROP {INDEX\|KEY\|FOREIGN KEY} x` | `DROP CONSTRAINT x` |
  | `__ENCRYPT('x')__` (installer placeholders) | markers blanked, the argument kept |
  | `@v := e` in a query; `SET @v := x` | the assignment blanked; `:=` as `=` |
  | `CREATE ALGORITHM=… DEFINER=… SQL SECURITY … VIEW` | the clauses blanked |
  | `DROP INDEX i ON t` | `ON t` blanked |
  | index prefix lengths `KEY k (col(255))` | `(255)` blanked |
  | `ALTER TABLE … MODIFY c VARCHAR(20) COLLATE x` | the clause blanked |
  | multi-table `UPDATE a, b SET` | the comma written `CROSS JOIN` |
  | `SRID 0`, `BINARY` after a character type, `CREATE DATABASE` options | blanked |

  `is_dump_control` names statements without schema (`LOCK TABLES`, `SET @@GLOBAL.GTID_PURGED`,
  `ALTER TABLE t DISABLE KEYS`), which the dialect blanks. What a rewrite removes that carries meaning
  is read from the raw text first (`create_tables`, §2.3).
- **`parse`** — procedures, functions, triggers and events into RFC 0163's `ProcedureIr`
  (`language: "mysql"`), with their own statement reader; the table of constructs is in the module
  documentation. One IR addition: `LoopKind::Repeat { until }` for `REPEAT … UNTIL`, which is not a
  `While` with the condition negated (the body runs first). A handler is an `ExceptionHandler` of its
  block whose first condition is the action (`CONTINUE`, `EXIT`, `UNDO`). Anything not recognised is
  `Unrecovered` with the reason — never dropped.

### 2.2 The dialect (`plugins/sql-dialect-mysql`)

`preprocess` reads the script with `ekos-mysqlpsm`, blanks each stored program (read by the pass of
§2.4) and each dump-control statement, and rewrites the rest one statement at a time. Registered as
`mysql` and `mariadb` (`MySqlDialectParser::MYSQL` / `MARIADB`); they differ only in `/*M! */`.

### 2.3 What a `Table` records for MySQL

`SqlAnalyzerPass` (for `mysql` / `mariadb` files) reads every `CREATE TABLE` a second time with
`ddl::create_tables` and adds: on the table `engine`, `charset`, `collation`, `row_format`,
`partitioning`; on each `columns` entry `declared_type` as written (`double(24,8)`,
`int(10) unsigned zerofill`, `enum('a','b')`), `unsigned`, `zerofill`, `charset`, `collation`, `values`
of an `ENUM` / `SET`, `default`, `on_update`, `generated`, `auto_increment`. Table and column
`COMMENT '…'` clauses are descriptions cited at the statement, as `COMMENT ON` is (RFC 0146). Pass
version `v8`.

### 2.4 Stored programs (`MySqlAnalyzerPass`, `mysql_footprint`)

Every routine is written through `recover_parsed_routines`, so MySQL routines are the same
`Procedure` / `ProcedureStatement` objects as PL/pgSQL, PL/SQL and T-SQL ones. Footprints parse each
statement with `MySqlDialect` after `ddl::dml_for_parser`; a user variable is not a relation. A
trigger is a `Procedure` plus a `Trigger` (`level: ROW`, `order` for `FOLLOWS` / `PRECEDES`); an
event is a `Procedure` plus a `Custom("ScheduledEvent")` (one registry row, keyed by file and name)
with its schedule. A routine's `COMMENT` is its description; `routine_kind`, `definer` and
`characteristics` are recorded.

### 2.5 Schema history

`SchemaHistoryPass` accepts scripts named by the releases they migrate between
(`19.0.0-20.0.0.sql`, as Dolibarr names them): the release is the target version, `from_release`
the source, `order` a zero-padded key so `3.2.0` sorts before `10.0.0`, and there is no `applied_at`
(the name carries no time). For MySQL files statements are split by the MySQL scanner and the
classifier reads backtick names and backslash escapes correctly. MySQL's `CHANGE [COLUMN] old new
def` is a `rename_column` (when renamed) plus a `modify_column`.

### 2.6 DDL replay (`crates/ddl-replay`, `ekos-ddl-replay`)

A `TableModel` holds databases, tables, ordered columns and keys, and applies DDL one statement at
a time with the rules the server applies silently: `FIRST` / `AFTER`; character sets inherited from
column, table, database and server, with each server's default collations (MySQL 8:
`utf8mb4_0900_ai_ci`; MariaDB 11.4: `utf8mb4_uca1400_ai_ci` through `character_set_collations`);
aliases and defaults (`BOOL` → `tinyint(1)`, `DECIMAL` → `(10,0)`, `NATIONAL VARCHAR` → `utf8mb3`,
`SERIAL`, `FLOAT(p>24)` → `double`, `CHARACTER SET binary` → binary types, MariaDB `JSON` →
`longtext` in `utf8mb4_bin`); primary-key columns `NOT NULL`; `CHANGE` / `MODIFY` restating a whole
column; `CONVERT TO CHARACTER SET` growing text types to keep their length in characters; unnamed
keys named as the server names them. `ReplayError::Unparsed` marks the tables a statement names as
of unknown shape; `NeedsCatalog` for `CREATE TABLE … SELECT`. The contract with ekos-cdc is in the
crate documentation; a `ModelSnapshot` round-trips through serde. No dependency on the ledger.

### 2.7 Live catalog (`plugins/mysql`, `ekos-plugin-mysql`)

`[[databases]] kind = "mysql"` (`mariadb` is an alias; the server's version tells them apart;
`connect` is `host[:port]`, `owners` are databases). One read-only session: `START TRANSACTION READ
ONLY`, always rolled back, in UTC, with `max_execution_time` / `max_statement_time` and a lock wait
limit. The catalog comes from `information_schema` (tables, columns with `COLUMN_TYPE`, views, keys,
checks — MariaDB's own form —, foreign keys, routines, triggers, events) and each routine's and
event's `SHOW CREATE`; a trigger is written from `information_schema.TRIGGERS`. What is read is
reconciled against the census; the write check reads `SHOW GRANTS` (any privilege that changes data
or definitions, `EXECUTE` included, or a role, is writing).

**What a read-only user cannot see.** MySQL lists a trigger only to a user with the `TRIGGER`
privilege and an event only to one with `EVENT` — rights that also create them — and the census
counts through the same view, so it cannot tell. The reading names what the grants hide
(`not_visible`), and `ekos database test` prints it; it is never left silent.

Recovery: `CatalogDialect::MySql` (`MySqlCatalog` registry row); routines, triggers and events go
through the stored-program reader (`recovery/src/mysql_routines.rs`), a definition the user may not
read stays a `Procedure` at signature fidelity; views are re-headed (`CREATE VIEW` + the catalog's
query) and read with the MySQL dialect. The catalog's `charset`, `collation` and `on_update` reach
the `Table` columns.

Profiling and the data signals (RFC 0252) gained `Flavor::MySql`: backtick names, `CAST(… AS CHAR)`,
`DATE_FORMAT`, `CHAR_LENGTH`, `REGEXP` (MariaDB has no `REGEXP_LIKE`), `CONCAT` (`||` is `OR`), and
no empty-versus-blank count (PAD SPACE collations compare `'   '` equal to `''`). `ekos sql check
--database` probes through the same session, with the entry's first database as the default.

### 2.8 Canonical form and lakehouse source

`migrate-validate/src/mysql.rs` is MySQL's canonical form (`Dialect::Registered(&MYSQL)`): every
value `utf8mb4` with `utf8mb4_bin`, **no backslash anywhere in the SQL text** (`CHAR(92)`: in the
default `sql_mode` `'\N'` reads as `N`), `CONCAT` for joins, `SHA2`, `CONV` for the 60-bit prefix,
`DATE_FORMAT(… '%f')` for time stamps in the UTC session. One fixture is unmapped with its reason:
MySQL drops a `CHAR`'s trailing spaces when it reads it.

ekos-lakehouse: `SourceEngine::MYSQL` (`mysql`, alias `mariadb`), `MySqlSpec` with the type map of
the Phase 3 plan (`typemap_mysql.rs`; a `YEAR` the connector reads as a date lands as `year(c)`,
spatial types as their bytes, a `TIMESTAMP` the MariaDB connector reads without its zone is read as
UTC), `source_mysql.rs`, and the `mysql` provider. A column the server maintains with `ON UPDATE
CURRENT_TIMESTAMP` is the update proof a trigger is elsewhere: declared as a watermark, its table
loads incrementally. Reconciliation quotes the source table in the source's dialect.

## 3. Results (2026-12-17)

| Corpus | Before | After |
|---|---|---|
| Dolibarr, statements rejected | 801 of 56,752 | **0** of 57,023 (the `-- VMYSQL` statements are now read) |
| Dolibarr `tables/` | — | 749 files, 410 tables = the 410 `CREATE TABLE` statements |
| Dolibarr migrations | not history (no timestamp names) | 30 change sets, **4,730 changes, 0 unrecognised**, 5,664 data statements |
| Sakila | 35 of 151 rejected | 0 rejected; 12 routines (3 procedures, 3 functions, 6 triggers) all at statement fidelity |
| dumps (MySQL 8.4 + MariaDB 11.4) | 48 of 830 rejected | 0 rejected; 24 routines at statement fidelity |
| employees | 106 of 445 rejected | 5 rejected, all named gaps (§4) |

Through the binary, a scratch project on Dolibarr's `install/mysql` (`init --detect` picks `mysql`)
compiles to 5,402 objects; commit links 4,561 of 4,730 schema changes to their tables (146 name
tables the latest schema no longer has).

**DDL replay against live servers** (`tests/live.rs`, `EKOS_MYSQL_LIVE=1`): 8 seeded random
sequences per server — creates, every `ALTER` action, renames, `LIKE`, drops, conversions — 462
statements on MySQL 8.4 and 463 on MariaDB 11.4, the model equal to `information_schema` after every
one; Sakila's schema and Dolibarr's whole installer (410 tables, 1,417 statements) replayed and
equal on both. The first runs found two model errors, both fixed: `NATIONAL VARCHAR` takes
`utf8mb3`, and a `--Dictionary` line is a comment for an installer.

**Live catalog** (Sakila, `ekos_ro`): census = compiled on both servers (MySQL 16 tables, 7 views,
6 routines; MariaDB 15 / 4 / 6 — what MariaDB accepted from Sakila's MySQL-8 script); 12 routines
at statement fidelity, 66 statements; triggers and events reported as not visible to `ekos_ro`. The
dialect's facts and generation notes hold on both servers (`plugins/sql-dialect-mysql/tests/facts.rs`).

**Canonical form:** the conformance kit passes on MySQL 8.4 and MariaDB 11.4 — 30 cases, hashes and
buckets (`plugins/mysql/tests/live.rs`).

**Lakehouse (Sakila through Trino 483):** `lakehouse plan` 16 tables, 0 refused, 15 incremental by
`last_update` (the server maintains it), 1 full; bronze loaded (47,268 rows); `lakehouse reconcile`
16 of 16 green with the control fired on MySQL (MySQL connector) and on MariaDB (MariaDB connector).
After an update and a delete at the source and an incremental load, both tables stay green.

## 4. Named gaps

- `ALTER TABLE t PARTITION BY …` (4 statements in employees) and a table-option-only
  `ALTER TABLE t ENGINE=InnoDB` (1): rejected by the grammar, kept as `SQL005` gaps with file and
  line; schema history still classifies them from tokens.
- DDL replay is tested on MySQL 8.4 and MariaDB 11.4; 8.0 and 10.11 are not yet run.
- A migration chain from Dolibarr 3.0 to 24 cannot be replayed on an empty server (the oldest script
  assumes a 2.x schema); the live corpus test replays the installer instead.
- `sql_mode` per path (`ANSI_QUOTES`) is not configurable: scripts are read in MySQL 8's default mode.
- Triggers and events of a live database are invisible to a read-only user (MySQL requires
  `TRIGGER` / `EVENT` to list them); reported, not worked around.
- No TLS on the live connection yet (the `mysql` crate's `minimal-rust` build); usage statistics
  (`performance_schema`) are not read; `CHECK (c IN (…))` value lists are not read.
- A `TIMESTAMP` through Trino's MariaDB connector is read as UTC, right only for a server in UTC.

## 5. Status

| Milestone | State |
|---|---|
| M0 baseline, corpus pinned | done (§1) |
| M1 corpus parses, `Table` attributes | done (§3) |
| M2 DDL replay, both live tests | done (§3); crates.io publication with the next release |
| M3 stored programs, triggers, events, schema history | done |
| M4 live catalog, probes, facts | done (§2.7, §3) |
| M5 lakehouse source with scheduled loads, reconciliation green | done on Sakila, MySQL and MariaDB (§3); Dolibarr with RFC 0325 |
| M6 docs, devlog | devlog_408; the MySQL estate demo is RFC 0325's |
