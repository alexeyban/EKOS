# RFC 0276 — More knowledge for text-to-SQL: data conventions, query patterns, verified queries

**Status:** Accepted (2026-12-05)
**Builds on:** RFC 0240/0241 (the BIRD bench and its profiles), RFC 0242/0243 (the SQL agent),
RFC 0247 (annotations), RFC 0252 (data signals), RFC 0170 (business semantics), RFC 0273 (prompt
caching), RFC 0275 (the dialect reference)

## 1. Problem

The person asked whether EKOS could load SQL templates into the ledger, enrich it with the
database's structure, and what other knowledge could be added.

RFC 0275 showed two things:
- Haiku's failures are not syntax errors;
- local models are too weak to prepare drafts.

What is left is **knowledge**. The person chose two things to build:
- a pattern library, measured on BIRD;
- a store of verified queries, the product feature, which BIRD cannot measure (its rules forbid
  examples from the same databases).

Spend is capped at **$3** on `ANTHROPIC_API_KEY`, Claude Haiku 5.5.

## 2. What the failures lacked (Part 0, $0)

The 48 failures of K2's full tune run (`20261105T150640`, 150 of 198 correct) were read beside the
gold SQL. Gold names the cause in the report only. The tags are in
`evals/bench/bird-mini-dev/analysis/rfc0276-failures.md`.

| Tag | Missing knowledge | Failures |
|---|---|---|
| `placeholder` | `'-'` or a text of spaces means "missing" | 5 |
| `format` | numbers, years or lap times stored as text | 6 |
| `grain` | one table holds rows of two levels; a code column tells which | 3 |
| `twin` | the same attribute in two joined tables | 3 |
| `entity` | rows are printings; the thing asked about is identified by its name | 4 |
| `repeated` | one kind of value spread over numbered columns | 1 |
| `pattern` | a query shape | 3 |
| `reading` | how the question is read | 23 |

**The gate is at least 3 failures per layer.**
- Data conventions (§3) cover 22.
- Patterns (§4) cover 3.

Both pass.

## 3. Data conventions (Part A)

**Where the rules live.** `ekos-sqlgen::conventions` holds them as pure functions of what a profile
reads. The SQL that reads the data stays with the caller.

