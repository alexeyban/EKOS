# RFC 0264 — Talend in the ledger: objects, relationships, Transformation IR, column references

**Status:** Accepted (2026-11-20); Phase 1 shipped 2026-11-21; Phase 2 (column lineage, joblets) amended 2026-11-21; job items outside `process/` amended 2026-12-06 (RFC 0278 S2, D4) — accepted 2026-12-07
**Umbrella:** RFC 0262 · **Model:** RFC 0263 · **Plan:** Part II

## Pass

`recovery/src/talend_analyzer.rs::TalendAnalyzerPass` reads every `talend` artifact, groups them by
`project_root`, rebuilds each project's file list and calls `ekos_talend::read_project`. Pure and
deterministic: the same artifacts give byte-identical KIR. It writes one knowledge artifact for all projects,
with `supersedes_earlier_runs` set, because it reads "all of Talend" (a deleted job must leave).

`ekos recover` prints `Talend: N project(s), J job(s), C component(s), D of them data components, X% mapped,
F of Q quer(y/ies) folded` and the diagnostics count. No model calls.

## Objects

Every id is `uuid_v5("talend:<kind>:<project root>:<key>")`, so a re-read gives the same id and a component
named `tMap_1` in two jobs gives two objects.

| Kind | Key | Name | Main properties |
|---|---|---|---|
| `TalendProject` | — | technical label | label, product_version, counts, `not_read`, diagnostics |
| `TalendJob` | job name + version | `<job>` | version, latest, folder, path, job_type, default_context, implicit_context_load, purpose, description, created, modified |
| `TalendComponent` | job + version + unique name | `<job>.<unique name>` | component_type, category, logical, engine, label, line, path, parameters (secrets as `{"secret": true}`), schemas, tMap mapping; for database components the folded `table`, `schema`, `query` (`text`, `holes`, `context_used`, `complete`), `data_action`, `keys` |
| `TalendContext` | item name + version | item name | path, groups with variables (no secret value) |
| `TalendContextVariable` | context item + group + name | `<item>.<name>` | type, default value, secret |
| `TalendDbConnection` | name + version | name | engine, host, port, database, schema, username, context_id, has_password, tables (name + columns) |
| `TalendSchema` | path | name | family, tables |
| `TalendRoutine` | name + version (custom only) | name | path, methods |

Talend's own system routines and SQL templates are counted on the project (`not_read`), not ledgered. Each
object's evidence cites its item file and, for components, the line of the `node` element.

## Relationships

| Kind | From → to | Properties |
|---|---|---|
| `Contains` | project → job, context, connection, schema, routine; job → component; context → variable | — |
| `Calls` | job → job | component, requested_version, via_latest, context, transmit_whole_context, die_on_child_error, dynamic |
| `RowLink` (`Custom`) | component → component, one per row link | link kind (`main`, `lookup`, `filter`, `reject`, `unique`, `duplicate`, `iterate`), label, metaname |
| `Triggers` (`Custom`) | component → component, one per trigger | kind, condition |
| `UsesConnection` (`Custom`) | component → `TalendDbConnection` | from the repository property (`PROPERTY:REPOSITORY_PROPERTY_TYPE`) |
| `UsesContext` (`Custom`) | job → `TalendContextVariable` | for each `context.x` the job's parameters and expressions read whose variable comes from a repository context item; `overridable_at_runtime` |
| `UsesRoutine` (`Custom`) | job → `TalendRoutine` | from `<routine>.<method>(` calls in the job's parameters and expressions, never from the declared routine list |

A call whose child is not in the project, or a variable whose item is missing, is recorded on the source
object (`unresolved_calls`, `unresolved_context`), not dropped.

## Transformation IR (knowledge path)

One `TransformGraph` per job version (`source_kind = "talend-job"`, `source_path` = the item path), built only
from **data components** (category input, output, row/set transform, join, flow, elt). Orchestration,
connections, code and logging stay `TalendComponent` objects with their triggers; they are not IR nodes, so the
mapped percentage is over data components.

