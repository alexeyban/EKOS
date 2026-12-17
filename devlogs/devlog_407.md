# Devlog 407 — T-SQL as a language, SQL Server as a lakehouse source

**Date:** 2026-12-17
**PRs:** direct to main (EKOS, ekos-lakehouse)
**Branch:** main → main

---

## Summary

EKOS now reads T-SQL as a language, not only as a catalog: SQL Server scripts are split into `GO`
batches, scripted DDL is restated for the SQL parser, and procedures, functions and triggers are
read statement by statement into the same procedural IR PL/pgSQL and PL/SQL use (RFC 0321). The live
SQL Server catalog's routines go from signature fidelity to statements. SQL Server became the third
built-in ekos-lakehouse source engine (RFC 0322) with its own canonical form for reconciliation; on
AdventureWorks2022 `lakehouse plan` proposes `cdc` for 64 of 68 tables — exit criterion 4 of the
Data Platform program's Phase 2 — and `lakehouse reconcile` finds all 68 green with the control.

---

## RFC 0321 — T-SQL scripts and routines

### Problem / motivation
`tsql_routines.rs` said it in its first line: no T-SQL procedural reader. Routines stopped at their
signature; files under the `mssql` dialect failed as one statement list (`GO` lines, no semicolons,
`ON [PRIMARY]`), so Microsoft's own sample databases gave 30 of 147 tables, no views, no routines.

### What was built
| Piece | Where |
|---|---|
| Lexer (nesting block comments, `[ ]`, `N''`, BOM), `GO`/`sqlcmd` batch splitter | `crates/tsql/src/{lex,script}.rs` |
| Routine headers and the statement parser (continuation rules, one test each) | `crates/tsql/src/parse.rs`, `tests/parse.rs` |
| DDL rewrites, `sp_addextendedproperty`, footprint preparation of data statements | `crates/tsql/src/ddl.rs` |
| File pass, footprints in SQL Server's grammar, catalog routines through the reader | `recovery/src/tsql_{analyzer,footprint,routines}.rs` |
| `mssql` preprocess: batches → statements, routines blanked, lines kept | `plugins/sql-dialect-mssql` |
| `MS_Description` as table/column/routine/view descriptions | `recovery/src/sql_comments.rs` |
| SQL Server built-ins for `ekos check refs`; views from files say their dialect | `semantic/src/xref_builtins.rs`, `view_analyzer.rs` |

### Measured
Microsoft `sql-server-samples` (AdventureWorks OLTP script, WideWorldImporters SSDT, Northwind,
pubs; 340 files): tables 5 → 147 of 147, views 0 → 79 (all parsed), foreign keys 103, routines
0 → 198 complete (1,965 statements, 11 triggers), footprints 1,406 of 1,431 statements parsed,
references 13.9% → 98.6% resolved (36 → 776 checked), no SQL005 left. Live AdventureWorks2022: 31 of 31 routines and
10 triggers complete (199 statements), 134 of 134 footprints, references 100%. No model calls.

### Decisions
- **A statement parser of its own, not `ekos_plpgsql::parse_body`.** T-SQL has no `THEN`/`END IF`
  and no required `;`; where a statement ends is decided by the next statement word at depth 0,
  unless a written continuation rule keeps it (`INSERT … SELECT`, a CTE's main statement,
  `UPDATE … SET`, `MERGE … THEN DELETE`). The IR is shared, so fidelity is computed the same way.
- **`DECLARE @v = e` is a declaration of the routine and an `Assign` in place**: T-SQL scopes a
  variable to the batch, but the value is computed where the statement stands, every time.
- **Routine batches are blanked in the dialect's preprocess**, as Oracle's PL/SQL units are; the
  transform analyzer loses its `Unmapped` control-flow graphs for them and the T-SQL pass gives
  statements instead.
- **Catalog routine ids are now the shared emitter's**, as Oracle's catalog routines' are.

---

## RFC 0322 — SQL Server as an ekos-lakehouse source

### What was built
| Piece | Where |
|---|---|
| Canonical form (`Dialect::Registered`), conformance literals; `CanonDialect::join_text` | EKOS `migrate-validate/src/{sqlserver,dialect}.rs` |
| `EngineReader` over the read-only session | EKOS `plugins/sqlserver/src/reader.rs` |
| `SqlServerSpec`, type map, kit samples | lakehouse `bronze/src/{engine,typemap_sqlserver,typemap_kit}.rs` |
| Provider, catalog from `sys.*`, write check from rights | lakehouse `lakehouse-ext/src/{engines,source_sqlserver,settings}.rs` |
| SQL Server `CdcTarget`, positions as LSNs, quiesce on change tables | lakehouse `bronze/src/cdc.rs`, `lakehouse-ext/src/cdc.rs` |
| Trino catalog `adventureworks` | lakehouse `deploy/trino/catalog/` |

