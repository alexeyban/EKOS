# ekos-govern P6.1: what exists, counted on the estates

Input to RFC 0315–0318 (Phase 6 of the Data Platform program, RFC 0299; the plan of 21 Dec 2026 calls them
0286–0289, numbers already taken). Taken on 22 Dec 2026 from code and from the two estates the exit criteria name,
not from RFC text:

- **iDempiere:** the home project `idempiere`, which is iDempiere's code, its documentation site and the Oracle
  database. Its pipeline is `ekos-lakehouse-oracle/pipeline`, and its documentation pack
  `ekos-lakehouse-oracle/docs/data-project`.
- **Dolibarr:** the RFC 0325 estate in `/mnt/discd/ekos-build/dolibarr`, plus its review rehearsal on a copy
  (`…/dolibarr-review-rehearsal`).

Counts come from `ekl "FIND Object|Relationship GROUP BY kind COUNT"`, `<state>/review/state.json`,
`<state>/lakehouse/`, the documentation twin `_model/`, and the source code.

## Summary

The plan expects "little new analysis". That holds for lineage, quality rules, classification candidates and
documentation. It does not hold for the parts a catalog is judged by:

- **Nobody has decided anything on either estate.** On the reviewed copy, every decision was made in a rehearsal by
  an agent, not by a person.
- **No glossary content exists.** The review's Glossary subject has 0 items on both estates. Business meanings
  (RFC 0170) are not switched on in either project.
- **No owner is named anywhere.** "Datasets without an accountable owner: 853 of 853" on iDempiere.
- **Much catalog content exists only as documentation pages, not as ledger objects.** lakehouse-docs (RFC 0292–0298)
  writes a four-level classification, 16,272 data-quality rules, RACI tables and design-time OpenLineage documents as
  files. A catalog that is "views over the ledger" must first bring these in, or read the twin.

Estimates move up for glossary (P6.6), domains and owners (P6.5) and quality scores (P6.8). They move down for
OpenLineage export (P6.16) and the lineage view (P6.13).

## Capability by capability