| Talend | IR |
|---|---|
| database input | `Source { object_name: table }`, `schema`, folded `query` in properties |
| file input | `Source { object_name: folded file name }` |
| `tRowGenerator`, `tFixedFlowInput` | `Source { object_name: "<job>.<component>" }` (generated rows) |
| `tHashInput` / `tBufferInput` | `Source { object_name: "hash:<job>" }`, linked to the job's `tHashOutput` by name |
| database output | `Sink { object_name: table }`, `data_action`, `keys` |
| file output, `tHashOutput` | `Sink` (file name / `hash:<job>`) |
| `tFilterRow` | `Filter` (advanced condition, or the condition table written as `col op value` joined by the logical operator) |
| `tMap` | per lookup a `Join` (inner or left; keys `lookup.col = expression`); per output with a filter a `Filter`; per output column a `Calculate` (`output.column = expression`); a reject output carries `reject` / `reject_inner_join` |
| `tAggregateRow` | `Aggregate` (group by, operations) |
| `tUniqRow` | `Filter` with `unique on (keys)` and the component named |
| anything else among data components | `Unmapped` with the component type as the reason |

Edges follow row links; a tMap's incoming link enters its first node, and each output's nodes feed the link
whose `metaname` is that output. `data_lineage` (RFC 0075) links `Source`/`Sink` to `Table` objects at commit,
by unique name, as for every other IR source.

### Column references (Phase 1 of column lineage)

Every `Calculate`, `Filter` and `Join` node from a tMap records `column_refs`: the `input.column` pairs its
expression names (`row1.QTE_VENTE`), each resolved to the component that feeds that input. `Aggregate` records
its input columns. This is enough to walk lineage one component at a time.

## Phase 2 (amendment, 2026-11-21): column lineage and joblets

### Joblets in the ledger

| Kind | Key | Name | Main properties |
|---|---|---|---|
| `TalendJoblet` | `joblet:` + name + version | `<joblet>` | version, latest, folder, path, components, ports |

A joblet's components are `TalendComponent` objects keyed `joblet:<name>@<version>:<unique name>`, contained by
the joblet, with their `RowLink`s and `Triggers`. A use is `UsesJoblet` (`Custom`): the using component →
`TalendJoblet`, with `via_latest`. The IR of a job is built from the **expanded** job (RFC 0263 §Joblets), so a
job's graph runs through every joblet it uses; each node from a joblet carries `joblet: {name, version, use}`.
Data component counts and the mapped percentage are over the expanded job.

### Column lineage inside a job

`ekos_talend::lineage::job_lineage(&expanded_job, &dyn QueryReader) -> Vec<ColumnLineage>`, pure. For every
column of every **target** — a database output (`Table`), a file output (`File`), a `tBufferOutput` (`Buffer`,
rows handed to the calling job) — it walks back from the target column to where the value came from, one
component at a time. A column on a component is addressed as `(component, output, column)`; `output` is the tMap
output name, empty elsewhere.

