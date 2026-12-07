# RFC 0280 — Any database engine as a translator source

**Status:** Accepted (2026-12-07)
**Umbrella:** RFC 0278 (slice S4, plan item C2). **Builds on:** RFC 0204 (Pentaho → dbt, the PostgreSQL walker),
RFC 0216 (an Oracle lakehouse source), RFC 0255 (`SourceEngine`, `EngineSpec`), RFC 0266/0268 (`etl-dbt`
shared by both translators).
**Code:** `ekos-lakehouse` — `etl-rel` (one engine type), `etl-dbt` (source map, `source_sql.rs`), `pentaho-dbt`,
`talend-dbt`, `lakehouse-ext` (configuration), `tools/corpus-eval`. No EKOS code. The plan named the EKOS
dialect plugins (§3 says why they are not used).

## Problem

Both translators treat a table as a lakehouse source only when its connection is **PostgreSQL**
(`etl-dbt::catalog::Resolver::is_source` calls `is_postgres`). Every other engine is refused before its SQL is
read. That includes Oracle, which the lakehouse already lands (RFC 0216): a project whose own source is Oracle
cannot translate a Pentaho or Talend job that reads it.

On the corpus, Pentaho native mode:

| Connection engine | Steps refused with «… which is not the lakehouse source» | Main projects |
|---|---|---|
| MySQL | 422 | MARLO-BI (267), CGIAR (43), MOTECH, breadboard, eawag-sdwh |
| SQL Server | 183 | rir-gov-bg (`pf890`, `hcm890`) |
| Oracle | 18 | breadboard (`compiere`) |

These are root causes only. Every step behind them is a cascade. MARLO-BI translates **19 of 1 440** steps
natively (1.3 %) but **609** when the harness pretends every connection is PostgreSQL (`pentaho-pg/…`).

Talend's corpus has 163 `tMysqlInput`, 19 `tOracleInput`, 8 `tMSSqlInput`, 40 `tAccessInput` and 15
`tSnowflakeInput` (with their `Row`/`Output` siblings). Every model that reads one is disabled with a question.

Two things are missing:

1. **A source map.** The translator needs to know which lakehouse source a connection is.
2. **Rewriting each engine's SQL for Trino.** `pgsql.rs` parses with PostgreSQL's dialect and lets through only
   constructs that mean the same in PostgreSQL and Trino.

## Design

### 1. One engine type (`etl-rel`)

The parser dialect is chosen from the engine in two copies today: `kettle-rel/src/source.rs::dialect(db_type)`
and `talend-rel/src/sql.rs::dialect(engine)`. Both become one type in `etl-rel`:

```rust
pub enum SqlEngine { Postgres, MySql, SqlServer, Oracle, Snowflake, H2, Other(String) }
impl SqlEngine {
    pub fn of_kettle(db_type: &str) -> Self;   // POSTGRESQL|GREENPLUM, MYSQL|MARIADB, MSSQL|MSSQLNATIVE, ORACLE, …
    pub fn of_talend(engine: &str) -> Self;    // postgresql, mysql, mssql, oracle, snowflake, access, …
    pub fn parser(&self) -> Box<dyn sqlparser::dialect::Dialect>;
    pub fn lakehouse(&self) -> Option<SourceEngine>; // postgres, oracle, mysql, sqlserver; None for the rest
}
```

`Connection` gains `engine: SqlEngine`, set by both lowerings next to the `db_type` text they keep.
`is_postgres` is removed from `etl-dbt` and from `corpus-eval`. Bronze's own `SourceEngine::is_postgres`
stays: it decides how the lock file is serialised, not translation.

### 2. The source map (`etl-dbt::catalog`)

`Resolver { plan, source_database, written }` becomes `Resolver { sources: SourceMap, written }`:

```rust
pub struct SourceMap<'a> { pub bindings: Vec<Binding<'a>> }
pub struct Binding<'a> {
    pub matches: ConnectionMatch,   // by connection name, or by engine + database
    pub plan: &'a Plan,             // the lakehouse source's lock file
}
pub enum ConnectionMatch { Name(String), Engine { engine: SourceEngine, database: Option<String> } }
```

Resolution order:

