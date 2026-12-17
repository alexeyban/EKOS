# RFC 0321 — T-SQL as a language: scripts, routines and statements

**Status:** Accepted (2026-12-17)
**Depends on:** RFC 0163 (procedural IR), RFC 0169 (views), RFC 0176 (per-statement fallback),
RFC 0210 (PL/SQL front end, the pattern followed here), RFC 0252 §3.5 (the live SQL Server catalog)
**Companion:** RFC 0322 (SQL Server as an ekos-lakehouse source engine)

## 1. Problem

EKOS reads a live SQL Server catalog (RFC 0252 §3.5): tables, keys, views, and the text of every
routine and trigger in `sys.sql_modules`. It does not read the *language*:

1. **Routines stop at their signature.** `tsql_routines.rs` says so in its first paragraph: "There
   is no T-SQL procedural reader (no `ProcedureIr` front end)". A T-SQL procedure becomes one
   `Procedure` with `fidelity: signature` and a footprint read from whichever fragments happen to
   parse. There are no `ProcedureStatement` objects, no branches, no loops, no error handlers. PL/pgSQL
   (RFC 0163) and PL/SQL (RFC 0210) get all of that.
2. **T-SQL scripts are not read as T-SQL.** A file resolved to the `mssql` dialect is parsed by
   `sqlparser`'s `MsSqlDialect` as if it were one statement list. A real script — SSMS's "Generate
   Scripts", an SSDT project, Microsoft's own sample databases — separates batches with `GO`, begins
   with `SET ANSI_NULLS ON` / `SET QUOTED_IDENTIFIER ON`, writes routine bodies without semicolons,
   nests block comments and starts with a byte-order mark. The whole-file parse fails, RFC 0176's
   fallback splits at `;`, and a `GO` line glues two statements into one failure.
3. **Routine files are not read at all.** No pass turns `CREATE PROCEDURE` in a `.sql` file into a
   `Procedure`; only the live catalog does, and only at signature fidelity.

The cost is the same one RFC 0163 measured for PostgreSQL: the business logic of a SQL Server
estate lives in its procedures and triggers, and lineage, write behaviour (RFC 0212), trigger
classification and the reconstruction gate (RFC 0164) all read statements.

## 2. Decision

A new crate, **`ekos-tsql`**, deterministic and in process like `ekos-plsql`, with no LLM:

| Module | What it does |
|---|---|
| `lex` | T-SQL tokens with byte spans: `'…'` and `N'…'` with `''` escapes, `[…]` with `]]`, `"…"`, `--` and **nesting** `/* */` comments, `@var` / `@@fn` / `#temp` words, numbers, `0x…` binaries, punctuation |
| `script` | A file as `sqlcmd` reads it: batches split at `GO [count]` lines (never inside a string or comment), `sqlcmd` command lines (`:r`, `:setvar`), the BOM |
| `parse` | Routine headers (`CREATE [OR ALTER] | ALTER` `PROC[EDURE] | FUNCTION | TRIGGER`), parameters, `RETURNS`, trigger bindings, and the **statement parser** producing RFC 0163's `ProcedureIr` |

### 2.1 The statement parser

T-SQL does not require `;`. Where a statement ends is decided by the next token at parenthesis
depth 0 and `CASE` depth 0 that starts a statement (`SELECT`, `INSERT`, `UPDATE`, `DELETE`, `MERGE`,
`WITH <cte> AS (`, `SET`, `DECLARE`, `IF`, `WHILE`, `BEGIN`, `END`, `ELSE`, `EXEC`, `RETURN`, `PRINT`,
`RAISERROR`, `THROW`, cursor verbs, transaction verbs, DDL…), **unless** it continues the current
one. The continuations are written out, each with a test:

- a query after `UNION | ALL | EXCEPT | INTERSECT`, after `AS` (a view) or `FOR` (a cursor);
- `INSERT … SELECT | EXEC | WITH | VALUES` until the source is seen;
- the CTE's main statement after `WITH x AS (…), y AS (…)`;
- `UPDATE … SET`, `ALTER TABLE … ALTER | DROP COLUMN`, `ALTER … SET`;
- `MERGE`'s `THEN INSERT | UPDATE | DELETE`, `ON DELETE | UPDATE` actions, `FOR UPDATE`;
- `OFFSET … ROWS FETCH`, `DROP … IF EXISTS`, `UPDATE(col)` (the trigger function), `GRANT`'s privilege list.

What the statements become:

