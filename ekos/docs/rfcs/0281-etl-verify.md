# RFC 0281 — `etl-verify`: a shared verifier, generated test data and a mutation check

**Status:** Accepted (2026-12-08)
**Umbrella:** RFC 0278 (slice S5, plan Phase 3.1, 3.4 and 3.5). **Builds on:** RFC 0268 phase 3 (the Talend
differential run, `talend-dbt::verify`, `lakehouse talend verify`), RFC 0266 (engine-neutral crates moved out of
one translator), RFC 0202 (the relational IR the generator reads).
**Code:** `ekos-lakehouse` — new crate `crates/etl-verify`; `talend-dbt` (re-exports it), `lakehouse-ext`
(`talend verify` gains the per-column report, tolerances and the mutation check), `scripts/talend-sandbox`
(a run from generated inputs). No EKOS code.

## Problem

Only Talend can be proved by execution today, and the proof is weaker than it looks.

1. **The comparer lives in `talend-dbt::verify`.** File readers, value normalisation, the multiset comparison and
   the choice of columns are engine-neutral, but S6 (Pentaho runner) and S8 (Talend on Linux) would have to
   depend on the Talend translator to reach them.
2. **A difference says too little.** `Outcome::Differs` gives row counts and up to five whole rows each side. On a
   17-column table nobody can see which column is wrong. There is no tolerance at all: a float written
   `0.30000000000000004` by Java and `0.3` by Trino differs, and nothing in the report says equality was exact.
3. **"Equal" is only as strong as the data.** Fixture B verifies equal on all three gold models (devlog_30:
   `DIM_CALENDRIER` 2,192 rows, two snapshots of 3 rows). Its inputs are the project's own files. Nothing measures
   whether those rows could tell a correct model from a wrong one: a filter that is never on its boundary, a lookup
   that never misses, a join key never duplicated, all pass whatever the translation does there.
4. **There is no test data except the customer's.** A project shipped without sample inputs cannot be verified at
   all, and a project's own inputs rarely hold the known traps (null vs empty string, a leap day, integer division).

The comparer's control (one dbt row removed must be found) proves the comparer works. Nothing yet proves the data
does.

## Design

### 1. The crate (`crates/etl-verify`), pure

Moved unchanged from `talend-dbt::verify`, which re-exports them so no caller changes in this step:
`parse_file`, `parse_xlsx`, `java_date`, `mask_matches`, `parse_pg_csv`, `normalize`, `compare`,
`columns_to_compare`, `Outcome`, `ModelCheck`. `file_specs` stays in `talend-dbt`: it reads a Talend `Project`.

Engine-neutral names: the two sides are `legacy` and `dbt`. `Outcome::Differs` fields become `legacy_rows`,
`only_legacy`, `only_legacy_count` (the report's JSON changes spelling once; §Exit says what "unchanged" means).

The control moves too: `control(columns, legacy, dbt) -> Control` removes one dbt row from a model that compared
equal with rows and requires exactly that row back as `only_legacy_count: 1`. Every caller runs it; a report
without a control result is refused by the report writer (`Report::new` takes it as an argument).

Dependencies: `serde`, `calamine` (for `parse_xlsx`, as now), `sqlparser` (§4). No translator crate, no Trino
client: executing SQL stays the caller's.

### 2. Per-column differences

When a model differs, `compare` adds `columns: Vec<ColumnDiff>`, computed two ways and labelled with which:

- **By key**, when the caller passes the model's key (a merge's or snapshot's `unique_key`, a keyed replace's key,
  from the translation report): rows are paired by key; for each column, the count of pairs whose values differ
  and up to 20 pairs `(key, legacy value, dbt value)`. Keys present on one side only are counted separately.
- **By column alone**, otherwise: each column's multiset of normalised values on both sides; a column whose
  multisets differ is listed with the counts on each side only and up to 20 values each. This needs no key and
  never pairs rows wrongly; it can miss a difference that only swaps values between rows, which the row-level
  result above still catches.

