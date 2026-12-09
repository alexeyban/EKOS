# RFC 0286 — Semi-structured transforms and the Pentaho expression tail, each verified by execution

**Status:** Accepted (2026-12-09)
**Umbrella:** RFC 0278 (slice S10, plan C7 and C8).
**Builds on:** RFC 0202 (Kettle expressions, `script.rs`), RFC 0267 (`talend-rel`), RFC 0279 (landed files),
RFC 0280 (`source_sql::to_trino` per engine), RFC 0281 (`etl-verify`), RFC 0282 (Pentaho Docker runner),
RFC 0284 (Talend Linux runner, the Studio's code generator), RFC 0285 (`orchestrated`, the corpus numbers).
**Code:** `ekos-lakehouse` only: `etl-rel` (one new op), `kettle-rel`, `kettle-expr`, `talend-rel`, `etl-dbt`
(`source_sql`), `pentaho-dbt`, `talend-dbt`, `lakehouse-ext` (verify), `scripts/pentaho-sandbox`,
`scripts/talend-sandbox`, `tools/corpus-eval`. No EKOS code.
**Result:** below (devlog_384; lakehouse devlog_41).

## Problem

After S9 these are the largest gaps whose cause is a step or an expression the translator does not lower
(scoreboard of 9 Dec 2026, native mode; a gap counted once per step or component):

| Gap | Count | Projects |
|---|---:|---|
| MySQL `group_concat(…)` in source SQL («no checked Trino equivalent») | 44 steps, 295 calls | CGIAR, MARLO-BI, MOTECH-BI |
| Kettle JavaScript in compatibility mode (the Kettle 2 API) | 43 | breadboard (34), samples, eawag, SICONV |
| Talend `tXMLMap` | 43 | AODN, Packt Cookbook |
| Kettle Split field to rows | 30 | MARLO-BI, national-voter-file, Packt, transmart |
| Kettle Data validator | 18 | monitoramentopde, samples |
| Kettle Add XML / XML input stream | 17 / 17 | monitoramentopde, rir-gov-bg, samples, TPC-DI |
| Talend `tExtractJSONFields` | 16 | World Bank, EEA, UTBM, fixtures C and D |
| Kettle Generate random value | 13 | monitoramentopde, Packt, samples |
| Talend `tExtractDelimitedFields` / `tNormalize` / `tDenormalize` | 12 / 4 / 2 | Packt (both), opengeoportal, fixture D |
| Kettle Row normaliser / Row denormaliser / Field splitter | 10 / 4 / 3 | monitoramentopde, samples, national-voter-file |

Each blocks every step after it. The plan's bar for this slice is strict: **each new lowering verified by
execution** (RFC 0278 Principle 2). That is the hard part, not the SQL: the public sample transformations that
use these steps end in a Dummy step or nothing, so neither a table nor a file shows their rows, and `pentaho
verify` (RFC 0282) compares only target tables.

## Design

### 1. Probe points: verifying one step's output

A **probe** is a step whose output stream the runner captures and the verifier compares, whatever comes after it.

- **Plan.** A sandbox plan gains `probes: [{ "transformation": "<path>", "step": "<name>" }]` (Talend:
  `{ "job": …, "component": …, "connector": "FLOW" }`).
- **Runner, Kettle** (`scripts/pentaho-sandbox`): in the **sandbox's copy** of the `.ktr` (the project is never
  changed), add a Text file output step fed by the probed step (a copy of its hop, so the existing hops keep
  working), writing every field as text, no header, a fixed separator and enclosure, dates as
  `yyyy-MM-dd HH:mm:ss.SSS`, numbers without grouping. The file is dumped as `out/r1/probes/<n>.csv`. The
  manifest records each injected step, so a report can say what was added and why.
- **Runner, Talend** (`scripts/talend-sandbox`): the same in the copy of the `.item`: a `tFileOutputDelimited`
  on a new `FLOW` link from the probed component, then the job is generated with the Studio's own code generator
  (RFC 0284). A job the generator cannot build is not probed, and the report says so.
- **Translation.** For a probed step the translator writes a **probe model** (`probe__<file>__<step>`, schema
  `probes`, never deployed: written only by `verify`) whose SQL is the IR node of that step, rendered as models
  are.
- **Verifier.** `pentaho verify` / `talend verify` compare each probe model with its probe file, through
  `etl-verify` as targets are compared: multiset, the same normalisation, the control, the mutation check. The
  report gets a `probes` section beside `models`.

Probes make every step type verifiable on the real sample transformations, with no file of ours.

### 2. Semi-structured steps (C7)

A new relational op, **`Op::Unnest`**: one input row → zero or more rows, from an array expression, with the
element and its 1-based ordinal as new fields:

```text
Unnest { array: Expr, element: String, ordinal: Option<String>, keep_empty: bool }
```

It renders as `CROSS JOIN UNNEST(<array>) WITH ORDINALITY AS u(<element>, <ordinal>)`, or as a `LEFT JOIN … ON
TRUE` when `keep_empty` (a row whose array is empty or null is kept with null element). Kettle and Talend
split on a **literal** separator unless they say regex; Trino's `split` is literal, `regexp_split` is the regex
form.

