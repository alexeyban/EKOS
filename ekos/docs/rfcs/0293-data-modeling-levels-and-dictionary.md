# RFC 0293: Data modeling levels and data dictionary

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0282, renumbered — 0281–0286 were taken by the ETL-verify series)
**Status of the work:** built 2026-12-10 (EKOS devlog_392, ekos-lakehouse devlog_49): all eleven artifacts generated on iDempiere + the Pagila fixture.
**Umbrella:** RFC 0292. **Builds on:** RFC 0214 / 0254 (estate, passport), RFC 0213 (scope review), RFC 0208 (silver
ER, data dictionary).
**Code:** EKOS `docs-gen::estate` (source side). ekos-lakehouse `tools/lakehouse-docs` (target side).

## Problem

The standard asks for three modeling levels, **conceptual**, **logical** and **physical**, separately for the
source (as-is) and the target (to-be), plus a data dictionary that is more than the column list.

Today:

- Estate ER diagrams and table pages mix logical and physical content: engine types next to business meaning.
- There is no conceptual (entity-level) view. A 900-table ERP shows functional areas, not business entities.
- Target: the silver ER is physical. Gold has no fact/dimension classification. History handling (snapshots) is
  not stated as an SCD strategy.
- The data dictionary exists only for the target (`governance/data-dictionary.md`). On the source side, column
  meaning is spread over the table pages.
- Naming conventions are applied by the generators but not written down.

## Artifacts

| doc_id | Path | Pri. |
|---|---|---|
| DM-SRC-CON | `source/conceptual-model.md` | should |
| DM-SRC-LOG | `source/logical-model.md` | must |
| DM-SRC-PHY | `source/physical-model.md` (the existing table pages stay as its detail) | must |
| DM-SRC-DICT | `source/data-dictionary.md` | must |
| DM-TGT-CON | `target/conceptual-model.md` | should |
| DM-TGT-LOG | `target/logical-model.md` | must |
| DM-TGT-PHY | `target/physical-model.md` | must |
| DM-TGT-DICT | `governance/data-dictionary.md` (existing, extended) | must |
| DM-TGT-DIM | `target/gold/dimensional-model.md` | should |
| DM-TGT-SCD | `target/history-strategy.md` | should |
| REF-NAMING | `architecture/naming-conventions.md` | should |

## Design

### Conceptual model

- Entities are the in-scope tables after collapsing tables the scope review classed as `translation`, `log`,
  `config` or `transient`. Header/line pairs found by FK and naming (`C_ORDER` / `C_ORDERLINE`) collapse into one
  business entity.
- Names: the business name, or the application model's window name when its licence allows, else the table name.
- Relationships: FKs deduplicated per entity pair, labelled with the FK column's business name.
- No attributes, no keys.
- Above 40 entities: one diagram per functional area, plus an area-to-area overview.
- The collapse rules are listed on the page, so a reader can see why an entity is missing.

### Logical model

- Mermaid `erDiagram` with attributes: business name and a **logical type** (identifier, code, text, amount,
  quantity, date, timestamp, flag), mapped from the engine type and the column's role.
- PK and FK markers. Cardinality from the FK column: nullable gives `o{`, not null gives `|{`, a unique FK gives
  1:1.
- No engine types, no indexes. Audit columns (`CREATED`, `UPDATEDBY`, …) are stated once as a convention, not
  repeated on every entity.
- Coded columns link to the passport's `## Codes`.

### Physical model

The current table content without the business sections: engine types, nullability, PK/FK/unique/check
constraints, plus indexes, partitions and tablespaces **where the engine plugin reports them** (RFC 0255
capability). A missing capability is stated, not left blank.

### Target side

- **Logical / physical** for silver and gold, built the same way from the dbt project and `catalog.json`.
- **Dimensional model.** A gold model is a *fact* when it has numeric measures and FKs to two or more other gold
  models, and a *dimension* when other gold models reference it. Otherwise *other*. The rule and each
  classification are shown, and a mart description can override them.
- **History strategy.** One table: per silver/gold model, the history type (none, snapshot / SCD2, append-only),
  the key and the validity columns, from dbt snapshots and the lock settings.

### Data dictionary (source and target)

One row per column:

| Field | Source |
|---|---|
| name, type, nullable | catalog / dbt |
| business name, description, business meaning | passport *what a row is*, database comments, licensed docs |
| allowed values | code lists (`## Codes`), check constraints, `accepted_values` tests |
| source mapping (target only) | column lineage |
| transformation | link to the STM row (RFC 0294) |
| classification | RFC 0296 |
| example values | **code lists and documentation only**. The RFC 0214 no-values gate stays: no value is ever read from a row |

Large dictionaries are paged per functional area (source) or per layer (target).

### Naming conventions

The conventions the bronze/silver/gold generators apply, read from their configuration (prefixes, case, meta
columns, schema per layer), plus the objects that break them.

## Done when

On iDempiere (PostgreSQL), all four source Must artifacts are *generated*. On Pagila, all target Must artifacts
are *generated*. A golden test shows the conceptual collapse on the estate fixture. The no-values test covers
both dictionaries.

## Implementation notes (2026-12-10)

Decisions taken while building it, against the text above:

- **No window names.** The ledger's application model (`ModelTable`) has column business names but no table or
  window name, so a conceptual entity is named after its table.
- **Audit columns are measured, not listed.** A column is stated once as a convention when at least half of the
  in-scope tables (and at least five) carry it: `CREATED`, `UPDATEDBY`, `AD_CLIENT_ID`, … on iDempiere, `_ekos_*`
  on the target. No engine- or product-specific list.
- **Cardinality** is drawn parent → child: the parent side `||` when the key column is mandatory, `|o` when it may
  be empty; the child side `o|` when the key is the child's whole primary key (1:1), else `o{`.
- **Large areas.** A conceptual model above 40 entities is an area-to-area overview plus one diagram per area
  (the 40 best-connected entities each). A logical area diagram is capped at `[docs-estate] max-er-tables`. A
  dictionary area is split into pages of about 1,000 columns at table boundaries (iDempiere's largest page was
  850 KB, now 185 KB).
- **Physical model.** EKOS's catalog readers record no indexes, partitions or tablespaces; the page says so
  rather than leaving columns empty. The target side says the same of partitioning and sort order.
- **Gold typing.** A column of a composite grain (`month`) keeps its own type; a gold column with no declared type
  takes its single source column's type, and its sources' names count for amount/quantity (`revenue` =
  `sum(payment.amount)` → amount).
- **Dimensional override** is the mart definition's front matter `kind: fact | dimension`.
- **Version skew.** When a generator writes an artifact's detail pages but not the artifact's own page (an older
  lakehouse-docs), the composer keeps the detail as a stand-in (*partial*) instead of dropping it.