Whole-row samples grow from 5 to 20 each side, as the plan asks.

### 3. Tolerances, printed, never silent

```rust
pub struct Tolerance {
    /// Numbers rounded half-even to this many decimals on both sides before comparing.
    pub decimals: Option<u32>,
    /// Timestamp fractions truncated to this many digits on both sides.
    pub fraction_digits: Option<u32>,
}
```

Default: both `None`, i.e. exact after `normalize` (what verify does today). A tolerance is set per run
(`--decimals N`, `--fraction-digits N`) and is written into the report's header and into every `ModelCheck` it
touched, with the number of values it changed (`tolerance_applied: {decimals: 41}`), so a reader sees that equality
was not exact and where. Rounding rather than an epsilon keeps the multiset comparison exact and deterministic; two
values on either side of a rounding boundary still differ, which errs towards reporting a difference.

### 4. The mutation check (`etl_verify::mutate`)

For each model that compared **equal with rows**, a few wrong versions of its SQL are built and compared with the
same legacy table. Each wrong version should differ. A wrong version that still compares equal means the data
cannot tell it from the real model.

- **What is mutated:** the executable Trino SQL the verifier builds (refs resolved, the run's incremental branch
  chosen), parsed with sqlparser's Generic dialect. A model whose SQL does not parse is `not_run` with the parser's
  message.
- **Printer control first:** the unmutated statement, re-printed by sqlparser, is built and compared. If it is not
  equal, the printer changed its meaning and the model's mutation result is `not_run` ("re-printed SQL is not
  equal"). No mutant is trusted otherwise.
- **Operators**, in this order, each at most once per model, the first site in pre-order of the statement; then
  second sites in the same order until the model has 5 mutants or no sites remain:

  | Id | Mutation |
  |---|---|
  | `cmp` | a comparison flipped: `<`↔`<=`, `>`↔`>=`, `=`→`<>`, `<>`→`=` |
  | `drop_pred` | one conjunct removed from a `WHERE`, `HAVING` or join `ON` (the whole clause when it has one) |
  | `join` | `LEFT JOIN`→`JOIN`, `JOIN`→`LEFT JOIN` |
  | `const` | an integer `n`→`n+1`, a decimal's last digit +1, a string `'x'`→`'x~'` |
  | `null` | `COALESCE(a, …)`→`a`; `IS NULL`↔`IS NOT NULL` |

- **Ids are stable:** `<model>:<operator>:<n>` plus a hash of the mutated text, so a person's reason for a
  surviving mutant (an equivalent mutant: e.g. `LEFT`→`INNER` where every row must match by a foreign key) stays
  attached across runs. Reasons are read from `<pkg>.mutation-reasons.json`, written by a person; the tool never
  writes one.
- **Score:** per model and in total, `killed / (mutants − not_run)`. Surviving mutants are listed with their
  operator, the changed SQL fragment and the reason if a person gave one. Below 100% without a reason the summary
  says the data is too weak for that model; the verdict of the model itself (equal) is unchanged.

Runtime cost is one extra build and comparison per mutant (at most 6 per model, with the printer control), in the
same throwaway Trino.

### 5. Generated test data (`etl_verify::gen`)

A generator that builds input rows from the IR (`etl-rel::Ir`, so Pentaho and Talend alike) and the source
schemas. Deterministic: no random numbers; the same IR gives the same rows in the same order.

**What it reads from the IR,** each traced back to a source column through `Project` items that pass a field
through (renamed or not):

| IR fact | Rows it adds |
|---|---|
| `Filter` / `Statement` predicate `field op literal` (and `AND`/`OR` of them, `IN`, `IS NULL`, `BETWEEN`) | the literal, just below and just above it (by type), null |
| `Join` / `Lookup` keys | a key on both sides, one only in the main input, one only in the lookup; for a `Lookup` with a table, a second lookup row with the same key |
| `Aggregate.group_by`, `Distinct.keys`, a `Sink` upsert / merge key | two rows with the same key and different other values |
| every source column, by `KType` and declared `length` / `precision` | null; for text also `""` (Kettle reads it as null, Talend does not), a leading/trailing space, a non-ASCII value, a value at the declared length; for integers 0, −1, a value whose division by 2 or 3 is not whole; for decimals a value at the declared scale; for dates 29 Feb 2024, 31 Dec, 1 Jan, a time in the hour a European DST change skips (2024-03-31 02:30) |