| Step | Lowering |
|---|---|
| Kettle Split field to rows | `Unnest(split(field, sep))` (or `regexp_split` when `delimiter_is_regex`); the row-number field is the ordinal, reset per row (`resetrownumber`) or a running count over the input order (a window); an empty or null field: Kettle emits one row with an empty value, so `keep_empty` with `''` — checked by a probe |
| Kettle Field splitter | `split_part`-like positions with `element_at(split(f, sep), i)`; Kettle's trimming and conversion per field as Text file input converts (RFC 0279 code) |
| Kettle Row normaliser | `Unnest` over an array of `ROW(type value, field values…)` built from the step's field groups: one output row per type |
| Kettle Row denormaliser | `Aggregate` grouped by the group fields, one column per target with the step's aggregation (first, last, sum, min, max, count, concat comma) over `CASE WHEN key = value THEN field END`; first and last need the input order (a window `ordinal`) |
| Kettle Json input (source in a field) | `json_extract` / `json_extract_scalar` per field over the field; a path with `[*]` or `..` loops → `Unnest(CAST(json_extract(…) AS array(json)))` |
| Talend `tExtractDelimitedFields` | as Field splitter, with the component's separator, trim and «check each row structure» (a short row: Talend fails the row; gap unless the reject flow is used) |
| Talend `tNormalize` | `Unnest(split(field, sep))`, with «discard trailing empty» and «deduplicate» as filters / `array_distinct` |
| Talend `tDenormalize` | `Aggregate` with `array_join(array_agg(field ORDER BY ordinal), sep)` per column; «merge same value» → `array_distinct` |
| Talend `tExtractJSONFields` (JSONPath read mode) | the loop query → `Unnest(CAST(json_extract(field, loop) AS array(json)))`, each mapping → `json_extract_scalar(element, path)`; the XPath read mode and paths Trino's JSONPath lacks (filters `?()`, `..` beyond the loop) stay gaps with the path named |

`tXMLMap`, `tWriteXMLField`, Add XML and XML input stream stay gaps: Trino has no XML functions, and every
`tXMLMap` in the corpus maps documents (`id_Document` columns). The gap reads «XML is outside the lakehouse's SQL
(RFC 0286)», and the evidence pack (S11) lists them as manual work.

### 3. The Pentaho expression tail (C8)

- **JavaScript compatibility mode** (Kettle 2 API, `<compatible>Y</compatible>`). `kettle-expr::script` gains a
  compatibility mode. In it a field name is a Value object: the methods used on the corpus are lowered
  (`getString`, `getInteger`, `getNumber`, `getDate`, `getBoolean`, `isNull`, `setValue`, `setNull`, `trim`,
  `upper`, `lower`, `Clone`, and JavaScript's own `indexOf`, `replace`, `substr`, `split`, `length`, `round`,
  `floor`). Assigning to a field changes that field in the output, which modern mode does not do. Everything
  else stays a gap with the method named: `LookupService`, dialogs, `getBytes`, Java class calls. Each method's
  translation is checked against Kettle by a probe.
- **Data validator.** Each rule becomes a predicate: null allowed, min/max length, min/max value, a regular
  expression to match or not match, start/end string, an allowed-values list, type and conversion mask. Rows
  that pass go to the main output. Rows that fail go to the error output, if one is linked, with the validator's
  error fields. A rule reading another step's values is a gap.
- **Generate random value.** `random()`, `uuid()` and `random()`-based strings are translated. The columns are
  marked as random. The verifier leaves them out by name, as it leaves out clock columns, and checks only that
  they are not null and have the step's type. The report says so.
- **MySQL `group_concat`** in source SQL (`source_sql::to_trino`, MySQL arm):
  `group_concat([DISTINCT] x … [ORDER BY …] [SEPARATOR s])` becomes `array_join(array_agg([DISTINCT] x [ORDER BY …]), s)`.
  The default separator is `,`. `CONCAT(...)` arguments are joined first. There are two caveats:
  - Without `ORDER BY` the order is arbitrary in both engines. The model is `rewritten` with a note.
  - MySQL cuts the result at `group_concat_max_len` (1024 bytes by default); Trino does not. The note says so,
    and a probe that hits the limit shows it as a difference, never silently.

  Every rewrite form is checked on MySQL and Trino with the RFC 0280 live harness.

### 4. Proof

- **Unit tests, written first:** each lowering on minimal XML; the corner cases (empty and null field, separator at
  either end, regex separator, ordinal reset, denormaliser first/last); JSONPath forms accepted and refused;
  every `group_concat` form; each compatibility-mode method.
- **Execution:**
  - *Pentaho samples (pentaho-kettle, Apache-2.0)*, probes on: Split field to rows, Field splitter (two),
    Row normaliser (three), Row denormaliser (four), Json input from a field, Data validator (two), Generate
    random value, the compatibility-mode scripts. Exit check: every probe equal, or not verified with its reason;
    none differs.
  - *Talend*: probes on `tNormalize`, `tDenormalize` and `tExtractDelimitedFields` in Packt «Getting started», and
    `tExtractJSONFields` in fixture D, where the code generator builds the job. Each probe is either verified or
    listed as not built, with the reason.
  - *`group_concat`*: the RFC 0280 live harness (MySQL + Trino), every form found on the corpus.