| Fact | Rule | Shown as |
|---|---|---|
| Blank of spaces | non-empty text that is only spaces | `53433 values of only spaces: a blank test needs TRIM(x) = ''` |
| Placeholder | a short value with no letter or digit, or `n/a`, `none`, `null`, `unknown`, holding ≥ 1% of rows, in a column with ≥ 20 distinct values (a code column's `'-'` is a code, not a gap) | `'-' on 125 rows means missing` |
| Text format | ≥ 75% of a text column's distinct values are integers, decimals, years, `YYYYMM` months or `M:SS.mmm` times; the exceptions are listed | `text holding times M:SS.mmm: compare as time, not as text` |
| Grain | a text column with 2–6 values, where another column is never filled for one value and mostly filled for another | `rows of different kinds: 'D' (520 rows) have no sname` |
| Twin | two text columns in different tables, ≥ 3 values each, where ≥ 80% of the smaller set is in the larger | `same values as frpm."School Type"` |
| Rows per value | a non-unique text column with ≥ 20 values and ≥ 1.5 rows per value | `≈ 3.1 rows per value` |
| Repeated group | ≥ 3 columns `<prefix><n>` of one type | a line under the table: `home_player_1 … home_player_11: one kind of value in 11 columns` |
| Sentinels | already stored (RFC 0242) | now shown in the pack too |

**Where the facts are stored.**
- The bench builds the facts at `prepare` into the profile file. The format goes to version 4; an
  older file is rebuilt.
- `ColumnProfile` and `sqlgen::ColumnStats` carry them as `Conventions`, which is left out of the
  serialisation when empty.
- They are shown only by cells with **`profile-version = 3`**. Version 2 renders byte for byte as
  before, so existing cells keep their prompts and hashes.

**Values.**
- Only counts, a format class and a few literals leave the database.
- The literals are placeholders, grain codes and format exceptions, all short codes.

## 4. Query patterns (Part B)

Entries of topic `pattern` are added to the RFC 0275 dialect references. They are in our own words;
the shapes are generic, and no benchmark query is copied:
- top-N with ties;
- strictly second highest;
- a share over a cohort counting members with no rows;
- a ratio as real with `NULLIF`;
- round half away from zero;
- an anti-join on another period;
- numbered columns as rows.

Every example runs on the engine, as in RFC 0275.

**Selection.** `ekos-sqlgen::patterns::select(question, reference)` is pure. It matches trigger
words and returns at most 4 entries.

**Cell flag.** With `patterns = true`, the entries go after the question, outside the cached
prefix.

## 5. Verified queries and the estate's SQL (Part C)

- **The source.**
  - Files `queries/**/*.sql`, each with `-- question:`, optional `-- tags:` and
    `-- verified-by:` headers.
  - Recovered as keyed `Custom("VerifiedQuery")` objects: the question, the SQL, the tables read
    (`sqlgen::analyze`), the dialect and the author.
  - Linked `ReadsFrom` to their tables at commit.
  - The file is the review: no MCP tool writes one.
- **Estate SQL.** View definitions (RFC 0169) are offered as examples labelled `estate`.
- **Retrieval.** `ekos-sqlgen::examples::similar(question, schema, k)`:
  - it scores word overlap with the question and tags, plus table overlap;
  - **an example naming a table or column the schema lacks is dropped**;
  - the agent gets a `similar_queries` tool only when examples exist;
  - `ekos sql generate` adds the top 3 after its schema.
- **The BIRD bench never uses examples.** `few-shot` stays refused, and a test holds it.
- **The CLI.** `ekos sql examples` lists them.

## 6. Annotations and confirmed meanings (Part D)

`ekos sql generate`, `ekos sql check` and the MCP agent read two more things into the schema:
- RFC 0247 annotations that apply now (`annotations::applicable`):
  - synonyms join `Column.synonyms` / `Table.synonyms`;
  - rules (`DefaultFilter`, `Exclude`, `Unit`, `PreferredJoin`) and free-text instructions go into
    `Table.notes`;
- RFC 0170 `EnumMeaning`s with status `confirmed`, as a column note.

Hypotheses are never shown.

## 7. Measurement (≤ $3)

The cells are in `evals/bench/bird-mini-dev/configs/anthropic-haiku/`. Each is K2 with
`provider = "anthropic"` and `prompt-cache = true`.

| Cell | Adds | Split |
|---|---|---|
| `k2-know` | §3 (`profile-version = 3`) | tune |
| `k2-know-pat` | §3 + §4 | tune |
| `k2` and the better arm | — | hold, paired, McNemar |

- Each tune arm is compared with the 2026-11-05 K2 tune report (the same model).
- **Hold runs only if a tune arm gains at least 2 points.**
- The hold report says the cells were tuned on tune and that hold was read before.

### 7.1 Result (2026-12-05)

Haiku 5.5 through Anthropic's API, prompt caching on. Spend **$1.44 of the $3** approved.

| Split | K2 | K2-know (conventions) | K2-know-pat (+ shapes) |
|---|---|---|---|
| tune (198), same route | 74.7% | **79.3%** (+4.5, p = 0.19) | 78.8% (+4.0, p = 0.23) |
| hold (302), paired | 75.5% | **77.8%** (+2.3, 95% CI [−1.7, +6.6], p = 0.34) | not run |

- **The data's conventions help, by about 2–4 points.** On tune they fixed 13 of the 22 failures
  they targeted: the `rtype` grain (15, 34, 43), the twin (123), the spaces (211, 226), the lap
  times (265, 277), `'-'` (347, 375, 378) and rows per value (71, 110). On hold the gain holds
  (23 questions won, 16 lost) but is not significant at 302 questions.
- **Query shapes add nothing on top** (−0.5 on tune). They were not run on hold.
- The other changes either way are mostly the same model answering differently from run to run:
  K2 itself moved from 75.8% (OpenCode Zen, November) to 74.7% (Anthropic, today) on the same
  questions.
- The hold report carries its caveat: the cells were tuned on tune, and K2's hold was read before.

## 8. Tests

- `conventions`: every rule, with negative cases. These include a code column's `'-'`, an id
  column, and dates, which are not flagged.
- The profile on a fixture SQLite database.
- Version 2 renders unchanged; old cell hashes are unchanged.
- Patterns: the examples run (SQLite; PostgreSQL in the live suite), and trigger cases.
- `VerifiedQuery`: recovery from a fixture project, `ReadsFrom`, the registry guard, stale examples
  dropped, and ranking.
- Annotations and confirmed meanings rendered, and hypotheses not.
- The bench refuses examples.
