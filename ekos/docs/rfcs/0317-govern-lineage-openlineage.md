# RFC 0317: ekos-govern — lineage for readers, OpenLineage in and out, and publishing to other catalogs

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299, Phase 6 ("RFC 0288" in the plan of 2026-12-21). Plan subtasks P6.13, P6.16, P6.21.
**With:** RFC 0315 (assets; G3), RFC 0316 (labels follow this lineage), RFC 0318.

**Builds on:**
- RFC 0075 (data lineage), RFC 0117 (dbt), RFC 0163 (routine lineage);
- RFC 0212 (write behaviour), RFC 0257 (transformation graphs);
- RFC 0297 (the twin's design-time OpenLineage documents);
- RFC 0312 (ekos-flow; P5.5's graph cross-check);
- RFC 0326 (`lakehouse trace`).

## 1. Problem

EKOS has lineage at every level a reader needs, in different forms:

- table and column edges from SQL, dbt and ETL (iDempiere: 30,318 `DependsOn`, 16,747 `FeedsInto`);
- code that reads and writes tables (8,760 `ReadsFrom`, 542 `WritesTo`);
- `lakehouse trace` from a chart's measure down to the source column, its writer and the migration that created it.

P5.5 checked the pipeline's part against the compiled lineage: 861 of 861 edges agree on iDempiere, 447 of 447 on
Dolibarr. Two gaps found there are on EKOS's side: the dbt analyzer does not read snapshots, and it compiles disabled
models (TODO, RFC 0117 follow-ups). They are fixed before this view relies on them.

What is missing:

- one lineage page a reader can follow;
- lineage from tools EKOS does not compile;
- lineage handed to other tools as run events, not only as design-time documents.

## 2. The reader's lineage

`govern_lineage(asset, direction, depth, level)` is an `ekos-read` tool, and an MCP tool in `SCOPED_TOOLS`.

- **Level `table`** or **`column`**.
- **Direction:** up, down, or both.
- **Path:** source column → bronze → silver → gold or mart → measure → chart. Code that writes a source column, and
  the migration that created it, hang off the source end, as in `lakehouse trace`.
- **Each edge** carries its evidence (file and line, or the run that observed it) and its origin:
  - `compiled`: static, from code;
  - `observed`: from a run or an OpenLineage event;
  - `imported`: from another catalog, a proposal until confirmed.
- **Overlays:** each node's labels (RFC 0316) and quality band (RFC 0318).
- **Gaps are shown, not hidden.** An unresolved reference (RFC 0233) appears as an open end with its reason.

The console page (P6.13) draws it with the existing graph component, laid out left to right by layer.

## 3. Impact

Downstream lineage with a stop condition is the impact list that RFC 0316 §2.4 (a term change) and RFC 0260 (a
source schema change) need. The two use one function, so a term change and a schema change name the same affected
marts and charts.

## 4. OpenLineage out

| From | Events | Facets |
| --- | --- | --- |
| ekos-flow (RFC 0312 §9) | `START`, `COMPLETE`, `FAIL`, `ABORT` per step run | job type, run id, the step's input and output datasets, `columnLineage` from the graph, data-quality assertions from tests (RFC 0318) |
| ekos-cdc | one running job per source service; dataset version per committed snapshot | schema, `columnLineage` source → bronze |
| The native engine (`ekos-lake build`) | through ekos-flow's step events; no second emitter | — |
| Static | the twin's design-time documents (RFC 0297), unchanged | — |

- **Transport:** HTTP to a configured endpoint, or a file per run. A failed send is retried from a spool and never
  fails the run.
- **Dataset names** follow OpenLineage's naming spec. The namespace is the catalog URI, for example
  `iceberg://<catalog>/<warehouse>`, and the name is the table. Another tool's events about the same table therefore
  match.

## 5. OpenLineage in

Events posted from other tools (an Airflow DAG, a Spark job, another dbt) are read into the ledger:

- `OpenLineageRun` objects record what ran: job, run, time, status;
- edges between dataset assets are **`imported` proposals**, each with the event as evidence.

Rules:

- Matching to EKOS assets uses the dataset namespace and name (RFC 0315 §3.1). An unmatched dataset becomes an
  `external` asset.
- An imported edge that contradicts a compiled one is a conflict (RFC 0172), not an overwrite.
- Facets that carry values (some data-quality facets carry sample rows) are dropped on the way in. Only counts and
  names are kept (RFC 0043).

The endpoint is the console's `POST /api/openlineage/<tenant>/<project>`. It takes an API token of class write and is
rate-limited. MCP never writes.

## 6. Publishing to another catalog (G3)

EKOS assets, descriptions, terms, labels and lineage go to one external catalog through its ingestion API:

- each pushed entity carries a link back to its EKOS asset page and evidence;
- pushes are idempotent per asset id;
- deletions are pushed only for assets EKOS created there.

Which catalog comes first, OpenMetadata or DataHub, is decided by a one-day check of both ingestion APIs. The check
weighs authentication, entity coverage for columns and lineage, idempotent upserts, and the licence of the client.
It is recorded in this RFC before work starts.

## 7. What must hold (tests)

- **Chart to source unbroken:** for every mart measure on iDempiere and Dolibarr, upstream lineage reaches a source
  column and its writer (scenario 10). A break is reported with its reason.
- **Compiled and pipeline graph agree:** the P5.5 cross-check stays green after the RFC 0117 fixes.
- **Valid events:** emitted events validate against the OpenLineage JSON schema, pinned by version. A run emits
  `START` and exactly one terminal event per step, even after a scheduler crash (recovered steps included).
- **Imports never overwrite:** an imported edge never replaces or removes a compiled one; a contradiction is a
  conflict.
- **No values arrive:** a facet with values is dropped, and a planted one is caught.
- **Repeatable publishing:** a second identical push changes nothing in the external catalog.