- **Unchanged:** the fixture B, SICONV, TPC-DI and samples verify reports, byte-identical apart from the new
  `probes` section and newly built models; the scoreboard rerun, `compare` passing or each move explained.

## Out of scope

XML of any kind (above); `tXMLMap` with no document column (none on the corpus); Kettle's JavaScript modern-mode
gaps other than the methods above; user-defined database functions (`is_innovation_excluded(…)` in MARLO-BI)
— a routine in the source database, for RFC 0283-style catalogues later.

## Owner's decisions (2026-12-09)

| Question | Decision |
|---|---|
| Probes: the runner adds an output step to its own copy of a job or transformation | **yes**, recorded in the manifest |
| A Talend lowering whose fixture job the code generator cannot build | **stays a gap** until a probe on a real job verifies it |
| Generate random value | **translated**; its columns left out of the comparison by name (like clock columns), type and non-null checked |

## Result (2026-12-09, devlog_384; lakehouse devlog_41)

**Exit check met for what shipped: every new lowering is verified by execution, none differs.**

| Fixture | How | Result |
|---|---|---|
| Kettle samples (`samples-probes.json`, 12 transformations, 20 probes) | probes on Split field to rows, Field splitter (2), Row normaliser (4), Row denormaliser (4), Generate random value, Data validator (8) | **19 equal**, 0 differ, 1 a reported gap |
| Packt «Getting started», Chapter 5 (`packt-probes.json`) | jobs generated by the Studio's code generator (S8), run on Linux; probes on the files they write | `tNormalize`, `tDenormalize`, `tExtractDelimitedFields` **equal** |
| MySQL `group_concat` | the RFC 0280 live harness: MySQL 8.4 runs the original, Trino the rewrite | 5 forms the same; the case-insensitive ordering differs, as the collation note says |

The probes found five errors in the first lowerings, each fixed before shipping:
- a denormaliser drops a value field from its output even when it is also a group field;
- Kettle writes a date as text with the field's own format, which the IR does not keep: now a gap;
- a validator rejects a value whose type is not the declared one;
- a Row generator with no field had no SQL;
- the walker's error-hop note was wrong for a validator, which routes those rows on purpose.

The MySQL harness found two more:
- Trino accepts `DISTINCT` only with an `ORDER BY` on its argument, so the distinct values are sorted as
  an array;
- MySQL's `CONCAT` prints numbers as text, which Trino's `concat` refuses. Every MySQL `CONCAT` argument
  now goes through `format('%s', …)`, with NULL kept.

**Numbers** (scoreboard; `compare` passes, no regression):

| | Before (S9) | After |
|---|---|---|
| Pentaho translated / (translated + root causes) | 5 611 / 8 902 | **5 950 / 9 155** |
| Pentaho, PostgreSQL mode | 5 436 / 8 773 | **5 712 / 8 979** |
| Talend translated / components | 2 458 / 3 521 | **2 462 / 3 521** |
| Kettle Split field to rows / Data validator / Generate random value / Row (de)normaliser / Split fields gaps | 30 / 18 / 13 / 14 / 3 | 0 / 0 / 0 / 0 / 0 |
| `group_concat` gaps | 44 | 20, all `DISTINCT` ordered by another expression |
| Talend `tNormalize` / `tDenormalize` / `tExtractDelimitedFields` gaps | 4 / 2 / 12 | 1 / 0 / 2 |
| `dbt parse` | 125 / 125 | 125 / 125 |

MARLO-BI gains 19 enabled gold models (its `group_concat` sources). **Unchanged:** fixture B's `talend
verify`; SICONV and TPC-DI byte-identical; the samples' S6 report the same but for 10 newly translated
models built (171, was 161). Lakehouse 556 tests, clippy and fmt clean; runner tests for both sandboxes.

**Probes as built.** The Kettle runner adds a Text file output in its copy of the transformation. The
Talend runner adds nothing: a probe names the `tFileOutputDelimited` a job already has, and its file is
loaded after the job. Both load into `probes.<name>`, dumped with the run; the translation writes a probe
model per probe. Talend plans may now have no database (`databases_of`), and a run with probes dumps them at
every step.

**Not done** (TODO):
- **Kettle JavaScript in compatibility mode**, the biggest item: 43 gaps, 34 of them in breadboard. It needs
  the Kettle 2 Value API with in-place field updates — a translator of its own. A runnable fixture exists:
  the script-values plugin's own samples in `pentaho-kettle`.
- **Json input from a field**: the samples that hold JSON in a field use deep-scan paths (`$..x`), so no
  public fixture verifies plain paths; the lowering was removed rather than shipped unverified.
- **`tExtractJSONFields`**: its fixtures (D, World Bank) do not build or read a web API. By the owner's
  decision it stays a gap.
- XML, as planned; Data validator error fields; Talend probes that need a component added to the job.
