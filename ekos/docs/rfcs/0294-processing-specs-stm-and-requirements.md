# RFC 0294: Processing documentation: transformation specs, STM, pipeline catalog, requirements

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0283, renumbered — 0281–0286 were taken by the ETL-verify series)
**Status of the work:** built 2026-12-11 (EKOS devlog_393, ekos-lakehouse devlog_50): all seven artifacts generated on iDempiere + the Pagila fixture; Talend/Pentaho specs come from their dbt translations (see the notes).
**Umbrella:** RFC 0292. **Builds on:** RFC 0208 (column lineage via sqlglot), RFC 0204 / 0266 (Pentaho and Talend
IR), RFC 0254 (code assumptions), RFC 0213 (sign-off).
**Code:** ekos-lakehouse `tools/lakehouse-docs` (`lineage.py`, new `specs.py`). EKOS `docs-gen::estate::talend`
for recovered jobs.

## Problem

For a data project, the standard ranks the **source-to-target mapping** and the **transformation specifications**
as the most important artifacts. Today:

- `lineage/column-lineage.md` gives source column → target column with the transform chain. It lacks type
  conversion, default, null handling, DQ rules and business-rule references.
- There is no per-transformation specification. The logic is only in the SQL on the model page.
- There is no pipeline catalog: no single registry of jobs, schedules, inputs, outputs and owners.
- Lineage covers datasets and columns. There is no system-level view.
- There are no requirement or business-rule ids, so nothing can link to a requirement.

## Artifacts

| doc_id | Path | Pri. |
|---|---|---|
| PR-STM | `lineage/source-to-target-mapping.md` (replaces `column-lineage.md`, which redirects) | must |
| PR-TR | `target/transformations/index.md` + `TR-nnn-<name>.md` | must |
| PR-LIN | `lineage/index.md`, extended with the system level | must |
| PR-CAT | `operations/pipeline-catalog.md` | should |
| PR-BR | `business/business-rules.md` | should |
| BUS-REQ | `business/requirements.md` | should |
| PR-ERR | `operations/error-handling.md` | should |

## Design

### Stable ids

`TR-nnn`, `BR-nnn`, `REQ-nnn` and `CON-nnn` are assigned once and kept in `ids.json` beside the docs (RFC 0297).
A new model gets the next free number, and a removed model's number is never reused. Pages and diagrams cite the
ids.

### Source-to-target mapping

One row per target column, for every gold and silver column:

| Field | Source |
|---|---|
| source schema.table.column | lock mapping + SQL lineage |
| target schema.table.column | dbt |
| transformation expression | sqlglot AST, rendered back as SQL |
| type conversion | source type → target type, lossiness from the bronze type mapping |
| default value | `COALESCE(x, literal)` |
| null handling | `COALESCE`, `NULLIF`, `WHERE x IS NOT NULL`, `not_null` test |
| DQ rules | tests on the column (DQ ids from RFC 0296) |
| business rules / requirements | `BR-nnn`, `REQ-nnn`, `CON-nnn` |

Page per layer pair (source→bronze, bronze→silver, silver→gold), plus a gold-to-source view. The same rows go
to `stm.csv` (RFC 0297).

### Transformation specifications

One page per silver or gold model and per recovered Pentaho or Talend transformation:

| Field | Source |
|---|---|
| ID, input, output | `TR-nnn`, DAG |
| execution, owner | schedule (Dagster / lock), ownership (RFC 0296) |
| type | classified from the AST: standardization, deduplication, join/conform, aggregation, history (SCD), filter, pivot, pass-through |
| logic | numbered steps rendered from the AST: *trim `name`*, *lower-case `email`*, *empty string → NULL*, *keep the latest row per `id` by `updated`*. Template-rendered, no LLM |
| business rules | tests and `BR-nnn` on the model's columns |
| error handling | reject or quarantine tables, writer warnings, behaviour on test failure |
| outputs | the model, the rejected-records dataset if any, the metrics it emits |
| why | link to the ADR that decided it (RFC 0296), else a manual section |

An AST node the renderer does not know is shown as the raw SQL fragment and counted as *partial* on the coverage
page, not paraphrased. Pentaho and Talend specs come from the IR the translators already build.

### Lineage levels

- **System:** source systems → lakehouse → consumers (dashboards, exports), from the source inventory and
  consumers.
- **Dataset:** the existing flowchart.
- **Column:** the STM.

### Pipeline catalog

One row per job: id, kind (Dagster job, dbt selection, Pentaho job, Talend job), schedule, inputs, outputs,
owner, freshness SLA, last run state, median duration of recorded runs, runbook link (RFC 0295). Plus a Mermaid DAG
grouped by layer.

### Requirements (decision: ids from the user or the docs; constraints by default)

Two kinds of rows, kept apart on the page:

