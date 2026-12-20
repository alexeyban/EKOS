# RFC 0310: the native model runner

**Status:** accepted (2026-12-19, by the owner).
**Program:** RFC 0299, Phase 4, subtasks P4.12, P4.13. **With:** RFC 0308. **Decides:** D3, D4.

## 1. Decision

**Our own runner for silver**, for the subset of dbt that EKOS generates. Gold stays on DuckDB. dbt-trino keeps
building the `trino` profile from the same project.

## 2. The three options, tried on iDempiere's silver project

| Option | Result |
| --- | --- |
| 1. Own runner on DataFusion | 849 of 849 models equal to Trino's, in one run. 15,560 generated tests give the same answers on both engines, among them 8 rules the data really breaks |
| 2. dbt v2 on DataFusion | Not possible without a fork or a merged contribution: v2 adapters are compiled into dbt's repository ([guide](https://docs.getdbt.com/guides/adapter-creation-v2.md)), and DataFusion is not among them |
| 3. dbt v2 (`dbt-oss` 2.0.15) with DuckDB | **Builds once, then fails on every rebuild** on Polaris. dbt builds `<name>__dbt_tmp` and renames it, so the table's files stay at the temporary location and the catalog refuses the next build there. Also: credential vending could only be turned off by re-attaching in a hook, the masking function is missing, and a run of three models takes 15 s |

Option 3 could be repaired with our own materialisation. That is a dbt adapter of ours to maintain, with a C++
engine in the silver path, and each rebuild would still lose the table's snapshot history.

**Licence.** The PyPI package `dbt` 2.x is proprietary; `dbt-oss` is the Apache 2.0 one. Only `dbt-oss` may be
named in our images and docs. It is marked alpha on PyPI.

**Gold (D4).** `dbt-oss` parses the generated Dolibarr gold project unchanged. It was not run. Moving gold to it
would remove Python from the path; that is its own decision after P4.22.

## 3. What the runner reads

The project on disk, so the repository a user owns does not change.

- **Jinja:** `config`, `source`, `ref`, `var`, `env_var`, `this`, `is_incremental()`, and the macros EKOS
  generates (`ekos_var`, `generate_schema_name`, `ekos_unique_combination`), with `minijinja`. Any other macro or
  package stops the run, naming the file. A user with such models stays on dbt and the `trino` profile.
- **Materialisations:** `table` (replace); `incremental` with `merge` and `unique_key`; snapshots with
  `timestamp` and `check` strategies and `hard_deletes: invalidate`. The history columns and their values are
  dbt's, checked against dbt-trino on the same inputs.
- **Tests:** `not_null`, `unique`, `accepted_values`, `relationships`, `ekos_unique_combination`, and singular
  SQL tests. The tests of one table run in a few statements: 1,326 in place of 15,560.
- **SQL:** through the whitelist of RFC 0308 §5. The model's text is written for Trino today. The generator
  writes the `datafusion` text per profile (P4.13); the runner does not translate silently.

## 4. What the runner writes

`manifest.json` and `run_results.json` in the fields that `lakehouse-ext::monitor`, lakehouse-docs and
EKOS's dbt analyzer read, one result per model and test. A model is replaced in one commit. Its tests run after
it; a failing test stops the models that depend on it, as `dbt build` does.

## 5. Tests

Golden: each generated project shape against dbt's own `manifest.json`. Live: iDempiere silver, the dbt
snapshot cases, and every Pentaho and Talend verification run, with no equal table lost.

## 6. As built (2026-12-20)

`ekos-lake build` (crate `lake-run`), and `ekos-lake translate` for a project written for Trino. Differences from the
text above: the project names its dialect by `profile: ekos_lake` and any other is refused; a `view` is built as a table;
`delete+insert` is there too; the generator's native text comes from the translator, so there is one set of templates.

A project of every shape, over five steps, leaves what dbt-trino 1.11 leaves: rows, test answers, ids, edges. iDempiere:
849 of 849 silver and 4 of 4 gold tables equal, and the same 16,726 manifest nodes. **Not done: the Pentaho and Talend
verification runs of §5.** The dialect has rules for 8,077 of their 11,772 queries.