1. A table the package writes resolves to its gold model, as today.
2. The connection's binding: the **first** `Name` match, otherwise the only `Engine` match. Two `Engine`
   bindings that both match are an ambiguity and resolve to `Unknown`, naming both bindings; nothing is picked.
3. The table in that binding's plan, then the silver model, as today.

`SourceMap::from_plan(plan, source_database)` builds the one binding a project has today: engine = the plan's
`source_engine`, database = `source-database`. A PostgreSQL project resolves exactly as before. An Oracle project
now also resolves its Oracle connections.

A refusal says which part failed:

- «connection `ORI` (MySQL `${ORI_DBNAME}`) is not mapped to a lakehouse source», with a proposal question
  «which lakehouse source holds connection `ORI`?»;
- «`s.t` is not a table of source `marlo_src`'s plan».

**Two plans may land tables with the same silver model name** (`schema__table`). When that happens, the map
refuses to load with a message naming both sources and the table. It never renames a model: silver model names
are what the lakehouse deploys.

### 3. Each engine's SQL for Trino (`pgsql.rs` → `source_sql.rs`)

`to_trino(text, resolve)` becomes `to_trino(engine, text, resolve)`. The walker stays a whitelist: every
`match` ends in an arm that refuses by name. What changes per engine:

- the parser dialect;
- the function table (functions with the same meaning in that engine and in Trino);
- a few rewrites;
- a few refusals.

The common part (`SELECT`, joins, `WHERE`, `GROUP BY`, `CASE`, `CAST` to a mapped type, comparisons, `IN`,
`BETWEEN`, `IS NULL`, `LIMIT`) is shared.

| Engine | Rewritten | Refused (a gap naming the construct) |
|---|---|---|
| PostgreSQL | as today (`::`, `ILIKE`, type names, `SUBSTRING … FROM … FOR`) | as today |
| MySQL | backtick names; `IFNULL`→`coalesce`; `LIMIT a, b`→`OFFSET a LIMIT b`; `IF(c,a,b)` kept (same in Trino); `CURDATE()`→`current_date`; `DATE_FORMAT` kept only for specifiers Trino's MySQL-compatible `date_format` implements | `/` when both operands may be integers (MySQL returns a decimal, Trino truncates); `\|\|` (logical OR in MySQL); `GROUP BY` that leaves a selected column unaggregated; user variables `@x`; `STR_TO_DATE` with unsupported specifiers |
| SQL Server | `[names]`; `TOP n`→`LIMIT n`; `ISNULL`→`coalesce`; `GETDATE()`→`current_timestamp`; `LEN(x)`→`length(rtrim(x))`; `CONVERT(type, x)` without a style→`CAST` | `+` on operands whose type is not known to be numeric (string concatenation in SQL Server); `CONVERT` with a style; `WITH (NOLOCK)` and other hints; `#temp` tables |
| Oracle (Generic parser: sqlparser 0.53 has no Oracle dialect) | `NVL`→`coalesce`; `DECODE`→`CASE`; `SYSDATE`→`current_timestamp`; `FROM DUAL` dropped | `ROWNUM`; `(+)` outer joins; `CONNECT BY`; `\|\|` (Oracle treats NULL as `''`, Trino returns NULL); `''` literals (Oracle reads them as NULL) |
| Snowflake, H2, Access, others | nothing | the whole query: «no SQL rewrite for <engine> yet (RFC 0280 scope)» |

**Text comparison.** MySQL's and SQL Server's default collations compare text case-insensitively (MySQL's
default also ignores accents and trailing spaces). Trino compares bytes. The walker cannot tell from the SQL
which comparisons are on text. So:

- a query from such a source is **`rewritten`, never `exact`**;
- the proposal asks one question per source: «is `ORI`'s collation case-sensitive? If not, text keys that differ
  only in case will not join in the lakehouse.»

The rewrite stays as it is; the risk is stated, not hidden.