1. **Stated requirements, `REQ-nnn`.** From a `requirements` file the user keeps (`docs/requirements.yaml`, or
   a list in `lakehouse-docs.toml`), or from documents already in the ledger (Confluence or local docs) that the
   user tags as requirements. EKOS does not invent them. Gold mart descriptions are linked as *implements REQ-x*
   only when the user wrote the link.
2. **Implemented constraints, `CON-nnn`, the default.** What the systems already enforce, described with their
   evidence:
   - source PK, FK, unique, check and not-null constraints;
   - code assumptions from the passport (RFC 0254), with their code-vs-data result;
   - dbt tests on silver and gold;
   - load-mode and history guarantees (from RFC 0295's integration patterns).

The page title says which kind it shows. With no stated requirements, it reads *Implemented constraints. No
stated requirements were provided* and points to the file format.

### Business rules

`BR-nnn` comes from rules with business meaning: glossary terms resolved in gold SQL, code assumptions, tests
that carry a description. Each rule states where it is implemented and where it is checked.

## Done when

Every Pagila gold column has a complete STM row. Every silver and gold model has a TR page, and at most 10 % are
*partial*. With no requirements file, `business/requirements.md` shows only `CON-*`. With a file, both kinds
appear and the STM cites them.

## Implementation notes (2026-12-11)

Decisions taken while building it, against the text above:

- **Where the ids live.** `<docs>/_ekos/ids.json`, beside the pages, in a folder the composer and the publishers
  skip (a leading `_`). Subjects first seen in one run are numbered in sorted order, so a fresh run is
  deterministic; a subject that disappears keeps its number in the file. A `REQ-nnn` a person wrote is kept
  when it is free, else the requirement gets the next number and a warning.
- **STM pages.** `lineage/source-to-target-mapping.md` is a summary (columns and complete rows per layer pair);
  the rows are on `lineage/stm/{source-to-bronze,bronze-to-silver,silver-to-gold,gold-to-source}.md`, because a
  real estate has thousands of target columns. A row is *complete* when its source was resolved from the SQL (not
  by name) and its target type is known. `lineage/column-lineage.md` stays as a short page that points to the
  mapping, so old links still land. `stm.csv` waits for RFC 0297.
- **Default and null handling** are read from the expression (`COALESCE(x, literal)`, `NULLIF`), the model's filters
  (`x IS NOT NULL`), masking (a hash or `NULL`) and the `not_null` test; otherwise "kept as is".
- **Logic steps** (`steps.py`) are templates over sqlglot's AST: reads and joins, filters (the generated
  `row_number() … = 1` is "keep the latest row per key", `_ekos_op != 'delete'` is "drop rows deleted in the source"),
  projections (pass-through grouped, renames, `trim`/`lower`/`cast`/`coalesce`/`nullif`/`date_trunc`/aggregates,
  a keyed hash as "masked"), grouping, `having`, `qualify`, `distinct`, `limit`, set operations. A node with no
  template is shown as its SQL and makes the specification *partial*. Pagila: 0 of 10 partial.
- **Snapshots** get a specification of their own (type *history (SCD)*), from their strategy, key and
  `updated_at` / `check_cols`.
- **Pentaho and Talend** specifications are the specifications of their dbt translations (the models outside silver
  and gold), rendered from the same SQL. A specification straight from the recovered Kettle/Talend IR is not built.
- **CON vs BR.** Constraints (`CON`) are what the database or the pipeline enforces: the source primary key, NOT NULL
  columns (one per table), foreign keys, enum labels and check constraints (from the tests generated from them),
  a mart's grain, each table's load mode, each snapshot. Claims taken from application code (`code-list`,
  `code-flag`, `code-reference` tests) are business rules (`BR`), as are mart dimensions, measures and filters,
  glossary terms a mart uses, and tests a person described. Code assumptions from the source passport (RFC 0254)
  stay on the estate pages: lakehouse-docs does not read the ledger.
- **Requirements** come from `<pipeline>/docs/requirements.yaml`, `requirements_file` or `requirements = [...]` in
  `lakehouse-docs.toml`; `implemented_by` names a mart or a column, and a mart's `implements: [REQ-x]` links it too.
  Documents in the ledger tagged as requirements are not read yet.
- **Pipeline catalog.** The jobs are what the generated Dagster code defines: the scheduled job `bronze` (bronze
  loads, `dbt build` for silver, snapshots and gold, translated models, the health asset) and the maintenance job.
  "Recorded time" is what one collected run shows (median per bronze table, total per dbt selection); a median over
  many runs needs run history the evidence does not keep.
- **Error handling.** The generated pipeline has no reject or quarantine table; the page says so and lists what is
  dropped, masked or changed on the way (lossy types, refused tables, tombstones) and what a failing test of each
  severity does.

