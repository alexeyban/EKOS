# RFC 0204 — Pentaho to silver and gold dbt models

**Status:** Accepted; amended 2026-12-06 (RFC 0278 S2, D1 and D5 + the «no input» message) — accepted 2026-12-07
**Author:** EKOS team
**Created:** 2026-10-18
**Builds on:** RFC 0200–0202, RFC 0193 (silver), RFC 0195 (gold)
**Code:** `ekos-lakehouse` — `crates/pentaho-dbt` (pure), `lakehouse pentaho translate|report`

## Goal

From a package's IR (RFC 0202) and the deployed lakehouse plan, write dbt-trino models into the
pipeline repository — silver for each transformation's cleansing, gold for its outputs — with a
report a reviewer can check step by step, on a branch a person merges.

## Resolving what a transformation reads

A Table input reads through a Kettle connection. The connection is a **lakehouse source** when its
type is PostgreSQL and its database is the configured `source-database` (the host may differ:
Pentaho often points at a replica). Its tables resolve to the plan's tables (schema from the SQL,
else the connection's preferred schema, else `public`), and each becomes `{{ ref('<schema>__<table>') }}`,
the silver model RFC 0193 already builds, with the plan's Iceberg types as field types.

A table that one transformation writes and another reads is the writer's gold model, by
`ref()`. Translation runs until those references stop changing (at most five passes).

Anything else — another database, a table not in the plan — is a **question** in the proposal
and no SQL is written for the branch that needs it.

The Table input's SQL is PostgreSQL. It is rewritten for Trino by a **whitelist walker**: only
constructs whose meaning is the same in both engines pass (`SELECT` with joins, filters,
grouping, ordering, limits, sub-queries, CTEs, set operations, a listed set of functions);
`::` casts become `CAST`, `ILIKE` becomes `lower() LIKE lower()`, unconstrained `numeric` becomes
`decimal(38, 10)` (noted). Any other construct stops the branch with its name. The result must
parse again with the Trino grammar.

Kettle reads `''` as null, so every string field a silver model takes from a source passes through
`nullif(c, '')` (setting `pentaho-empty-string-is-null`, default on).

## The split

Per transformation, from each source (Table input, Data grid, Generate rows) the chain of
row-local nodes (project, filter, distinct without count) with one consumer each becomes one
**silver** model `pentaho__<package>__<transformation>__<step>` in schema `silver_pentaho`.
Everything from there to a sink becomes the sink's **gold** model `gold__<target table>` in schema
`gold`: one model per target, the upstream nodes as a chain of CTEs (a node shared by two sinks is
repeated in each — noted). An Abort step becomes a singular dbt test that fails when any row
reaches it.

| Sink | dbt |
|---|---|
| Table output, truncate | `table` |
| Table output, append | `incremental`, append — Kettle appends on every run (noted) |
| Insert / update | `incremental`, `merge` on the key columns; insert-only columns excluded from `merge_update_columns` |
| Update | `incremental`, `merge`, limited to keys already in the table (noted) |
| Delete | gap |
| Dimension lookup/update | a dbt **snapshot** (check strategy on the type 2 columns) plus a gold model over it: technical key = `dbt_scd_id`, version = row number per natural key, valid from/to = `dbt_valid_from` / `dbt_valid_to` (open end `2199-12-31`), type 1 columns the latest value across versions (noted: the key is a hash, not an integer) |
| Dimension lookup (no update) | a join to that gold model on the natural keys and the validity range at the stream date |

## A step that is not translated

A model with a gap upstream is written **disabled** (`config(enabled=false)`) with every gap, its
reason and the original step text in a header comment, and it is listed under *Not translated*
in the proposal. A disabled model never breaks `dbt parse` (the orchestrator parses the whole
project at load, RFC 0193), and it cannot be run by accident. RFC 0200's "failing test" is
replaced by this: the same visibility, without stopping every other model.

## Output

In the pipeline repository, recorded in `.generated.json` like every generated file (a file a
person edited is left alone):

