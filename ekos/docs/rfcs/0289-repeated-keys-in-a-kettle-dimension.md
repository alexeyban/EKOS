# RFC 0289 — Repeated keys in one load of a Kettle dimension

**Status:** Accepted (2026-12-10, owner: "yes, start with 1")
**Plan:** follow-up of RFC 0288 (S12 Part B), listed in `TODO.md`
**Repository:** ekos-lakehouse (`pentaho-dbt`, `etl-verify`, `lakehouse-ext`)

## 1. Problem

Kettle's Dimension lookup/update reads its rows one at a time, in the order they arrive. When a
business key arrives twice in one load and every field is a type 1 field (`Update` or
`Punch through`), Kettle:
- inserts the first row as version 1;
- overwrites that row with each later repeat.

The dimension ends with **one row per key, holding the last repeat's values**.

The translation (RFC 0282) is a stage model, a dbt snapshot over it and a gold model. The gold
model joins the snapshot back to the stage for the type 1 values. A repeated key breaks this:
- the snapshot keeps every repeat;
- the join matches each snapshot row with every repeat.

On CCAFS (RFC 0288) one dimension had 146 rows where Kettle wrote 3. 17 of the run's 18 differing
tables come from this.

Two more defects were found while reading the case:
- **A null key loses its values.** The join `c.key = s.key` never matches a null key, so a row
  whose key is null gets null type 1 values. Kettle keeps the row's values.
- **"Last" has no meaning in SQL.** It has one only when the transformation states an order.

## 2. Survey

Type 1 dimension steps (`update = Y`, no `Insert` field) in the Pentaho corpus:

| Order stated before the step | Steps |
|---|---|
| none | 290 (CCAFS 51, breadboard 108, MARLO-BI 23, …) |
| Sort rows step | 43 |
| `ORDER BY` in the source query | 9 (SICONV 3) |

Every CCAFS dimension reads `select * from stg_…` with no order.

## 3. Decision (owner, 2026-12-10)

"Last" is defined by the order the transformation states. Where it states none, the result is
**order-dependent**, and the evidence never calls it equal.

### 3.1 The translation

- **One row per key.** The stage keeps every row. The snapshot and the gold model's join read the
  stage through one filter:

  ```sql
  SELECT * FROM (
    SELECT s.*, row_number() OVER (PARTITION BY <keys> ORDER BY <last first>) AS ekos_arrival
    FROM <stage> AS s) AS a
  WHERE ekos_arrival = 1 OR <a key column is null>
  ```

- **The order** comes from the steps feeding the dimension. The translator walks up the main input
  from the dimension step:
  - **a Sort rows step:** its keys. Kettle sorts nulls as the smallest value.
  - **a source query:** a top-level `ORDER BY` of plain column names. Nulls are placed as the
    source engine places them by default (PostgreSQL and Oracle: last when ascending; MySQL and
    SQL Server: first), unless the query says `NULLS FIRST` or `NULLS LAST`.
  - **steps that keep the order** between there and the dimension: Filter, Project (with renames
    followed), Lookup, Window, Distinct and Unnest.
  - **anything else breaks the order:** a join, an aggregate, a union, or any step run in more than
    one copy. The model then has no order, and the reason is recorded.
- **Carrying the order.** The order fields go to the stage as extra columns `ekos_order_<n>`.
  `<last first>` is those columns reversed, then the type 1 columns, so dbt's pick is the same on
  every build.
- **With no stated order,** `<last first>` is the type 1 columns alone. That is a fixed choice, not
  Kettle's, and the model's report says so.
- **The null key.** Every row with a null key is kept, as its own row, and the gold model joins the
  filter by the stage key `ekos_key` (§5 says why this replaced an `IS NOT DISTINCT FROM` join).
- **The translation report.** `ModelReport.arrival` records:
  - `stage`: the stage model;
  - `keys`;
  - `order`: the SQL items, empty when none;
  - `source`: where the order came from, or why there is none;
  - `columns`: the type 1 columns.
  It is omitted for every other model, so their reports are unchanged.

### 3.2 The comparison

`verify` reads the stage table it built. It ranks each key's rows by `<last first>` without the
tie-break: `rank()` over the stated order, or every row ranked first when there is none. A key is
**undecided** when its first-ranked rows disagree on the type 1 columns.

For an undecided key, on both sides, a type 1 tuple that is one of the key's first-ranked tuples is
replaced by the same marker before comparing. A tuple outside that set is kept, so a wrong value
still shows as a difference. Then:
- **nothing differs and no key was undecided:** `equal`;
- **nothing differs, some keys were undecided:** the new result `order_dependent`, with the number
  of keys and the columns;
- **otherwise:** `differs`.

`order_dependent` is never `equal`:
- the evidence pack (RFC 0287) shows it as "equal except where the data repeats a key and the
  transformation states no order", and a job with one is not proven;
- the mutation check and the comparer's control run on `equal` models only, as now.

### 3.3 Not in scope

- **A type 2 field that changes between repeats in one load.** Kettle writes a version for each
  change, in arrival order. A dbt snapshot sees one state per build. This stays a difference, and
  the model's notes say why.
- **Talend's SCD components.** They have the same question; this RFC does not change them.
- **Kettle's case-insensitive sort** (`case_sensitive = N`). The order is emitted with the engine's
  own comparison, and the model's notes say so.

## 4. Tests

- **Translator:** a type 1 dimension behind no order, behind Sort rows, behind an `ORDER BY`, and
  behind a join (no order, with its reason); null-key rows kept apart and joined by `ekos_key`; a
  model without a dimension has no `arrival`.
- **Comparer:**
  - an undecided key whose legacy value is a candidate gives `order_dependent`;
  - one whose value is not a candidate gives `differs`;
  - no repeats gives `equal`.
- **Runs:** CCAFS re-verified on its run (`run-all7`). The earlier Pentaho verifications (Kettle
  samples, SICONV, TPC-DI) must be unchanged or better: RFC 0288 showed that a fix for one corpus
  can cost another.

## 5. Result (2026-12-10)

| Run | Before | After |
|---|---|---|
| CCAFS (`run-all7`) | 22 equal / 18 differ | 23 equal / 15 order-dependent / 2 differ |
| SICONV | 4 equal / 6 differ | 9 equal / 1 order-dependent / 0 differ |
| TPC-DI | 5 equal / 1 differ | unchanged |
| Kettle samples, targets / probes | 2 / 19 equal | unchanged |

CCAFS's 2 remaining differences:
- `dim_tags` is the type 2 case of §3.3;
- `stg_trainees_2018_fact` is not a dimension.

The CCAFS pack proves 23 of 214 transformations, up from 22, and lists the 15 order-dependent ones as
migrated, not proven.

### Found while reading the cases

The runs showed two more ways the translation differed from Kettle, both fixed:
- **A null key never matches in Kettle** (its lookup uses `=`), so each row with one is a dimension row of its
  own. §3.1's `IS NOT DISTINCT FROM` join is replaced by a stage key (`ekos_key`) that:
  - says, per column, whether the value is null;
  - numbers the rows that have a null key.
  The first encoding ignored the other key columns, and SICONV's two-column keys collided.
- **Kettle adds its unknown member when the first row arrives,** so an empty load writes none. The gold
  model adds it only when the stage has a row.
