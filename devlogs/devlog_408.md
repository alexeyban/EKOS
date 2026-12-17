# Devlog 408 — MySQL and MariaDB in EKOS core: dialect, stored programs, DDL replay, live catalog, lakehouse source

**Date:** 2026-12-17
**PRs:** direct to main (EKOS, ekos-lakehouse)
**Branch:** main → main

---

## Summary

Stage 3.0 of the Data Platform program's Phase 3 (RFC 0323, drafted as "RFC 0292"): MySQL and
MariaDB reach the level Oracle and PostgreSQL have. A MySQL script is read as the `mysql` client reads
it, every statement the base grammar rejected in the measured corpus is either rewritten line for
line or named as a gap, stored programs become statements in the shared procedural IR, Dolibarr's
version-pair migration scripts become schema history, a new DDL-replay crate follows table structure
statement by statement exactly as the server does (proved against `information_schema` on live MySQL
8.4 and MariaDB 11.4), the live catalog is read through a read-only session, and MySQL is the fourth
built-in ekos-lakehouse source engine with its own canonical form. Sakila loads into bronze and
reconciles 16 of 16 green on both servers.

---

## RFC 0323 — MySQL and MariaDB

### Problem / motivation
The `mysql` dialect was `sqlparser`'s grammar plus a line-based `DELIMITER` stripper. A MySQL estate
lost its stored programs and its schema history; Sakila lost 23 % of its statements because every
routine body was split at its inner `;`. ekos-cdc's MySQL connector needs to follow table structure
by replaying DDL from the binlog, and the Dolibarr reference estate (RFC 0325) needs the whole
estate compiled. Measured first (`mysql_census`): Dolibarr 24.0.4, 801 of 56,752 statements rejected,
38 `CREATE TABLE`s lost to `DOUBLE(24,8)`, 271 statements hidden behind `-- VMYSQL…` directives.