| Capability | What exists (code) | On iDempiere | On Dolibarr | Gap for the catalog |
| --- | --- | --- | --- | --- |
| **Data map: inventory** | Compiled kinds per language and source; live catalogs (`[[databases]]`, RFC 0211/0235); lakehouse facts (`Lakehouse*`) | 1,233 `Table`, 1,210 `View`, 533 `Procedure`, 7,081 statements, 9 `Trigger`, 763 `ModelTable`, 4,820 `JavaType`, 31,434 `JavaMethod`; 1 `PostgresCatalog`; 12,601 `File` | 2,225 `Table`, 26 `Procedure`, 131 `Trigger`, 94 `ModelTable`, 2,469 `PhpClass`, 21,217 `PhpSymbol`; `MySqlCatalog`, `DuckDbCatalog`; 3 `LakehouseMart`, 5,304 `LakehouseRun`, 4,868 `LakehouseMetric` | One asset model over all of them; per-asset metadata freshness. The iDempiere home project holds the code and database, not the lakehouse facts: those live in other projects (`idemsales`, a separate `idempiere-lakehouse` with bronze only) |
| **Scheduled rescans** | Console schedules (RFC 0132) run commands and chains; per-file freshness (RFC 0171) | No schedule configured | No schedule configured | A scan schedule per source on ekos-flow (P6.22); freshness of each asset, not each file |
| **Search and browse** | `ekos ask`, `query find` (BM25 + vector), `ekos_query`, `ekos_retrieve`, `ekos_search`; console Graph, Semantics, Sources pages | Index present | Index present | A catalog home and reader-facing asset pages; there is no search page in the console today (pages: Review, Semantics, Conflicts, Integrity, Questions, Graph, Transformations, Sparql, …) |
| **Governance domains** | A "functional area" is a table's name up to the first `_` (docs-gen `estate.rs`, lakehouse-docs `governance.py`); RACI per area from `[[owners]]` in `lakehouse-docs.toml` | 1 source schema (`ADEMPIERE`); no owners configured | Estate pages only | Domains as objects with owners and members; membership proposals. **Owners: none anywhere** |
| **Business glossary** | Review subject `glossary`; RFC 0170 `BusinessConcept` / `EnumMeaning` (opt-in `[semantics]`); RFC 0215 requirement terms per mart; lakehouse-docs `glossary.md`; SKOS read as vocabulary (`Vocabulary::from_turtle`, RFC 0270 R4) | **Glossary subject: 0 items.** `[semantics]` off: 0 `BusinessConcept` | **0 items.** `[semantics]` off. Requirements for 3 marts, each approved by "claude-agent (unattended run; not reviewed by a person)" | Almost all of it: terms with owner, status, versions, links. Turning on `[semantics]` on both estates is the first step (cost: one compile each, no model call) |
| **Critical data elements** | `Critical` is a severity of generated DQ rules in lakehouse-docs, not a flag on a column | 15,731 rules marked Critical | — | The flag and its rule set |
| **Classification and labels** | PII review subject from names (RFC 0213 Phase 1); classifier candidates and masks in silver (RFC 0193); four-level classes (Public / Internal / Confidential / Restricted) in lakehouse-docs; RFC 0252 profiles can add data evidence | PII: **195 proposals, all `basis: column_name`, 0 decided** (58 postal address, 49 email, 36 credential, 18 national id, 17 payment card, …); twin: 33,464 Internal, 388 Confidential, 2 Restricted, 17,176 columns without a class | PII: **139 proposals, all by column name, 0 decided** (rehearsal copy: 139 decided) | Labels as ledger objects; data-pattern evidence (no profile has been run on either estate: no `<state>/profile/`); propagation along lineage |
| **Lineage** | Table and column lineage (`DependsOn`, dbt `column_lineage`); code read/write edges; transformation graphs (RFC 0257); `lakehouse trace` from a chart to the source column and its writer (RFC 0326); P5.5 graph cross-check | 30,318 `DependsOn`, 16,747 `FeedsInto`, 8,760 `ReadsFrom`, 542 `WritesTo`, 3,128 `ForeignKey`; pipeline: 861 model edges, all agreeing with the compiled lineage | 17,476 `DependsOn`, 6,194 `FeedsInto`, 4,036 `ReadsFrom`, 1,124 `WritesTo`; pipeline 447 of 447 agree | A reader's lineage page; OpenLineage **in**. OpenLineage **out** exists as design-time documents (twin `openlineage/<job>.json`, 1,702 on iDempiere), not as run events |
| **Data quality** | Generated dbt tests; lakehouse-docs DQ register (`DQ-nnn`: dimension, threshold, severity, last result); reconciliation V1–V3 with a planted control; table and dashboard health; RFC 0252 profiles | 15,873 dbt tests in the pipeline; **16,272 DQ rules** in the twin (10,628 Completeness, 3,408 Consistency, 849 Accuracy, 847 Uniqueness, 540 Validity) | 5,304 run facts with reconciliations | Rules a steward adds without writing a model; **a score** (none exists); thresholds; trends |
| **Data products** | Marts with an approved specification and measures (RFC 0228/0215); `LakehouseApproval` facts; dashboards (RFC 0258) | 4 gold marts in the pipeline | 3 `LakehouseMart`, 6 `LakehouseApproval`, 3 DuckDB marts | A product object and page: purpose, owner, terms, quality, access |
| **Access policies and requests** | Ledger read scopes (RFC 0181) for MCP and the console; role-gated console actions (RFC 0180); SQL endpoint (Phase 4): SCRAM users and roles that see a set of schemas | — | — | Policies on **data**: row filters and column masks do not exist in the endpoint; no request flow; no Superset sync |
| **Health management** | Workflow bar and gate (RFC 0213); integrity findings (RFC 0233); open questions (RFC 0254); conflicts (RFC 0172) | 422 open conflicts (190 blocking); 9 identity candidates; 902 scope items proposed, 0 decided; **no sign-off** | 303 conflicts (all blocking); 315 `OpenQuestion`; **no sign-off** (rehearsal copy: six subjects signed, one already stale) | An estate health page with scores and actions per domain |
| **Evidence and approval on every statement** | Evidence on every object; sign-offs bound to digests, recomputed on read | Evidence: yes. Approvals: none | Evidence: yes. Approvals: rehearsal only | Shown on every page (presentation, not analysis) |
| **Open formats** | RDF export + SPARQL (RFC 0270); Apache Ossie (RFC 0245); twin YAML and CSV with ISO/IEC 11179 fields; data contracts as a lakehouse-docs page | — | — | SKOS **export** of a glossary; DCAT; Open Data Contract Standard YAML. No code exists for DCAT or ODCS |

## What this changes in the plan

1. **P6.6 glossary: up.** There is nothing to promote. Business meanings must be switched on and compiled on both
   estates. Terms then come from three places, and none of them has been reviewed: meanings, requirement terms and
   application labels (iDempiere's `AD_Element` names are in the dictionary, RFC 0212).
2. **P6.5 domains and owners: up.** Domains are a naming rule today, and no person is named as owner anywhere.
3. **P6.8 quality: about the same.** Rules exist in great number (16,272), so the work is the score model, the
   roll-up, the steward's rule format and storing results as facts. Results are recorded today per run (lakehouse
   facts), not per rule.
4. **P6.7 labels: about the same, with a caveat.** Every PII proposal on both estates is by column name. The data
   evidence (RFC 0252 profiles) has never been run on them, and scenario 7 ("a new e-mail column is proposed") needs
   it.
5. **P6.13 lineage view and P6.16 OpenLineage: down.** Column lineage, `lakehouse trace` and design-time OpenLineage
   documents exist. The new parts are run events out of ekos-flow and events in.
6. **P6.17 enforcement: up.** The SQL endpoint has schema visibility per role, but no row filter and no column mask.
   Both are engine work in `lake-endpoint` and DataFusion, with tests per policy shape.
7. **A dependency the plan does not list: lakehouse-docs.** Classification, DQ rules, RACI and the OpenLineage
   documents are generated there in Python. The RFCs must decide one of two things:
   - those generators write ledger facts, and the catalog reads them;
   - the catalog reads the twin.

   Two sources for one fact would disagree.
8. **The acceptance scenarios need approvals a person makes.** On both estates every review is undecided. Scenarios
   1, 5 and 9 ("who approved it") need the owner, not an agent, to approve real items before they can pass.
