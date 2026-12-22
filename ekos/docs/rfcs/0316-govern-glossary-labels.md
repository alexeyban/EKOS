# RFC 0316: ekos-govern — the business glossary, labels and their propagation

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299, Phase 6 ("RFC 0287" in the plan of 2026-12-21). Plan subtasks P6.6, P6.7, P6.12, P6.19
(SKOS), P6.20 (Purview import).
**With:** RFC 0315 (assets, domains; decisions G1–G12), RFC 0317 (lineage), RFC 0318 (quality, products, policies).

**Builds on:**
- RFC 0157 (PII proposals; the conservative rule), RFC 0170 (business meanings), RFC 0172 (conflicts);
- RFC 0193 (masks in silver);
- RFC 0212 (the application dictionary), RFC 0213 (review and sign-off), RFC 0215 (requirement terms);
- RFC 0247 (annotations: synonyms, instructions), RFC 0252 (profiles: counts and code literals only);
- RFC 0270 (RDF and SPARQL; SKOS read as a vocabulary);
- RFC 0296 (classification in lakehouse-docs).

## 1. Problem

The P6.1 inventory found the glossary empty on both estates. The review's Glossary subject has 0 items, and
business meanings (RFC 0170) are switched off in both projects.

Labels exist only as proposals:

| Estate | PII proposals | Basis | Decided |
| --- | --- | --- | --- |
| iDempiere | 195 | the column's name | 0 |
| Dolibarr | 139 | the column's name | 0 |

A separate four-level classification lives in lakehouse-docs' generated pages. No label follows lineage: a column
copied from an e-mail column into silver and gold carries no mark unless its own name says "email".

## 2. Terms

`GovernTerm` is keyed by its domain and its name. It holds:

- name, definition, synonyms and abbreviations;
- a parent term (hierarchy);
- its domain and its owner;
- status: `draft`, `approved` or `deprecated`;
- links to columns, measures and marts, each with how it was made (§2.2);
- the evidence of each statement.

### 2.1 Where drafts come from

None of these sources is approved by being imported. Each draft names its source.

| Source | What it gives |
| --- | --- |
| Business meanings (RFC 0170, once `[semantics]` is on) | `BusinessConcept` with its definition and the columns that carry it; `EnumMeaning` for code values |
| Requirement terms (RFC 0215) | the terms a mart's specification resolved, with the measure or dimension they became |
| Application labels | iDempiere's `AD_Element` names and help (RFC 0212 dictionary); Dolibarr's language files for field labels |
| Annotations (RFC 0247) | approved synonyms and comments a person wrote |
| Imports | SKOS (§6), Purview (§7), another catalog's glossary |

### 2.2 Links

A term is linked where a definition was resolved, not by name similarity alone:

- a `BusinessConcept` carried by a column;
- a requirement term mapped to a measure;
- an `AD_Element` used by a column;
- a person's decision.

A name match without such evidence is offered as a proposal with its reason. Terms **do not propagate along
lineage**: a downstream column is a different thing until someone says it means the same.

### 2.3 Approval and versions

- **Approval** goes through the existing review mechanism. Terms become items of the `glossary` subject, and a
  domain's terms are signed off as a set: the sign-off is bound to the digest of the approved definitions and is
  stale when one changes.
- **Approving or deprecating** a term is human-only.
- **A changed definition is a new version.** The old one stays in the ledger with its dates; the page shows the
  history.

### 2.4 Impact of a change

Before a change is approved, its impact is computed and shown on the review item: the measures, marts, charts and
products linked to the term, directly or through lineage. Lineage comes from RFC 0317.

## 3. Critical data elements

A column or measure can carry the flag `critical` with a reason. Its rules get stricter thresholds (RFC 0318 §3).
The flag is proposed where a column feeds an approved measure of a published product, and set by the domain's owner.

## 4. Labels

`GovernLabel` is keyed by the asset and the label:

- a label from the **taxonomy**: a file in the project, `govern/labels.toml`, with a shipped default (G7);
- a **sensitivity level**: `public`, `internal`, `confidential` or `restricted`, the four levels lakehouse-docs
  already uses (RFC 0296);
- the **method** and **confidence**, and its **state**: `proposed`, `applied` or `confirmed`.

Default taxonomy (G7):

| Family | Labels |
| --- | --- |
| Personal data | e-mail, phone, postal address, person name, national id, date of birth, payment card, bank account |
| Credentials | credential |
| Financial | amount, account |

These are the classes RFC 0157 and the review already use. Health and similar special categories come only when a
project adds them.

### 4.1 Evidence

A label is proposed per column, and each proposal records its method:

