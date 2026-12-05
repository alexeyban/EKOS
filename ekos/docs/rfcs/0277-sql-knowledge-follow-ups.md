# RFC 0277 — Text-to-SQL knowledge follow-ups: live conventions, a MySQL reference, reference topics

**Status:** Accepted (2026-12-05)
**Builds on:** RFC 0252 (`ekos profile run`), RFC 0275 (the dialect reference), RFC 0276 (data
conventions, query shapes)

## 1. Problem

RFC 0275 and RFC 0276 left three items in `TODO.md`:

1. **The data's conventions only exist on the BIRD bench.** RFC 0276 measured +2.3 points on hold
   and +4.5 on tune from them. They are built at `eval bench prepare` from SQLite files, so
   `ekos sql generate` on a project's live database never sees them.
2. **MySQL has no reference.** `L015` and the repair hints answer SQLite and PostgreSQL only,
   although the BIRD MySQL suite (RFC 0272) exists.
3. **An agent cannot ask for the reference.** `ekos_sql_check` with no `sql` returns the dialect's
   generation notes. It cannot return the sourced entries: dates, casts, query shapes.

None of the three needs a model call. Spend is $0.

## 2. Live conventions (`ekos profile run`, signal `conventions`)

### 2.1 What is read

One aggregate query per table, over its text columns, at most 60:
- the table's rows;
- per column: non-null count, distinct count, empty strings, texts of only spaces, longest value.

Then, only where the counts call for it:

| Fact | When | Query |
|---|---|---|
| Text format | ≥ 3 distinct values | the distinct trimmed non-blank values counted per anchored pattern: integer, decimal, year, `YYYYMM`, time, leading zero |
| Placeholder | no format, ≥ 20 distinct values | `GROUP BY` over values of 1–3 printable ASCII characters with no letter, digit or `+`, or one of six words for nothing |
| Grain (kinds of rows) | 2–4 distinct values, none longer than 3 characters, a name that is not personal data | per value, its rows and each other column's filled rows (up to 40 columns) |
| Rows per value | not unique | from the counts, no query |

`ekos-sqlgen::conventions` applies the same rules as the bench:
- `classify_format_counts` is `classify_format` over counts. A live profile keeps no values, so it
  lists no exceptions.
- `placeholders`, `grain` and `rows_per_value` are unchanged.

**Twins are not read live.** They need value sets from two tables. Joins between tables are
`ekos relationships discover`'s work (RFC 0252), which compares salted signatures, never values.

### 2.2 What leaves the database

RFC 0252's rule is that no data value leaves the database except a code literal. These queries
return:
- counts;
- placeholder candidates, which the query limits to texts that cannot carry information;
- the values of a code column of 2–4 values, each at most 3 characters (`rtype` `'D'` / `'S'`). A
  column whose name classifies it as personal data is never read this way.

### 2.3 Engines

The SQL builders are pure and per `Flavor`, in `ekos-observation-sdk::conventions`. The patterns
avoid backslashes, so PostgreSQL, Oracle, ClickHouse and DuckDB read the same text.

| Engine | Counts | Blanks of spaces | Formats, placeholders | Grain |
|---|---|---|---|---|
| PostgreSQL, ClickHouse, DuckDB | yes | yes | yes | yes |
| Oracle | yes | yes (an empty string is NULL) | yes | yes |
| SQL Server, Informix | yes | no: comparisons pad with spaces | no regular expressions | yes |

Each engine's queries were run on a fixture table with a planted value of every kind:
- PostgreSQL 16;
- DuckDB;
- ClickHouse 24.8;
- Oracle XE 21.

### 2.4 Where it goes

- **When it runs.** The signal `conventions` runs by default only for `profile = "p2"` databases,
  because it scans each text column, more than a `p1` profile promises. `--signals conventions`
  runs it at `p1`.
- **Where it is written.** `<state>/profile/conventions.json` holds the database, owner, table,
  rows and per-column `ColumnStats`: counts and conventions, no examples.
  - It is a separate file from `current.json`, so `DataSignals` and the signed semantics fields
    are untouched.
  - A database this run did not read keeps its previous tables.
- **Who reads it.** `sql_check::schema_for` adds the file through `Schema::add_measured`, onto the
  live tables of that database. It also adds numbered column groups as table notes
  (`Schema::add_repeated_group_notes`), which need only the names. `ekos sql generate`,
  `ekos sql check` and the MCP `ekos_sql_generate` therefore describe the data as the bench's
  `profile-version = 3` cells do.

The BIRD bench is unchanged. It builds its own schema, so no cell's prompt or hash moves.

## 3. MySQL 8.4 reference

- **The function list.** `plugins/sql-dialect-mysql/reference/functions-8.4.txt` holds the 399
  function names a MySQL 8.4 server lists in its own help tables (`mysql.help_topic`, the function,
  comparison and cast categories).
  - MySQL has no catalogue of built-in functions like `pg_proc`. The help tables are what the
    server itself ships.
  - The version is 8.4, not 8.0: 8.4 is the BIRD MySQL suite's server, and the current LTS.
- **The entries.** 18 entries plus the six RFC 0276 query shapes, in our own words, each citing a
  `dev.mysql.com/doc/refman/8.4/en/` page. MySQL's documentation is Oracle's copyright: nothing is
  copied from it.
- **The tests mirror PostgreSQL's:**
  - offline: no `instead_of` name is a function MySQL has, every example parses, URLs and ids;
  - live (`EKOS_DIALECT_REFERENCE_MYSQL_URL`): the list is the server's, and every example runs.
- `MySqlDialectParser::reference()` returns it, so `L015` and repair hints now cover MySQL.

## 4. `ekos_sql_check` `topics`

- **The argument.** `topics` is a list of topics, or `"all"`. The answer gains a `reference`
  object with the engine and version, the matching entries (id, topic, the form to write, its
  meaning, the forms it replaces, the URL), the topics that exist, and `topics_unknown`.
- **Dialects without a reference** answer with a note.
- **Unchanged answers.** Without `topics`, the answer is byte for byte the same.

## 5. Tests

- `observation-sdk::conventions`: the SQL per engine, the parsers, and the grain guard (length,
  value count, personal-data names).
- `sqlgen`: `classify_format_counts` against `classify_format`'s rules; `add_measured` (the right
  database only, existing stats kept); repeated-group notes added once.
- `cli`: `profile::tests::conventions_are_read_from_counts_and_short_codes` drives `Measure` over a
  canned probe, through to `Schema::describe`; `sql_check::tests::topics_return_…`.
- MySQL reference tests, offline and live.
- **End to end.** `ekos build … commit && ekos profile run --signals conventions` on BIRD's
  `california_schools` and `formula_1` in PostgreSQL, through a read-only role. It took 3 s for 16
  tables. It found the `rtype` grain (`'D'` rows never fill `sname`), lap and qualifying times
  stored as text, and positions stored as text: the facts the bench finds on SQLite.
