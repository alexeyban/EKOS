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

**Twins (amendment, 2026-12-05).** Columns of two tables holding the same values are found
without moving a value out of the database:
1. **Candidates.** Text columns with 3–2000 distinct values that are not unique, not named as an
   identifier or code, and not mostly date-like. The format query counts distinct values starting
   with four digits.
2. **Signatures.** Each candidate gets RFC 0252's salted MinHash signature
   (`overlap::signature_sql`, with the project's salt).
3. **Proposals.** Pairs come from different tables of the **same schema**, with names
   `twin_names` accepts, and an estimated containment ≥ 0.5.
4. **Exact check.** At most 40 per database, by `conventions::shared_values_sql`: the smaller
   column's distinct non-blank values, and how many of them are in the larger's.
5. **Result.** At least 80% shared (`TWIN_SHARE`) makes both columns twins. Only digests and counts
   leave the database.

Same schema only, because a note names the other table without its schema. On BIRD in
PostgreSQL the first version paired `frpm."Low Grade"` with `formula_1.driverstandings.positiontext`
(small integers in two unrelated databases).

The first version left twins to `ekos relationships discover`. On
`california_schools` the live run now finds exactly the 17 twin columns the bench's SQLite
profile finds (`School Type` / `SOCType`, `Charter Funding Type` / `FundingType`, …).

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

## 6. Measurement on BIRD in PostgreSQL and MySQL (2026-12-05)

**What was measured.** The bench's own conventions, built at `eval bench prepare` from each engine
(`context.rs::ProfileSql`, profile v6), shown to the `profile-version = 3` cell. They come from the
same `sqlgen::conventions` rules as the live notes, but not through `ekos profile run`. The RFC
0276 SQLite result was +4.6 points on tune (K2 74.7% → 79.3%).

**Cells.** `configs/anthropic-haiku/{k2,k2-know}` in `bird-mini-dev-pg` and `bird-mini-dev-mysql`:
the RFC 0276 SQLite cells, Haiku 5.5 on `ANTHROPIC_API_KEY`, prompt cache on. Tune split, 198
questions, paired.

| Suite | K2 | K2 + conventions | Difference | 95% CI | McNemar p |
|---|---|---|---|---|---|
| PostgreSQL 16 | 70.2% | 75.8% | +5.6 | [+0.5, +11.1] | 0.061 |
| MySQL 8.4, first run | 72.2% | 70.7% | −1.5 | [−7.1, +4.0] | 0.74 |
| MySQL 8.4, `SIGNED` cast | 72.2% | 73.7% | +1.5 | [−3.5, +6.6] | 0.70 |

**PostgreSQL** gains as SQLite did. Questions 211 and 226 (`k_symbol` of spaces) and 30 (ties)
flip to right on both engines.

**MySQL's first run showed the model SQL MySQL refuses.** The integer note said
`CAST(x AS INTEGER)`, which is a syntax error in MySQL (its integer cast types are `SIGNED` and
`UNSIGNED`; `REAL` and `DOUBLE` are accepted). `Conventions::notes` now takes the engine's integer
cast type (`INTEGER_CAST`, `MYSQL_INTEGER_CAST`). The bench picks it from the suite's dialect. The
live path is unchanged: it reads no MySQL database, and every engine it does read accepts
`INTEGER`. SQLite and PostgreSQL prompts are byte for byte the same.

With the engine's own cast, MySQL gains 1.5 points, and the interval includes zero. 173 of the
re-run's 447 calls were byte-identical to the first run's and were served from the LLM cache.

### 6.1 Why MySQL gains less (2026-12-06, from the reports; $0)

**It does not gain less from the notes.** Count the questions whose outcome flipped and whose new
answer uses something only a note states that the K2 answer lacks (a cast of text, `TRIM`, a grain
filter such as `rtype = 'S'`, a placeholder test, a ties shape):

| | PostgreSQL | MySQL |
|---|---|---|
| Gains using a note | 7 (30, 34, 43, 48, 211, 226, 437) | 5 (15, 30, 43, 211, 226) |
| Losses using a note | 2 (41, 42: a cast of `High Grade` / `Low Grade`, which also hold `'K'`) | 2 (41, the same cast; 48, grain filter right but `LIKE '%Provision 2%'` wrong) + 1 (29: the twin note moved the answer to `schools.FundingType`) |
| Net from the notes | +5 | +2 to +3 |
| Other flips, right / wrong | 13 / 7 | 10 / 10 |
| Total | +11 (+5.6 points) | +3 (+1.5 points) |

**Most of the gap is resampling.** Most of the gap is in the flips no note explains: +6 on
PostgreSQL and 0 on MySQL.
- Haiku does not give the same answer twice. The two MySQL runs with conventions differ in one
  word of the prompt (`INTEGER` / `SIGNED`), and still disagree on 18 of the 109 questions whose
  SQL changed.
- At that rate, a paired comparison of two identical cells over 198 questions has about 33
  discordant questions. The net then varies by about ±6 questions (±3 points) from noise alone.
- The difference between the two engines' gains (8 questions) is about one standard deviation of
  that noise.
- Telling a real engine effect of that size apart would need several runs per arm.

**MySQL's K2 already answered some of what the notes fix.** 11 of PostgreSQL's 20 gains were
already right on MySQL without notes. Three of them use a note on PostgreSQL (34, 48, 437). Part of
this is the engine.
- MySQL converts text to a number when it compares it with one (`'10' > 9` is numeric).
  PostgreSQL raises an error, and SQLite compares as text.
- So a "numbers stored as text" note has less to fix on MySQL. K2 answers with a numeric cast:
  PostgreSQL 59, MySQL 39.

**The `CAST(x AS INTEGER)` note did not cause the first run's −1.5.** None of that run's final
answers kept `AS INTEGER`, because the repair round turned MySQL's syntax error into a working
cast. The fix is still right: it saves those repair rounds (260 → 249 in total), and a note should
not teach a failing form. But the 3-point difference between the two MySQL runs is within the
noise above.

**What the notes do wrong, on both engines.** These are the follow-ups (`TODO.md`):
1. **Exceptions are not a filter.** "Text holding whole numbers (also `'K'`, `'P'`)" led to
   `CAST(x AS SIGNED) <= 8` (41, and 42 for `Low Grade`). On MySQL a failed cast is silently 0, so the exceptions come
   in unnoticed. The note could say that the exceptions need their own test.
2. **A twin is not a synonym.** The twin note moved question 29 from the table the question
   names to its twin, whose values differ on some rows. The note could say to prefer the table
   that holds the attribute's own name.

**Spend:** $1.15 (PostgreSQL $0.48, MySQL $0.66 over three runs) of the $2 approved, on `ANTHROPIC_API_KEY`.