```
dbt/models/silver/pentaho/<package>/pentaho__<package>__<trans>__<step>.sql
dbt/models/gold/pentaho/<package>/gold__<target>.sql + _gold__<target>.yml
dbt/snapshots/pentaho/<package>/<target>_snapshot.sql
dbt/tests/pentaho/<package>/assert_<trans>__<step>.sql
pentaho/<package>/translation.json         per step: layer, model, fidelity, notes, gap,
                                           original text, generated SQL
proposals/pentaho-<package>.md            the reviewer's view of the same
```

`lakehouse pentaho translate <package>` writes them on branch `ekos/pentaho/<package>/<id>` (the
RFC 0194 branch code); EKOS never merges it. `lakehouse pentaho report [--package] --json` reads
`translation.json` back (class read), for the console (RFC 0207) and the MCP tool
`ekos_pentaho_translation`.

## Checks before a proposal is written

Each model's SQL (refs replaced by the tables themselves) must parse with the Trino grammar.
With a Trino URL configured, every enabled model is also planned with `EXPLAIN`; a model Trino
refuses is disabled and reported with Trino's message.

## Amendment (2026-12-06, RFC 0278 S2): readers of a disabled model, `group: gold`, «no input»

**D1 — an enabled model reads a disabled one.** dbt refuses the whole project when an enabled model `ref()`s a
disabled one (RFC 0193 parses every package at load), so this section's promise — «a disabled model never breaks
`dbt parse`» — fails in four corpus packages (MARLO-BI, cgiar_result_dashboard, breadboard, motech-bi; 54
models). `talend-dbt` already disables readers in a loop; `pentaho-dbt` does not. The loop moves to
`etl-dbt::cascade::disable_readers(models, files, refs) -> Vec<(String, String)>` (pure; which model is disabled
and by which read), used by both translators after their Trino gate:

- repeat until no change: a file of the package that defines a node (a model not `enabled=false`, a snapshot
  with its block) and `ref()`s one that defines none is disabled with the reason «reads `X`, which is disabled»
  (`X` the first such model it reads). Files, not report rows: a dimension's stage and snapshot have no row of
  their own; a disabled snapshot keeps only its reasons;
- the step's fidelity is unchanged (its own translation is what it was); the **model** is disabled, and the
  proposal lists it under *Not translated* with that reason;
- Talend's existing loop is replaced by the shared function with identical output (its golden tests unchanged).

**D5 — `group: gold`.** Each gold model's YAML says `group: gold`, a **dbt group**, which nothing defines; dbt
refuses the package (monitoramentopde, SICONV-Analytics). The intent was the Dagster asset group, which silver
writes as `meta: {dagster: {group: silver}}`. Gold models now write `meta: {dagster: {group: gold}}` the same
way, and no `group:` key.

**«The step has no input».** The message covers 2 174 root-cause steps on the corpus and points at the graph,
when most are sources this translator does not read yet. `kettle-rel`'s `single_input` names what it means:

| Step | Message |
|---|---|
| file category (`TextFileInput`, `CsvInput`, `ExcelInput`, `XBaseInput`, `getXMLData`, `GetFileNames`, `JsonInput`, `LoadFileInput`, `XMLInputStream`, …) | «file inputs are not translated yet (RFC 0279)» |
| run-time values (`GetVariable`, `SystemInfo`, `RowsFromResult`, `BlockUntilStepsFinish`) | «run-time values are not translated yet (RFC 0285)» |
| any other step with no enabled hop in | «no enabled hop leads into the step» |

The category comes from the step catalogue the report already uses (`category`). Root-cause counts are unchanged;
only reasons are renamed (the `rootcause` cascade rule does not depend on this text).

**Tests first.** Unit: A→B→C with A disabled ⇒ B and C disabled, each with its reason; a model reading two disabled
ones names the first it reads (as Talend's loop did); gold YAML has `meta.dagster.group` and no `group:`; one test per row of the table.
Golden: `pentaho-dbt/tests/golden.rs` manifests change only where these rules apply, listed in the devlog.
Corpus: the six Pentaho packages above pass `dbt parse` in both modes.