A fact that cannot be traced to a source column (a predicate over a computed field, a source query whose select
list is not plain columns) is listed in `Dataset.untraced` with the step and why, never guessed at.

**Shape:** one base row per source (a valid typical value per column), then one row per probe that changes only the
columns the probe is about (one factor at a time), so a difference points at one fact. Join probes write matching
rows in both sources. At most `max_rows` per source (default 500); probes cut by the cap are listed. Every row
carries its `purpose` (`"filter amount > 100 at step X: just above"`), kept beside the data in `purposes.json`.

**Writers:** a CSV for a database source (loaded by the runner, S6/S8), and, for a file source, the file in the
component's own format, the inverse of `parse_file`: separator, header lines, encoding, line ending. A file a
writer produces must read back through `parse_file` to the same rows (tested for every spec of fixtures B–E).

Order of preference stays the plan's: a customer's sample, then the project's own inputs, then the generator. A
verification report records which one it ran on (`data: own | sample | generated`).

### 6. `lakehouse talend verify` changes

`talend verify` calls `etl-verify` directly (not through the re-export), passes each gold model's key for §2, takes
`--decimals` / `--fraction-digits`, and runs §4 after the comparison of run 1 unless `--no-mutants`. The
verification JSON gains `tolerance`, `data`, per-model `columns` and `mutation`, and a top-level `mutation_score`.
The one-line summary adds `mutants: K/N killed`.

`scripts/talend-sandbox` gains `gen-inputs`: it writes the generator's files for a project into a run directory in
the layout `plan.json`'s `inputs` expects, so the existing VM runner runs the built jobs on them unchanged.

### Not in this slice