| Component | How a column is derived |
|---|---|
| tMap | the output entry's expression; each `input.column` it names resolves through the link with that label **into this tMap**; `Var.x` is replaced by the variable's own expression and references; conditions: the output's filter, and the key expressions and join mode of every lookup the expression reads from |
| tAggregateRow / tAggregateSortedRow | an operation output → `function(input column)`; a group-by output → its input column; condition: `grouped by …` |
| tJavaRow | `output_row.X = <expr>;` statements of `CODE`, references `input_row.Y` |
| tFilterRow, tUniqRow, tSortRow, tReplicate, tUnite, tConvertType, tLogRow, tFlowMeter, tHashOutput, tBufferOutput, tSchemaComplianceCheck, tWarn, joblet ports | pass-through by column name from every row input; conditions: the filter, the unique keys |
| tJoin | a `LOOKUP_COLS` output column from the lookup's column, any other from the main row by name; condition `inner|left join <lookup> on <JOIN_KEY>` — on every column for an inner join, on lookup columns for a left join |
| tRunJob (with an output row) | **origin** `Job`: the called job (`PROCESS`) and the column's position in the `tRunJob` schema, linked to that job's `tBufferOutput` across jobs |
| tHashInput | pass-through from the `tHashOutput` its `LIST` names (every one in the job when `LINK_WITH` is off) |
| database input | **origin** `Table`: when the folded query parses (`QueryReader`, sqlparser in `recovery`), the select item at the column's position — a plain column gives `table.column`, an expression gives its text and every column it names; else the component's table and the column's own name (`by_name: true`); the query's `WHERE` is a condition |
| file input | **origin** `File`: the folded file name (a `tFileList`'s directory and masks), the column and its position |
| tRowGenerator, tFixedFlowInput | **origin** `Generated`, with the value expression when the component states one |
| anything else | a **gap**: the component and its type; the walk stops there, nothing is invented |

Each `ColumnLineage` holds the target, the target component and data action (`update_key: true` for a key an
`UPDATE` matches on), the **steps** (each `{component, component_type, output, column, kind, expression, inputs,
conditions, joblet}`, deduplicated, target first), the **origins** and the **gaps**, plus a `formula`: the
target written over its origins by substituting each step's references (`sum(ODS_VENTE.QTE_VENTE*ODS_VENTE.PRIX_VENTE)`),
capped at 400 characters (`formula_truncated`). A cycle or a walk deeper than 64 steps stops with a gap.

### In the ledger

| Kind | Key | Name | Main properties |
|---|---|---|---|
| `TalendColumnLineage` | job + version + target component + column | `<target>.<column>` | job, job_version, latest, component, target `{kind, name, schema, column}`, data_action, update_key, formula, steps, origins, gaps, `upstream` origins across jobs, `description` (searchable: the target, the formula, the job) |

Relationships: the target `TalendComponent` `Contains` its lineages; `ColumnFeeds` (`Custom`) from a lineage
whose target is table column `T.c` to every lineage of another **latest** job version in the same project with
an origin `T.c` (names compared as `data_lineage::name_key` does: case, quotes and a schema missing on one side
ignored). `upstream` is the transitive set of origins across those links (cycle-guarded), so one object answers
"where does `FAIT_VENTE.NB_MT_VENTE` come from" back to the files. Lineage is computed for every job version;
links cross jobs only between latest versions.

### Exit (Phase 2)

On fixture B: every database and file output column has a `TalendColumnLineage`; the plan's acceptance examples
hold — `FAIT_VENTE.NB_MT_VENTE` has formula `sum(ODS_VENTE.QTE_VENTE*ODS_VENTE.PRIX_VENTE)` and its `upstream`
reaches the sales CSV columns; `FAIT_VENTE.NB_QTE_VENTE` shows `count(…ID_DIM_PRODUIT)`. Gaps are counted and
printed on the `Talend:` line. Joblets: synthetic tests in the shapes above, until fixture C. The 20-question
eval set stays open.

### Across jobs through buffers and files (amendment, 2026-11-21)

A file or buffer target records the column's `position` in its schema: what another job reads back is bound by
position, not by name (a delimited file has no names; `tRunJob` copies the buffer's row array). `link_jobs` adds
two kinds of `ColumnFeeds` beside tables: a file output feeds a job whose file origin names the same path, or a
`tFileList` mask matching it (`glob`), column by position (by name when a side has none); a job's `tBufferOutput`
feeds every job whose `Job` origin names it, by position. No fixture holds either; synthetic tests only.

### Jobs say what they read and write (amendment, 2026-11-21)

`TalendJob` objects carry `reads`, `writes`, `files_read`, `files_written` (from the expanded job's data
components, as the IR names them) and a `description` that is the author's text (kept as `author_description`)
followed by "Reads tables …. Writes tables …. Runs jobs …." — the job is then found by the tables it touches.
Fixture B's `jDwhProduit` says it loads `DIM_CLIENT`; its `writes` say `DIM_PRODUIT`.

### Eval set (2026-11-21)

`evals/talend/` (`--dataset talend-20`): 10 structure, 7 lineage and 3 adversarial questions on fixture B, each with
the facts and the `.item` an answer must cite. Evidence only (no model): 17 of 17 answerable questions have their
facts in the evidence a model would be shown (16 of 17 before the job `reads`/`writes` above).

**Result (2026-11-21, devlog_344):** fixture B — 368 target columns, 368 lineages, 0 with a gap, 107
`ColumnFeeds` between jobs; `FAIT_VENTE.NB_MT_VENTE = sum(ODS_VENTE.QTE_VENTE*ODS_VENTE.PRIX_VENTE)` (the SQL
select lists parsed), `NB_QTE_VENTE = count(DIM_PRODUIT.ID_DIM_PRODUIT)`, and `ODS_VENTE.QTE_VENTE` back to
`ICOM_*_VENTE.csv` (the `tFileList` mask, set through `tSetGlobalVar`). Joblets: 0 in fixture B.

### ELT lineage (2026-11-21)

`tELTOutput` is a table target (`ELT_TABLE_NAME`, or `DIFFERENT_TABLE_NAME`; schema `ELT_SCHEMA_NAME`). Each of its
columns comes from the map output its link names (`metaname`): the entry's SQL expression, with every
`alias.column` bound to the input of that alias, and that input to the `tELTInput` whose link label is the input's
`tableName`. The step is kind `elt_map`; its conditions are the joins (`inner join B on B.K = A.K`), the WHERE
filters (`where …`) and the other clauses (`group by …`) as written. `tELTInput` is a `read` step whose origin is its
table's column, `by_name: false` (the map names the column). A `DELETE` writes no values: every column it names is
a match key (`update_key`), whatever the schema's key flags say. A reference whose alias no input declares, or an
input no link brings, is a gap with its text — never a guess. Quoted identifiers (`"A"."X"`) are not read in this
amendment; fixture E has none.

The job's `reads` / `writes` include ELT tables, so ELT jobs join `ColumnFeeds` like any other.

## Amendment (2026-12-06, RFC 0278 S2 — D4): job items wherever they lie

**Problem.** `role(path)` reads a job only under `process/`. A project exported by hand or flattened (Packt's
*Talend Open Studio Cookbook*: `chapter2/…_0.1.item` beside `talend.project`) reads as 0 jobs with no
diagnostic. EKOS's census (`evals/talend/corpus-census.json`, `job_items_anywhere`) counts 79 job items there by
their root element, 79 distinct jobs. The S1 harness re-lays 79 `chapter*Completed` items under `process/` to
measure them at all (`relay = true`).

**Rule.** An `.item` whose path matches no repository folder of `item_role` gets the new role `Role::Unplaced`
(`"unplaced"`, text kept). `read_project` reads it by its root element, which is what Studio itself trusts:

| Root element | Read as | Folder |
|---|---|---|
| `talendfile:ProcessType` | a job | the item's directory as written (`chapter2`), not stripped of a first segment |
| `JobletProcess` (inside the `xmi:XMI` envelope) | a joblet | the same |
| anything else | counted under `not_read["unplaced"]`, no diagnostic | — |

Its `.properties` beside it is already `Role::Properties`, so ids, labels and versions come as for `process/`.
Known folders keep their path rule: a `ProcessType` under `process_mr/` (out of scope) stays out of scope, and an
`Unplaced` item never overrides a `process/` item of the same name and version (both are read; versions are per
folder, so two folders never merge).

**Diagnostic `TALEND007`.** A project with at least one `.item` file and 0 jobs and 0 joblets read gets
`TALEND007` «N items, 0 jobs: is this a Talend repository export?». A reader that finds nothing says so.

**Zip exports.** Already read since phase 1 (the observer reads an items-export `.zip` holding `talend.project` in
place). The Cookbook's `cookbookTalendJobs.zip` holds data files, no items, and stays unread: nothing changes.

**Tests first.** A unit test with `chapter2/j_0.1.item` (+ `.properties`) and a `ProcessType` root ⇒ 1 job, folder
`chapter2`; an unplaced connection item ⇒ `not_read["unplaced"] = 1`; a project with two non-job items and no
job ⇒ `TALEND007`; `roles_follow_the_project_layout` gains the `Unplaced` rows. Gated corpus test (new,
`EKOS_TALEND_CORPUS`): every corpus project's job count equals `job_items_anywhere.jobs` in
`corpus-census.json` — the Cookbook 79, the others unchanged.

**Lakehouse.** The `ekos-talend` pin moves to the commit with this change; `corpus-eval` drops `relay`
(field, code and the Cookbook's `relay = true`).

## Registry and guards

All ten kinds (`TalendJoblet` and `TalendColumnLineage` from Phase 2) are structurally keyed rows in `custom_kinds::REGISTRY`; `every_pipeline_custom_kind_is_registered`
covers them. Identity never merges them. `RowLink`, `Triggers`, `UsesConnection`, `UsesContext`, `UsesRoutine`,
`UsesJoblet`, `ColumnFeeds` are new `Custom` relationship kinds. Row links are not `FeedsInto`: that kind joins `TransformNode`s, and ten
consumers (dbt generation, docs, `transformation explain`) assume so; the IR's own `FeedsInto` edges are
unchanged.

## Exit (Phase 1)

On fixture B through `ekos build → recover → compile → commit`:
14 `TalendJob`, 272 `TalendComponent`, 11 `Calls`, 116 `RowLink`, 116 `Triggers` relationships; every
database input and output linked to its `Table` when the DDL beside the project defines it; 0 encrypted strings in
the ledger; 0 model calls.
