# Devlog 371 — More knowledge for text-to-SQL: data conventions, query shapes, verified queries

**Date:** 2026-12-05
**PRs:** none (pushed to main after local gates)
**Branch:** main

---

## Summary

The person asked whether EKOS could load SQL templates into the ledger, enrich it with the
database's structure, and what other knowledge could be added. RFC 0275 had already shown that
Haiku's failures are not syntax errors, and that local models are too weak to prepare drafts. So
RFC 0276 adds knowledge, in four kinds:

- the conventions the data follows, which the schema does not state;
- general query shapes, taken from the dialect reference;
- verified queries and view definitions, as examples for `ekos sql generate`;
- shared, approved annotations and confirmed code meanings.

The first two are measured on BIRD (§ Measurement). The last two serve real estates, which BIRD
cannot measure.

---

## RFC 0276 Part 0 — what K2's failures lacked ($0)

The 48 failures of K2's full tune run (150 / 198) were read beside the gold SQL. Gold was used to
name the cause only; `analysis/rfc0276-failures.md` holds ids and tags, no gold text.

| Tag | Missing knowledge | Failures |
|---|---|---|
| placeholder | `'-'` or a text of spaces means missing | 5 |
| format | numbers, years or lap times stored as text | 6 |
| grain | `satscores.rtype`: `'D'` (district) rows never fill `sname` | 3 |
| twin | `frpm."School Type"` = `schools.SOCType`; `FundingType` = `Charter Funding Type` | 3 |
| entity | a card's rows are its printings; the card is its name | 4 |
| repeated | `home_player_1 … 11` | 1 |
| pattern | ties, an anti-join on another year, a cohort mean | 3 |
| reading | how the question is read | 23 |

**The data-knowledge kinds (the first six rows) cover 22 of the 48 failures. Nearly half are
readings of the question,** which no schema knowledge reaches.

---

## RFC 0276 Part A — the data's conventions

### What was built

| Component | What it does |
|---|---|
| `sqlgen::conventions` | Pure rules over counts and samples: placeholders, text formats, grain, twins, rows per value, numbered column groups, with prompt wording |
| Bench profile v6 | `prepare` reads the counts (blank-of-spaces, frequent short values, per-value filled counts) and keeps the facts per column |
| `profile-version = 3` cells | Show them in the pack and through `describe_table`; older cells get the profile with conventions stripped, so their tools answer as before |

### Implementation details worth remembering

- **The first rules were too loose on real data.**
  - In the lab column `crp`, `'-'` and `'+'` mean negative and positive results. They were
    flagged as "missing".
  - Id columns (`setCode`, `link_to_member`) were reported as twins.
  - `Team_Attributes.date` was reported as a grain.
  - Text id columns (`mcmId`) were reported as numbers.

  The fixes:
  - no placeholder in a column of numbers stored as text;
  - no `+` as a placeholder;
  - twins must have different names, and neither may be an id or code;
  - no grain over date-like values;
  - "never filled" needs ≥ 90% filled on another kind;
  - rows per value only between 1.5 and 10 (beyond that it is a category).
- **The first full `prepare` panicked:** `v[..4]` cut inside `é`. Real data found what the
  fixtures did not. The check now reads characters.
- The schema text grows 1–11% per database.

---

## RFC 0276 Part B — query shapes

Six entries of topic `pattern` were added to both the SQLite and PostgreSQL references:
- ties;
- strictly second highest;
- a share over a whole cohort;
- a percentage with `NULLIF`;
- absent in another period;
- numbered columns as rows.

`sqlgen::patterns::select` picks up to 4 by the question's words, matched at word boundaries
(`rate` never matches `separate`). The unpivot shape is offered only when the question names a word
of a numbered group. Cell flag `patterns = true` puts them after the question, outside the cached
prefix. Every example runs on SQLite, and on PostgreSQL 14 in the live test.

---

## RFC 0276 Part C — verified queries and estate SQL

### What was built

