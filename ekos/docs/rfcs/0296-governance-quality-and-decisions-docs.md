# RFC 0296: Governance, data quality and decision records

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0285, renumbered — 0281–0286 were taken by the ETL-verify series)
**Status of the work:** built 2026-12-11 (EKOS devlog_394, ekos-lakehouse devlog_51): DQ-RULES, ADR, RISK, DEBT,
GOV-CLASS, GOV-OWN and GOV-META generated on iDempiere + the Pagila fixture; GOV-ACL and ROADMAP stay manual (see the notes).
**Umbrella:** RFC 0292. **Builds on:** RFC 0208 (PII register, DQ catalogue, decisions page), RFC 0233 (integrity
index), RFC 0213 (review decisions and sign-off), RFC 0254 (open questions).
**Code:** ekos-lakehouse `tools/lakehouse-docs`. EKOS `docs-gen::estate` (findings, integrity).

## Problem

- Classification is binary today (PII or not). The standard uses four levels.
- Owners exist only for the project as a whole, not per dataset.
- DQ rules exist (dbt tests, reconciliation, check metrics) but not in the standard's form: rule id, dimension,
  threshold, severity. Technical and business rules are not told apart.
- Decisions are one page. The standard expects one ADR per decision, with alternatives and status.
- Findings, open questions and conflicts are there, but there is no risk register and no technical debt register.

## Artifacts

| doc_id | Path | Pri. |
|---|---|---|
| GOV-CLASS | `governance/data-classification.md` | should |
| GOV-OWN | `governance/data-ownership.md` (RACI) | should |
| GOV-PII | `governance/pii-and-security.md` (existing; security part moves to RFC 0295) | should |
| GOV-ACL | `governance/access-control.md` | should |
| GOV-META | `governance/metadata.md` | should |
| DQ-RULES | `quality/data-quality-rules.md` | must |
| ADR | `architecture/decisions/index.md` + `ADR-nnn-*.md` | must |
| RISK | `architecture/decisions/risks.md` | should |
| DEBT | `architecture/decisions/tech-debt.md` | enterprise |
| ROADMAP | `architecture/decisions/roadmap.md` | enterprise (manual) |

## Design

### Classification

Four levels: Public, Internal, Confidential, Restricted.

- An approved PII mask gives Restricted.
- A PII classifier candidate not yet reviewed gives Confidential, marked *pending review*.
- Everything else takes the project default (`[governance] default-class`, else Internal).

The class flows to tables (the highest class of their columns) and to sources (RFC 0295). Any override is a
review decision recorded in the ledger.

### Ownership (RACI)

Rows: functional areas (source) and datasets (silver, gold). Columns: Responsible, Accountable, Consulted,
Informed. Filled from `[[owners]]` with an optional `scope` (area or dataset glob). Empty cells are manual. The
page counts datasets without an accountable owner.

### Access control

Manual in this RFC, a matrix of role × dataset. Reading grants from Trino or Polaris is a follow-up.

### DQ rules in the standard form

| Field | Source |
|---|---|
| rule id `DQ-nnn` | stable ids (RFC 0294) |
| dataset, column | test target |
| expression | test SQL or reconciliation tier |
| dimension | from the test type: `not_null` → completeness, `unique` → uniqueness, `accepted_values` / `relationships` → validity / consistency, freshness → timeliness, reconciliation → accuracy |
| threshold | test `warn_if` / `error_if`, reconciliation tolerance, else 100 % |
| severity | `error` → Critical, `warn` → High, check metric → Medium; overridable |
| kind | **technical** (generated tests, reconciliation) or **business** (tests tied to a `BR-nnn` or written by a person) |
| last result | run results |

The page leads with failing rules, then lists everything by dataset.

### ADRs

`decisions.md` becomes one file per decision: **Context**, **Decision**, **Alternatives**, **Rationale**,
**Consequences**, **Status** (Proposed, Accepted, Deprecated, Superseded).

- **Platform decisions** (storage format, orchestration, catalog): generated from lock settings with their
  defaults as context. Alternatives and rationale are manual sections.
- **Per-table load decisions:** one ADR per pattern, listing its tables and their evidence, not one ADR per
  table.
- **Review decisions** (RFC 0213), such as a scope change or a masking approval: Accepted, with who and when.
  When a signed-off decision goes stale, its ADR shows Superseded with the reason.
- **Refused tables:** one ADR listing them with the reason for each.

### Risks and technical debt