### Measured (AdventureWorks2022, SQL Server 2022, Trino 483, 2026-12-17)
- Conformance kit: 31 values, hashes and buckets equal to the golden forms.
- `lakehouse plan`: 68 tables, 0 refused; `cdc` for 64, the 4 with `hierarchyid`/`geography` stay
  `full` with the reason.
- `lakehouse cdc run`: 64 snapshots committed in ~40 s; an order created, changed and deleted reached
  bronze at its commit LSNs.
- `lakehouse reconcile`: 68 of 68 green at V1–V3, the planted control fired on all 68.
- `lakehouse doctor`: the connector exposes 465 of 465 columns; the source refuses `ekos_ro`'s writes.

---

## Knowledge Captured

- **Measure a baseline with the commit before the change, not a build from the middle of it.**
  The first version of this devlog said "tables 30 → 147, references 79.5% → 97.8%"; those
  "before" numbers came from an intermediate build that already held part of the change. The
  demo recording (2026-12-17, binary from 13237c63 vs f4bb2e8b on the same 340 files) measured
  the true baseline: 5 tables, 0 views, 0 routines, 36 references checked, 13.9% resolved.
- **SQL Server in a container can lose its clock.** On the recording day the test bed's SQL Server
  stamped a whole error log with one instant and `WAITFOR DELAY '00:00:02'` never returned, so the
  CDC capture job hung in its polling wait after one scan. `docker restart` did not fix it; a full
  `docker stop` + `docker start` did. A stalled capture shows as an empty change table while
  `sys.dm_cdc_log_scan_sessions` has one session since start.

- **`HASHBYTES` hashes bytes**: an `nvarchar` is UTF-16. The canonical form is
  `CAST(x COLLATE Latin1_General_100_BIN2_UTF8 AS VARCHAR(MAX))` (SQL Server 2019+), which also
  makes V2's `min`/`max` code-point ordered instead of case-insensitive.
- **`datetime` through JDBC is `.997`**, `CAST(datetime AS datetime2(6))` is `.996667` (since 2016).
  The canonical rule converts `datetime`/`smalldatetime` through `datetime2(3)`, chosen at run time
  with `SQL_VARIANT_PROPERTY`.
- **tiberius renders a scale-0 `decimal` as `….0`**: the bucket sum is cast to text in SQL.
- **`fn_cdc_get_max_lsn()` includes idle marks** (`lsn_time_mapping` rows with `tran_id = 0x00`) the
  capture job writes while nothing changes; no stored offset ever reaches them. The reconcile wait
  uses the newest `__$start_lsn` of the streamed tables' change tables.
- **ekos-cdc's SQL Server offset nests per database**: `{"offset": {"<db>": {"commit_lsn": …}}}`.
- **A `hierarchyid` root is zero bytes**: a key's minimum canonical text can be empty; the control
  now counts rows instead of reading an empty minimum as an empty table.
- **`SET NOCOUNT ON` followed by `UPDATE`**: the `ON` of `ON DELETE CASCADE` must continue only DDL;
  a second `SET` after an `UPDATE`'s own is a new statement.
- **`sqlparser` 0.53 under `MsSqlDialect` refuses**: `ON [PRIMARY]`, `CLUSTERED`/`ASC` in key lists,
  `ROWGUIDCOL`, `NOT FOR REPLICATION`, computed columns, `NEXT VALUE FOR`, `varbinary(max)`,
  `xml(CONTENT …)`, temporal clauses, `WITH CHECK ADD`, several constraints after one `ADD`,
  `WITH SCHEMABINDING`, `OPTION (…)`, `FOR SYSTEM_TIME`, `OUTPUT … INTO`, `DELETE t WHERE`,
  `SET c += e`, `SET x.modify(…)`. Each is pinned by a test.
- **AdventureWorks passes `sp_addextendedproperty` arguments as bracketed names** (`[Person]`), not
  string literals.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/tsql/**` | new crate: lexer, batches, parser, DDL rewrites, extended properties, tests, census examples |
| `ekos/crates/plpgsql/src/{ir,lib}.rs` | `CursorOp::Declare`, `Deallocate`; `ExceptionHandler` exported |
| `ekos/crates/recovery/src/tsql_{analyzer,footprint,routines}.rs`, `plpgsql_analyzer.rs`, `sql_analyzer.rs`, `sql_comments.rs`, `view_analyzer.rs` | T-SQL pass, footprints by language, `MS_Description`, bracketed names |
| `ekos/crates/semantic/src/xref{,_builtins}.rs` | SQL Server dialect and built-ins |
| `ekos/plugins/sql-dialect-mssql/src/lib.rs` | batch-aware preprocess |
| `ekos/plugins/sqlserver/src/reader.rs`, `tests/live.rs` | reconciliation reader; conformance kit live |
| `ekos/crates/migrate-validate/src/{sqlserver,dialect}.rs` | SQL Server canonical form; `join_text` |
| `ekos/crates/cli/src/commands/recover.rs` | register the T-SQL pass, summary line |
| `ekos/docs/rfcs/0321-tsql-language.md`, `0322-lakehouse-sqlserver-source.md` | RFCs |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | docs |