**Not the EKOS dialect plugins.** The plan proposed parsing through EKOS's `sql-dialect-*` plugins.
- **What they hold:** a DDL `preprocess` and generation notes. Neither applies to a single `SELECT`.
- **What the walker needs:** the sqlparser AST, which the lakehouse already gets from the same sqlparser version.
- **What would be reused later:** the plugins' `reference/` function lists (RFC 0275) say which functions an
  engine *has*, not that a function *means the same* in Trino. They could later check that the walker's tables
  name no function the source engine lacks. That check is not in this RFC.

**A PostgreSQL entry to re-check.** `concat` is in the PostgreSQL whitelist. PostgreSQL's `concat` skips NULL
arguments; Trino's returns NULL when any argument is NULL. The execution test (§6) checks this first:
- **If confirmed:** `concat` leaves the whitelist for every engine except MySQL (MySQL's also returns NULL).
- **Otherwise:** the entry stays, with the test as its evidence.

### 4. Settings and the CLI (`lakehouse-ext`)

`[extensions.lakehouse]` gains an optional list. Without it, translation binds only the project's own source
(`SourceMap::from_plan`), now for any engine:

```toml
[[extensions.lakehouse.etl-sources]]
connection = "ORI"                      # Kettle/Talend connection name; or: engine = "mysql", database = "marlo"
lock = "../marlo-src/lakehouse.lock.json"   # the other lakehouse project's lock file
```

A lock file that cannot be read stops `translate` with the path. Its plan's `source_engine` must be the engine
the connection names; a mismatch is a refusal. Bronze still lands only the engines it has an `EngineSpec` for
(PostgreSQL and Oracle). Landing MySQL or SQL Server is not in this RFC (§Not in this RFC), so a MySQL binding
points at a lakehouse project that someone lands by other means. The proposal names that.

### 5. The corpus harness

- The synthetic plan (`synth.rs`) builds **one plan per (engine, connection)** that a package reads, each
  engine-tagged, and binds them by connection name. Native mode then measures what this RFC does.
- `pentaho-pg/…` rows stay, as the ceiling: what is lost to engine rewrites is native minus pg mode.
- The two `is_postgres` filters (`pentaho.rs`, `talend.rs`) go.

## Tests first

- `etl-rel`: `SqlEngine::of_kettle` / `of_talend` over every name the two old `dialect` functions knew, plus
  `lakehouse()`.
- `etl-dbt::catalog`:
  - name binding beats engine binding;
  - two engine bindings that both match → `Unknown` naming both;
  - an Oracle `from_plan` project resolves an Oracle connection (today `Unknown`);
  - a PostgreSQL project resolves byte-identically, held by the Pentaho golden manifests unchanged;
  - two plans landing the same model name → load error.
- `etl-dbt::source_sql`, per engine: each rewrite in §3 (input → output text) and each refusal (its gap message).
- The shared part: the existing `pgsql` tests run unchanged through `to_trino(Postgres, …)`.
- `pentaho-dbt` / `talend-dbt`:
  - a MySQL Table input / `tMysqlInput` bound by name becomes an enabled model, `rewritten`;
  - the collation question appears once per source;
  - an unmapped connection's question names the connection.
- **Execution (opt-in, `EKOS_RFC0280_LIVE=1`):** throwaway MySQL 8.4, SQL Server 2022 and Trino 483 containers.
  - **Fixture:** the same rows loaded into each engine and into Trino's `memory` catalog, including NULLs,
    mixed-case text, integer division and empty strings.
  - **Queries:** each rewritten construct in §3 runs in its source engine, and its rewrite runs in Trino.
    Results are compared as multisets, numbers as numbers.
  - **PostgreSQL `concat`** (PostgreSQL 16) is checked first.
  - **Collation:** a case-insensitive join is shown to differ. That is the evidence for the question in §3, not
    a pass.
  - **Oracle** is checked against the existing RFC 0216 Oracle XE testbed when it is running. Otherwise its rows
    are marked «not run», never passed.

## Exit

- No `is_postgres` call in `etl-dbt`, `pentaho-dbt`, `talend-dbt`, `kettle-rel`, `talend-rel` or `corpus-eval`.
- Corpus scoreboard, native mode:
  - **MARLO-BI ≥ 40 %** of its steps translated (today 1.3 %; pg-mode ceiling 42 %);
  - Pentaho native total up by the refused-engine share;
  - every remaining engine gap is listed by construct in the devlog.
- Talend: enabled models up, no project down.
- `compare` passes with no regression; every package still passes `dbt parse`.
- The live execution test passes for every rewrite it covers, on MySQL, SQL Server and PostgreSQL.
- Pentaho golden manifests unchanged (a PostgreSQL project translates byte-identically).

## Result (2026-12-07, devlog_378; lakehouse devlog_35)

| | Before | After |
|---|---|---|
| Pentaho translated, native | 2 071 / 5 860 (35 %) | **3 562 / 6 802 (52 %)** |
| MARLO-BI, native | 19 / 1 440 (1.3 %) | **808 / 1 440 (56 %)**: exit ≥ 40 % met |
| Pentaho enabled gold · silver models, native | 58 · 887 | 263 · 1 484 |
| Talend enabled gold · silver models | 46 · 360 | 48 · 383 |
| `is_postgres` in the translators and the harness | 4 calls | **0** |
| `dbt parse`, `compare`, Pentaho golden manifests | — | 125/125, no regression; samples and bench-gold byte-identical, AdventureWorks moved by its message text only |

MARLO-BI native (808) is above its PostgreSQL-mode row (609): pg mode reads MySQL text (backticks, `IFNULL`,
`IF`) as PostgreSQL and fails to parse it. Breadboard native (575) is below (664) because of the collision rule in
§2. Its JD Edwards tables are read through both Oracle and SQL Server, and the harness keeps each table with one
engine, as `etl-sources` would require. Silver model names that include the source are a follow-up.

**The execution test** ran on MySQL 8.4, SQL Server 2022, PostgreSQL 16 and Trino 483, through Trino's
`system.query`, which runs the original text in its own engine. Result: 17 cases return the same rows, 3 differ
(the collation evidence), 7 are refused. Oracle was not run. It changed the design in these places:

- **PostgreSQL `concat`** (confirmed): it skips NULL arguments. Each argument is now wrapped in
  `coalesce(…, '')`, rather than removed as planned.
- **PostgreSQL `greatest` / `least`**: the same NULL difference, not foreseen. Refused.
- **One-argument `ltrim` / `rtrim`**: Trino's strip tabs and line breaks; PostgreSQL, MySQL and SQL Server strip
  spaces only. They are written `rtrim(x, ' ')` in every engine, and `LEN(x)` becomes `length(rtrim(x, ' '))`.
- **SQL Server casts to an integer type**: SQL Server truncates the fraction, Trino rounds it. Refused, for
  `CONVERT` and `CAST`.
- **MySQL and Oracle `/`**: refused in every case, not only for integers. MySQL `7 / 3.0` is 2.3333 and Trino's
  is 2.333333.
- **MySQL `INSTR` / `LOCATE`** follow the collation (case-insensitive). Refused, with no rename to `strpos`.

Further differences from §1–§5:

- `Connection::engine()` is a method over the stored engine text, not a new field.
- `LIMIT … OFFSET` is refused for every engine: Trino wants `OFFSET` first, and the printer writes it after.
- Snowflake and H2 get the shared core rather than nothing. The first corpus run refused them and lost fixture
  E's ELT models, which read the package's own tables through Snowflake.
- A run-time value folded into the SQL (`{{globalMap.get(…)}}`) is refused before parsing (RFC 0285), because
  Jinja would read it.
- A Talend source rewritten for Trino is now `rewritten` with its notes; before, its node's fidelity ignored the
  rewrite.
- The harness binds **one synthetic source per engine** (bound by engine), not one per connection.

## Not in this RFC

- **Landing MySQL or SQL Server rows into bronze:** an `EngineSpec` per engine, with type maps and a live read.
  Their own RFC once a customer estate needs it. The translator works against any lock file whose engine matches.
- **Generic JDBC components** (`tJDBC*`, engine from the URL): S7 (C3, RFC 0283). They lower onto the `SqlEngine` of §1 once their URL names one.
- **`${VAR}` in a connection's database name:** run-time values, S9 (RFC 0285). A name binding does not need the
  database, which is why bindings match by name first.
- **Snowflake, Access, H2, MonetDB rewrites:** bound and refused with their engine named, until a corpus project
  needs them.