| T-SQL | IR |
|---|---|
| `BEGIN … END` | its statements (an `IF`/`WHILE` body or the routine body) or a `Block` |
| `BEGIN TRY … END TRY BEGIN CATCH … END CATCH` | `Block` with one handler, conditions `["others"]` |
| `IF c s [ELSE IF c s]… [ELSE s]` | `If` with one branch per condition |
| `WHILE c s` / `BREAK` / `CONTINUE` | `Loop { While }` / `Exit` |
| `DECLARE @v t [= e]` | a declaration of the routine (T-SQL scopes a variable to the batch), and `Assign` in place when it has a value — the value is computed *there*, every time |
| `DECLARE @t TABLE (…)` | a declaration of type `TABLE (…)` |
| `DECLARE c CURSOR … FOR q` / `OPEN` / `FETCH … INTO` / `CLOSE` / `DEALLOCATE` | `Cursor` (`declare` and `deallocate` are new `CursorOp`s) |
| `SET @v = e`, `SET @v += e` | `Assign` (the compound form as `@v + (e)`) |
| `SET NOCOUNT ON` and other session options | `Sql` (no footprint) |
| `SELECT @a = x, @b = y FROM …` | `Sql` with `into: [@a, @b]` |
| `EXEC proc …`, `EXEC @rc = proc …` | `Perform` (a call) |
| `EXEC (@sql)`, `EXEC sp_executesql @sql, …` | `DynamicExecute` — a boundary, as in PL/pgSQL |
| `RETURN [e]`; an inline table function's `RETURN (SELECT …)` | `Return { value }` / `Return { query }` |
| `RAISERROR (…, severity ≥ 11, …)`, `THROW` | `Raise { level: "exception" }` |
| `RAISERROR` below 11, `PRINT` | `Raise { level: "notice" }` |
| DML, DDL, `BEGIN TRAN` / `COMMIT` / `ROLLBACK`, `WAITFOR`, `TRUNCATE` | `Sql` |
| `GOTO`, an unknown statement | `Unrecovered` with the reason — never dropped |

Fidelity is computed from the IR by `ProcedureIr::new`, as for every other language: one
`Unrecovered` node and the routine is `partial`.

A CLR routine (`AS EXTERNAL NAME`) is `signature` with language `clr`. An encrypted routine (the
catalog has no text) stays signature-only, as today. A DDL trigger (`ON DATABASE`, `ON ALL SERVER`)
becomes a `Procedure` returning `event_trigger` and no `Trigger` binding: it is bound to no table.

### 2.2 Footprints in T-SQL

Every statement's footprint is read with `MsSqlDialect` when the routine's language is `tsql`
(PL/pgSQL and PL/SQL keep `PostgreSqlDialect`): the analyzer chooses the dialect from the IR's
language. Temporary tables (`#t`, `##t`), table variables (`@t`) and a trigger's `inserted` /
`deleted` are not relations and are dropped from reads and writes. `EXEC proc` records `calls`.
`INSERT … EXEC proc` records the write and the call.

### 2.3 Where it runs

- **Files:** `TSqlAnalyzerPass` on every file resolved to `mssql`, `tsql` or `synapse`, written
  through `recover_parsed_routines` (the shared emitter), triggers as `Trigger` objects keyed
  `(file, table, name)` — the shape RFC 0210 gives an Oracle trigger.
- **The live catalog:** `tsql_routines::recover_routine` reads `sys.sql_modules` text through the
  same parser. A routine from the catalog now has statements; its object ids, `origin: live` and
  stamps are unchanged.
- **The dialect:** `MsSqlDialectParser::preprocess` turns each `GO` line and `sqlcmd` line into
  blanks with a `;` where the batch ended, and blanks a routine batch (the T-SQL front end reads it)
  — line-preserving, so line numbers stay the file's own, the rule RFC 0210 set for Oracle. The
  table, view and transform passes then see the statements between batches.

## 3. Measurement

The corpora are Microsoft's public samples (`microsoft/sql-server-samples`, MIT): the AdventureWorks
OLTP install script (`instawdb.sql`, one file, BOM, CRLF, 32 routines and triggers) and the
WideWorldImporters SSDT project (one object per file). Fetched by the test, never vendored; the
gated test `EKOS_TSQL_CORPUS=<checkout>` asserts the counts recorded in the devlog. The bar is RFC
0210's: every routine found, every `partial` explained by its `Unrecovered` reasons, every statement
checked against a hand-read sample.

## 4. Not in this RFC

- A T-SQL lowering into the Transformation IR or another engine (RFC 0164 is PostgreSQL → ClickHouse).
- `sqlcmd` variables (`$(Name)`) are left in the text; a statement holding one may not parse.
- SQL Server's built-in function list for lint L015 (the engine has no catalog of its built-ins).
- Natively compiled modules' `ATOMIC` blocks are read as `BEGIN … END`.