- **Risks:** from estate findings, open questions (highest priority first), open conflicts and failing Critical
  DQ rules. Each risk shows its evidence link and the impact (from impact analysis). Mitigation is manual.
- **Technical debt:** from RFC 0233 integrity findings (broken references, dead code, cycles) and `lakehouse
  check` metrics below their target.

### Metadata

How EKOS keeps technical, business, operational and lineage metadata (ledger, Ossie, RDF, LinkML, dbt artifacts),
and which ISO/IEC 11179 data-element fields the twin carries (RFC 0297).

## Done when

On Pagila, every dbt test appears exactly once in DQ-RULES, with a dimension and a severity. `decisions.md` is
split into ADR files, and the old path redirects. Every iDempiere estate finding with a severity of warning or
above appears in the risk register.

## Implementation notes (2026-12-11)

Decisions taken while building it, against the text above:

- **DQ rules** (`lakehouse_docs/governance.py`). One rule per dbt test (generic and singular), per source table's
  reconciliation and per `lakehouse check` metric; ids `DQ-nnn` in the same `<docs>/_ekos/ids.json` as RFC 0294's.
  Two identical tests on one column get `#2` in their subject, so each still appears once. Dimensions: `not_null` →
  completeness, `unique` / unique combination → uniqueness, `accepted_values` → validity, `relationships` →
  consistency, `recency` / `freshness` → timeliness, reconciliation and a singular `reconcile_*` test → accuracy,
  any other test → validity; check metrics are completeness except drift and lint (consistency). Thresholds are
  `warn_if` / `error_if` when a test has them, else 100 %. Severity as the RFC says; `[governance.severity]
  "DQ-007" = "Low"` overrides one. A test is **business** when it checks a `BR` (a mart term's column), comes from
  application code, was described by a person, or is a singular test; anything else is technical. Pagila has no
  freshness test, so it has no timeliness rule.
- **Classification.** Overrides are `[governance.classification]` entries in `lakehouse-docs.toml`, each with a
  reason, not review decisions in the ledger: lakehouse-docs does not read the ledger. A silver or gold column takes
  the highest class of its lineage roots, so a masked column stays Restricted (a keyed hash is still personal data).
  The data dictionary gained a *Class* column. The source's class per table (RFC 0295) is on the classification page.
- **Ownership.** `[[owners]]` gained `scope` (an area or dataset glob) and `raci` (letters). Without `raci`, a
  *Data owner* is Accountable and a *Technical owner* Responsible (the roles the example configuration uses); any
  other role is listed as needing letters.
- **ADRs.** Platform ADRs keep their old numbers 001–006 (claimed in that order on a first run) and name the plan
  settings they rest on. Load decisions are one ADR per (mode, delete detection) pattern with every table's evidence.
  Masking and refused tables are review ADRs. The old `architecture/decisions.md` stays as a one-line page pointing to
  the index (Markdown has no redirect; the publishers keep it as a page with its own title).
- **Review decisions** (RFC 0213) come from the estate, not lakehouse-docs: `review-decisions/<subject>.md` per review
  subject — Accepted while signed, Superseded when stale (with what changed), Deprecated when revoked, Proposed while
  unsigned — placed under `architecture/decisions/review-decisions/`. `SubjectLine` gained `signed_at` and `note`.
  Without lakehouse-docs, these pages make ADR *partial* (the composer now treats a covered page as partial when the
  artifact's generator is absent, instead of not applicable).
- **Risks and technical debt** have one page per side, merged by the composer like the glossary (composer names
  `risks` and `tech-debt`; sections *Data product*, then *Source application*; the merged page's own headings go one
  level down). Source risks: every reference integrity error (High) and warning (Medium), open conflicts grouped by
  type, invalid database objects, Talend findings by class, open questions (highest priority first; blocking ones
  High). Data-product risks: failing Critical DQ rules, tables whose health is failing / unverified / late, PII
  candidates not reviewed, refused tables. Impact: what reads the dataset downstream (`ref` graph), or for a source
  table the foreign keys into it and the routines that read or write it; an integrity finding names its code
  location. Debt: integrity findings, cycles and unused objects (source); check metrics below target and partial
  transformation specifications (data product). Mitigations and the plan are manual sections.
- **Access control and roadmap** stay manual (stubs): reading grants from Trino or Polaris is the follow-up.
- **Metadata** lists the stores and exports per kind of metadata and the ISO/IEC 11179 fields each data element
  carries, with the page that shows each.