| Component | What it does |
|---|---|
| `recovery::verified_query_analyzer` | A `.sql` file under `queries/` with `-- question:` and a filled `-- verified-by:` → keyed `VerifiedQuery` (question, SQL, tags, tables read, author, `status: stated`) + `Contains` from its file |
| `procedure_lineage` | `ReadsFrom` from a verified query to its tables, by unique name |
| `view_analyzer` v6 | Keeps the view's `definition`, so views are estate examples |
| `sqlgen::examples` | `from_objects`, `similar` (word overlap with question and tags, ×2, plus with tables and name), `fits` (the example must parse and name only known tables and columns), `render` |
| Agent | `similar_queries` tool, offered only when the schema has examples (`protocol_for`); prompts without examples are unchanged |
| CLI | `ekos sql examples [--table] [--json]`; `ekos sql generate --save-as FILE` writes an unsigned draft (never overwrites); `schema_for` keeps only examples in the latest `ckm/model.json` |

### Decisions

- **An empty `verified-by` line makes a draft.** `--save-as` can write into `queries/` without
  anything being taken as verified until a person signs it.
- **Stale examples are dropped by checking them against the current schema, not by trusting
  dates.** A renamed column fails `analyze`'s unresolved-column check.
- **The BIRD bench never has examples.** BIRD forbids examples from its own databases; a test holds
  `sqlgen_schema(...).examples` empty.

---

## RFC 0276 Part D — what people stated

`sqlgen::knowledge::add_stated_knowledge`:
- RFC 0247 annotations that are shared, approved and active for the target's current digest.
  Rules become sentences in `Table.notes` (`by agreement, queries on this table keep only rows
  where rtype = 'S'`). Free text is marked as a person's note. Synonyms join the table's synonyms.
- RFC 0170 `EnumMeaning`s with status `confirmed`: `rtype codes (confirmed): D = district; S =
  school`.

---

## Measurement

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

---

## Knowledge Captured

- **`ANTHROPIC_API_KEY` in the shell makes `ekos recover` call Anthropic.** The `sql-naming` route
  defaults to Anthropic when the key is set. `cli/tests/run_log.rs` then fails ("no model call"),
  and every test pipeline is billed (about $0.003 per recover).
  - Run tests and fixtures with `env -u ANTHROPIC_API_KEY`.
  - This session's test runs cost a few cents this way.
- **A profile's text facts need real data to tune.** Every rule here was right on its fixture and
  wrong somewhere in BIRD's 11 databases. Run `prepare` and read every flagged column before
  trusting a new rule.
- **In BIRD, a code column's `'-'` is a value** (`Admission '-'` = outpatient, `bond_type '-'` =
  single bond). Only a column with many distinct values can have a placeholder.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0276-sql-knowledge-patterns-verified-queries.md` | new RFC |
| `ekos/crates/sqlgen/src/{conventions,patterns,examples,knowledge}.rs` | new modules |
| `ekos/crates/sqlgen/src/{schema,agent,lib}.rs` | `ColumnStats.conventions`, `Table.notes`, `Schema.examples`, `similar_queries` |
| `ekos/crates/evals/src/bench/{context,bird,mod,fixture}.rs` | profile v6, `Shown.conventions`, `patterns` flag |
| `ekos/crates/recovery/src/{verified_query_analyzer,view_analyzer,lib}.rs` | `VerifiedQuery`; view `definition` |
| `ekos/crates/semantic/src/procedure_lineage.rs`, `ekos/crates/kir/src/custom_kinds.rs` | links, registry row |
| `ekos/plugins/sql-dialect-{sqlite,postgres}/src/reference.rs` | pattern entries |
| `ekos/crates/cli/src/{app.rs,commands/{sql_check,recover,eval_bench,catalogue}.rs}` | `sql examples`, `--save-as`, wiring |
| `evals/bench/bird-mini-dev/{configs/anthropic-haiku/*,analysis/rfc0276-failures.md}` | cells, tags |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | docs |