1. **The name**: today's only method.
2. **The data pattern**: share of values matching a pattern, computed in SQL. Only counts leave the database
   (RFC 0252).
3. **The code**: a column the application validates as an e-mail, masks, or passes to a mail call.
4. **Application metadata**: a dictionary's reference type.

Confidence comes from which methods agree. On both estates the data method has never been run. Scenario 7 of the
plan needs it.

### 4.2 Conservative application

A personal-data label is **applied as soon as it is proposed**: masked downstream and visible in the label view.
**Only a person can downgrade it** (the RFC 0157 rule). Raising a level needs no approval; lowering one does.

### 4.3 Propagation along lineage

Labels flow downstream through column lineage (RFC 0317). A derived column inherits each upstream label, unless the
transformation removes the reason for it. In that case the propagation records an **exception** with its evidence,
and a person confirms it.

| Transformation | Propagated? |
| --- | --- |
| copy, rename, cast, trim, case change, concatenation, join key | yes |
| aggregate over groups (`count`, `sum`, `avg` with a `GROUP BY`) | exception proposed: "aggregate over groups". Not automatic: a group of one person is that person, so the exception needs a minimum group size the policy states (RFC 0318 §5) |
| hash with a salt, the project's mask function (RFC 0193) | exception proposed: "masked" or "hashed" |
| constant, row count, a filter only | not propagated: the column does not carry the value |
| unknown (lineage unresolved) | propagated: when in doubt, keep the label |

A label never disappears downstream without a recorded reason. A property test over random lineage graphs holds this.

### 4.4 The label view

For each label, the view lists every column that carries it, own or propagated. Each entry shows the path from the
labelled source, the exceptions with their reasons, and the policies that apply (RFC 0318).

## 5. Review

The existing subjects become the editing side of these objects, so there is one source of truth:

- **`pii`** becomes `labels`: every label proposal is an item. Accepting one confirms it; rejecting one is a
  downgrade, which is human-only.
- **`glossary`** holds terms.
- **`scope`** stays.

lakehouse-docs' classification and RACI pages read the confirmed facts (RFC 0315 G11).

## 6. SKOS

- **Export:** `ekos export skos`. Approved terms become `skos:Concept` in one `skos:ConceptScheme` per domain, with:
  - `skos:prefLabel`, `skos:altLabel` (synonyms), `skos:definition`, `skos:broader`;
  - `dct:modified`;
  - an `ekos:` link to the evidence.

  The export is byte-identical for a ledger commit, written by the RDF writer of RFC 0270.
- **Import:** a SKOS file becomes **draft** terms with their source. Today's vocabulary reader reads labels only
  (RFC 0270 R4); it is widened to definitions and `broader`.

## 7. Import from Purview

The import is one-time (G2), and every item arrives as a proposal. P6.2 found these paths:

| Content | Path |
| --- | --- |
| Glossary terms with hierarchy, status, experts and stewards | Data Map API `2023-09-01` (`/datamap/api/atlas/v2/glossary`) for the classic glossary; Unified Catalog API (preview) `/datagovernance/catalog/terms` for the new one; a classic glossary CSV export as the fallback |
| Classifications on columns, descriptions, contacts | Data Map API, entities |
| Lineage | Data Map API, `lineage/{guid}` (RFC 0317) |
| Domains, data products, critical data elements, policies | Unified Catalog API (preview) |

- **Matching:** an imported item is matched to an asset by qualified name (RFC 0315 §3.1), after normalising
  Purview's qualified names (`mssql://server/db/schema/table`, Atlas `qualifiedName`). Unmatched items are listed in
  a report and kept as drafts, never dropped.
- **What cannot be imported:** sensitivity labels have no documented API field, and data-quality results have no
  confirmed endpoint. The report says so.
- **Tested on documented schemas only.** No Purview account can be created any more (P6.2), and the owner has none
  (2026-12-22). The import is built and tested against fixtures written from Microsoft's documented API schemas and
  the classic glossary's CSV format. Documentation, release notes and the demo say so, and never claim it was run
  against a live account. A customer's export, with their consent, is the first real test.

## 8. What must hold (tests)

- A label never disappears downstream without a recorded reason (property test over random graphs).
- A propagated label is masked downstream before any person confirms it (scenario 7).
- No sampled value is stored: a data-pattern proposal holds counts and the pattern's name only.
- Every human-only action is refused through MCP and through an API token (`review_guard`).
- A term change's impact lists every measure, mart and chart linked through lineage. A planted extra link is caught.
- The SKOS export is byte-identical for a commit, and survives an import → export round trip.

## 9. Not in this RFC

- Quality rules, products and policies: RFC 0318.
- Lineage computation: RFC 0317.