### What was built
| Piece | Where |
|---|---|
| Lexer: backslash escapes, backticks, `#` / `-- ` comments, executable comments `/*!50100 */`, `/*M! */` for MariaDB | `crates/mysqlpsm/src/lex.rs` |
| Script reader: `DELIMITER` (also inside `mysqldump`'s executable comments), `source` lines, Dolibarr's `-- VMYSQL` markers | `crates/mysqlpsm/src/script.rs` |
| Line-preserving DDL rewrites (one per measured cause), dump-control statements, `CREATE TABLE` attributes | `crates/mysqlpsm/src/ddl.rs` |
| Procedures, functions, triggers, events → `ProcedureIr` (`LoopKind::Repeat` added) | `crates/mysqlpsm/src/parse.rs`, `tests/parse.rs` |
| `mysql` / `mariadb` dialects on the scanner | `plugins/sql-dialect-mysql` |
| `MySqlAnalyzerPass`, MySQL footprints, `ScheduledEvent`, table/column attributes and `COMMENT` descriptions | `recovery/src/mysql_{analyzer,footprint}.rs`, `sql_analyzer.rs`, `sql_comments.rs` |
| Version-pair migration scripts, `CHANGE COLUMN`, MySQL statements in schema history | `recovery/src/schema_history.rs` |
| DDL replay: a table model with the server's silent rules, live property and corpus tests | `crates/ddl-replay` |
| Live catalog, profile, probe, reader: `[[databases]] kind = "mysql"` | `plugins/mysql`, `recovery/src/mysql_routines.rs` |
| `Flavor::MySql` in profiling, signals, overlap, probes, conventions | `observation-sdk` |
| MySQL's canonical form | `migrate-validate/src/mysql.rs` |
| Test bed, corpus and fixture scripts | `docker-compose.mysql.yml`, `deploy/fixtures/mysql/{load,corpus}.sh` |
| ekos-lakehouse: `SourceEngine::MYSQL`, `MySqlSpec`, type map, source, provider, `ON UPDATE` as update proof, source-dialect quoting in reconcile | `bronze/src/{engine,typemap_mysql,mode}.rs`, `lakehouse-ext/src/{source_mysql,engines,settings,reconcile}.rs` |

### Measured
| Corpus | Before | After |
|---|---|---|
| Dolibarr statements rejected | 801 of 56,752 | 0 of 57,023 |
| Dolibarr `tables/` | — | 410 tables = 410 `CREATE TABLE` |
| Dolibarr migrations | not history | 30 change sets, 4,730 changes, 0 unrecognised |
| Sakila | 35 of 151 rejected | 0; 12 routines at statement fidelity |
| `mysqldump` (8.4 + 11.4) | 48 of 830 rejected | 0; 24 routines at statement fidelity |
| employees | 106 of 445 | 5, all named gaps (`ALTER … PARTITION BY`, `ALTER … ENGINE`) |

DDL replay: 462 (MySQL) and 463 (MariaDB) random statements, Sakila's schema and Dolibarr's installer
(410 tables, 1,417 statements) — equal to `information_schema` after every statement. Live catalog:
census = compiled on both servers. Canonical form: conformance kit 30 of 30 cases on both.
Lakehouse: plan 16/16 (15 incremental by `last_update`), bronze 47,268 rows, reconcile 16/16 green
with the control on MySQL and on MariaDB, still green after an update and a delete at the source.

### Decisions
- **Its own front end, the shared IR.** MySQL's SQL/PSM is not an Ada descendant; a separate reader
  produces RFC 0163's `ProcedureIr` so lineage, docs, MCP and the console need nothing new. One IR
  addition, `LoopKind::Repeat`: a `REPEAT … UNTIL` runs its body first, so it is not a negated `While`.
- **Measure, then rewrite.** Every rewrite exists because the corpus counted its cause; the rest are
  named gaps with file and line. Meaning a rewrite removes (`double(24,8)`, `ENUM` values, character
  sets, `ON UPDATE`) is read from the raw text by `ddl::create_tables` first.
- **The DDL-replay crate parses with its own token reader, not `sqlparser`.** The contract is equality
  with the server's catalog after every statement, so the model encodes the server's rules directly
  (charset inheritance with each server's default collations, aliases, `CHANGE` restating a column,
  `CONVERT TO` growing text types) and was tested against the servers, not against a grammar.
- **Triggers and events a read-only user cannot see are reported, not worked around.** MySQL lists
  them only to a user with `TRIGGER` / `EVENT`, which also create them.
- **`ON UPDATE CURRENT_TIMESTAMP` is the update proof.** On PostgreSQL and Oracle a watermark is
  proved by a trigger that assigns it; on MySQL the server itself does, with nothing to read.

---

## Knowledge Captured

- **`--word` at the start of a line is code to the MySQL server and a comment to installers.**
  Dolibarr writes `--Dictionary of …`; the server rejects it, Dolibarr's `run_sql` drops every line
  starting with `--`. The lexer follows the installers for a line-initial `--` before a letter, and
  the server for `--1` (an expression).
- **Read a script's units from the text as written, not from its same-length copy.**
  `same_length` blanks `DELIMITER` lines, so splitting the copy splits every routine at its first `;`.
  The bug passed every unit test and showed only on the real Sakila file.
- **MySQL hides triggers and events from a read-only user** (`information_schema.TRIGGERS` and
  `EVENTS`, `SHOW TRIGGERS`), and the census cannot count what it cannot see.
- **No backslash in MySQL SQL text you generate.** With backslash escapes on (the default), `'\N'` is
  `N`; `CHAR(92 USING utf8mb4)` is the same in every `sql_mode`. `||` is `OR`; join with `CONCAT`.
- **Trino reads MySQL's `YEAR` as a `date` and `SET` as a padded `char(n)`**; the MariaDB connector
  reads `TIMESTAMP` as a zoneless `timestamp(n)` holding the server's wall-clock time — casting it to
  `timestamp with time zone` applies Trino's own zone (an hour off here).
- **A live test must never reuse a fixture's database name.** The DDL-replay corpus test dropped and
  recreated `sakila` from the schema alone, emptying the fixture; it now works in
  `ddl_replay_sakila`.
- **Sonar S3776 on a hand-written parser:** split by construct (one function per `ALTER` verb, per
  attribute group, per header kind) before the first push, not after.
- **`ekos recover` on a project without `[llm]` calls the model** when `ANTHROPIC_API_KEY` is
  exported: the scratch Dolibarr compile made 29 SQL-enrichment calls (all refused, invalid key). Unset
  the key for every pipeline run.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/mysqlpsm/` | New: lexer, script reader, DDL rewrites and attributes, stored-program parser, census example, tests |
| `ekos/crates/ddl-replay/` | New: table model, replay, snapshot; pure and live tests |
| `ekos/plugins/mysql/` | New: live catalog, session, profile, probe, reconciliation reader; live tests |
| `ekos/plugins/sql-dialect-mysql/` | Preprocess on the scanner, `mariadb`, census/preprocess examples, live facts test |
| `ekos/crates/recovery/src/{mysql_analyzer,mysql_footprint,mysql_routines}.rs` | New passes and catalog routines |
| `ekos/crates/recovery/src/{sql_analyzer,sql_comments,schema_history,plpgsql_analyzer,oracle_catalog_analyzer}.rs` | MySQL attributes, comments, history, `Lang::MySql`, `CatalogDialect::MySql` |
| `ekos/crates/observation-sdk/src/*.rs` | `Flavor::MySql` |
| `ekos/crates/migrate-validate/src/mysql.rs` | MySQL canonical form and literals |
| `ekos/crates/compiler-core/src/config.rs` | `DatabaseKind::Mysql` (alias `mariadb`) |
| `ekos/crates/cli/src/{app,commands/*}.rs` | Build observer, `database add/test`, `sql check`, profile, relationships, recover summary |
| `ekos/crates/plpgsql/src/ir.rs`, `migrate-logic/src/invention.rs` | `LoopKind::Repeat` |
| `ekos/crates/kir/src/custom_kinds.rs` | `ScheduledEvent`, `MySqlCatalog` |
| `docker-compose.mysql.yml`, `deploy/fixtures/mysql/` | Test bed, Sakila loader, corpus script |
| `ekos/docs/rfcs/0323-*.md` | The RFC with its measurements |
| ekos-lakehouse `crates/bronze`, `crates/lakehouse-ext`, `deploy/` | MySQL engine, type map, source, provider, Trino catalogs |