- **Path coverage** (Phase 3.5's first bullet: rows per hop on the legacy side). It needs per-link row counts from
  the legacy run, which the runners produce: Kettle step metrics in S6, the Talend run log in S8. The generator's
  `purposes.json` is what those counts will be checked against.
- **A Pentaho caller.** Pentaho has no runner until S6; this slice gives it the crate and generator, proved on a
  real Kettle sample's IR (below), not by execution.
- **`VerificationRun` facts** in the ledger (S11).

## Tests first

1. **Move:** the existing `talend-dbt` verify tests run unchanged against the re-export, and again from
   `etl-verify` itself.
2. **Per-column report:** a table with one wrong column gives exactly that column, by key and by column alone; a
   value swapped between two rows is caught by the row result and not reported by column alone (stated, tested).
3. **Tolerance:** `0.30000000000000004` vs `0.3` differs with none, is equal with `decimals = 6` and the report
   counts the one rounded value; `0.0000005` vs `0.0000004` at `decimals = 6` still differs (boundary).
4. **Mutation operators:** each operator on a small statement gives the expected text; the ids are stable across two
   runs; a statement sqlparser cannot print back is `not_run`.
5. **Mutation scoring without Trino:** the check takes the executor as a function; a test passes one that returns
   fixed results to prove the scoring, the printer control and the reasons file. Real execution is the fixture B run
   below.
6. **Generator:** on a hand-built IR, each fact adds its rows with their purposes; an untraceable predicate lands in
   `untraced`; the output is byte-identical across runs; the cap lists what it cut.
7. **Generator on real IR:** fixture B's lowered jobs and a real Pentaho sample with a Filter rows and a Stream
   lookup (from the corpus, fetched, not vendored): every filter and lookup either produces probes or is listed as
   untraced, with the counts pinned.
8. **Writers:** for every file spec of fixtures B–E, write then `parse_file` gives the same rows.

## Exit

- `cargo test` / clippy / fmt green in both repos; corpus-eval scoreboard rerun and compared (no translator change is
  expected, so no movement).
- **Fixture B unchanged on the new crate:** `lakehouse talend verify` on the saved run `b-20261122-1804` (both runs,
  Linux, a throwaway Trino; no VM needed) gives the same per-model result, row counts and control outcome as the
  current code. Field spellings (`talend_*` → `legacy_*`) and the larger sample size are the only report changes.
- **Mutation score reported** on fixture B with its own inputs.
- **Generated inputs, run in the sandbox VM:** fixture B's jobs on `gen-inputs` files, then verify. Reported: the
  models' results, the mutation score with generated inputs next to the score with the project's own, and each
  surviving mutant with why it survives. If a generated row makes a model differ, that is a finding about the
  translation (or about Talend's semantics) and goes into the devlog and the TODO, not into the generator.
- Devlog with before/after numbers; commits pushed to main.

## Result (2026-12-08, devlog_379; lakehouse devlog_36)

| | Own inputs (`b-20261122-1804`) | Generated inputs (`b-gen-20261208d`) |
|---|---|---|
| Run 1 | 3 equal, 0 differ, 12 not verified; control passed | 3 equal, 0 differ, 12 not verified; control passed |
| Rows compared (`DIM_CALENDRIER` · `ODS_CATEGORIE` · `ODS_TYPE_CLIENT`) | 2 192 · 3 · 3 | 2 192 · 5 · 5 |
| Mutation score | **8 / 11 killed** | **8 / 11 killed**, the same three survivors |

- **Fixture B unchanged on the new crate.** The report the new code writes for the saved run, with `talend_*`
  read as `legacy_*` and the new fields left out, is field for field the old code's (old binary built from the
  previous commit, both on one Trino). Run 2 also unchanged: 1 equal, 2 differ, now with `by_column` on the two
  differing models.
- **The three survivors, and why no input row kills them:** in `ODS_CATEGORIE` and `ODS_TYPE_CLIENT` the `ELSE 0`
  of the snapshot's active flag (`CASE WHEN dbt_valid_to IS NULL THEN 1 ELSE 0`) needs a closed version, which only
  a second run produces; in `DIM_CALENDRIER` `coalesce(month(d) - 1 < 6, false)` → without `coalesce` is equivalent
  because the job generates its own dates and none is null. They are reasons for a person to write, not generator
  gaps.
- **Generated inputs:** fixture B — 6 file sources, 115 rows, 21 probes left out (a value the file cannot hold),
  62 IR facts untraced (25 predicates that do not compare one field with literals, 20 keys over more than one
  source, 17 computed fields or keys). The jobs ran them in the sandbox without an error, and every model compared
  equal: no translation finding. Fixtures C–E read back through every file component; Pentaho's *Getting Started*
  sample: 2 sources, 1 filter probe, 10 key probes, nothing untraced.
- **Corpus-eval:** no translator changed; `compare` reports no regression.

**Changed during the run:**

- **Mutant ids were not stable across runs.** The hash covered the executable SQL, which names the run's own Trino
  schemas (`v<random>_…`), so the same mutation had a new id each run and a person's reason would never attach
  again. `mutate::check` now takes `volatile` (the run's prefix), left out of the hash and of the shown fragments;
  tested with two prefixes, and without the hint the ids differ.
- **`US-ASCII` files** (fixtures D and E) are read as Java reads them (a byte above 0x7F becomes U+FFFD) and written
  only when every value is ASCII: fixture D's `SSS1` and E's `POC_DataCloud` now get generated files.

## Open questions

1. **Is 5 mutants per model enough?** It keeps a run short. The order of operators puts one of each kind first, so
   a model with few sites still gets each kind. Raise it if fixture B's score is 100% on its own inputs.
2. **Who writes `mutation-reasons.json`?** A person, by hand, in this slice. A console action is S11/S12 material.
