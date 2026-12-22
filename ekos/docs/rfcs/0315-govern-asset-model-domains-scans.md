# RFC 0315: ekos-govern — the asset model, domains and scans

**Status:** proposed (2026-12-22).
**Program:** RFC 0299 (Data Platform), Phase 6. The Phase 6 plan of 2026-12-21 calls this "RFC 0286"; that number
was taken, and RFC 0299 had reserved 0315–0318. Plan subtasks P6.4, P6.5, P6.10, P6.11, P6.22.
**With:** RFC 0316 (glossary and labels), RFC 0317 (lineage and OpenLineage), RFC 0318 (quality, products, policies).
**Evidence:**
- `docs/plans/ekos-govern-inventory.md` (P6.1: what exists, counted on the iDempiere and Dolibarr estates);
- `docs/plans/ekos-govern-purview.md` (P6.2: Purview's retirement and its export paths).

**Builds on:**
- RFC 0029, 0060 (identity as reviewable hypotheses);
- RFC 0170 (business semantics), RFC 0171 (freshness), RFC 0181 (read scopes);
- RFC 0213 (review subjects and sign-off);
- RFC 0247 (annotations), RFC 0252–0254 (profiles, questions, testimony), RFC 0269 (`ekos-read`);
- RFC 0292–0298 (the data-project documentation and its twin);
- RFC 0312 (ekos-flow).

## 1. Problem

A data steward, an analyst or an auditor asks four questions about a table, a column, a mart or a chart:

- what it is;
- where it comes from;
- who approved it;
- whether they may use it.

EKOS already holds most of the answers, but in pieces, each in a different place:

| Answer | Where it is |
| --- | --- |
| What a column is | compiled objects, review items, annotations, the documentation twin |
| Where it comes from | lineage edges, `lakehouse trace` |
| Who approved it | sign-offs and lakehouse approvals |
| Whether it may be used | read scopes, PII review items |

No page brings them together for a reader. Nothing in EKOS says who owns an asset or which business domain it
belongs to.

The P6.1 inventory measured how far the pieces are from a catalog. On iDempiere:

- **Undecided review:** 902 scope proposals, 195 PII proposals and 422 conflicts, with no decision and no sign-off.
- **No glossary:** 0 glossary items, and no business meanings compiled.
- **No owners:** 853 of 853 datasets have no accountable owner.
- **Governance only on paper:** lakehouse-docs writes a four-level classification, 16,272 data-quality rules and RACI
  tables as documentation files, not as ledger objects.

ekos-govern makes this a **governance catalog generated from evidence**:

- every asset has one page with the same facets;
- every facet is a view over ledger objects;
- every statement carries its evidence and its approval;
- people confirm what was generated rather than write it.

It is not a scanner of everything in a cloud, not a data-loss-prevention suite, and not a second store.

### Purview

The program plan named Microsoft Purview as the reference. Purview's data governance (Unified Catalog and the classic
Data Map) is being retired: no new accounts, and support ends 12 Nov 2027. Purview stays a checklist of what a
catalog must do (P6.2). It is not a product to stay compatible with. The import from it is RFC 0316 §7.

## 2. Decisions

| ID | Decision | Choice | Why |
| --- | --- | --- | --- |
| G1 | Name and framing | **A governance catalog generated from evidence**; "Purview" only as a checklist | P6.2: Purview data governance is retired |
| G2 | Purview import in v1 | **Yes**, one-time, as proposals | It has a deadline (12 Nov 2027) that no other feature has; RFC 0316 §7 |
| G3 | First external catalog to publish into | Chosen by a one-day check of OpenMetadata's and DataHub's ingestion APIs (RFC 0317 §6) | One in v1 |
| G4 | Policy language | Our own small YAML schema, compiled to each enforcement point (RFC 0318) | Few shapes; every shape tested per enforcement point |
| G5 | Identity for owners, groups and requests | OIDC groups where the console signs people in with them (RFC 0180/0251), console roles otherwise | One identity model with the console |
| G6 | Objectives and key results | **Out** of v1 | A management feature, not a data one |
| G7 | Default label taxonomy | Personal data, financial, credentials; health and similar categories when a project adds them | RFC 0316 §4 |
| G8 | Release in one step or two | **Two**: catalog, glossary, labels, lineage and quality first; policies and enforcement second | Enforcement needs engine work the inventory found missing (row filters, column masks) |
| G9 | Open source or paid parts | **The owner's decision.** These RFCs assume everything is open source, like the rest of the program | Nothing in the design depends on it |
| G10 | Repository | **EKOS core** for the catalog: crate `govern`, `ekos govern …` commands, console pages, MCP read tools. **ekos-lakehouse** for what touches pipelines and engines (marts as products, rules compiled into dbt tests, results from runs, enforcement at the SQL endpoint, Superset synchronisation, OpenLineage run events) | Every catalog facet is a view over the ledger, and the reader's pages need the console proper; extension pages (RFC 0198) are panels of command output |
| G11 | lakehouse-docs and the catalog | **The ledger becomes the source.** Classes, owners and DQ rules are written as `Govern*` facts. lakehouse-docs' classification, RACI and DQ pages read them through the Python package (RFC 0269) instead of deriving them again | Two derivations of one fact would disagree; the twin stays an export |
| G12 | Who decides | People. Approving a term, downgrading a label, publishing a policy and deciding a request are **human-only** (`review_guard::HUMAN_ONLY`); MCP stays read-only | The RFC 0213 rule |

## 3. Assets

An **asset** is anything a person may want to find, trust or control. It is a **view over objects that already
exist**, never a copy.

| Asset type | Backed by |
| --- | --- |
| `system` | a `[[sources]]` entry, a `[[databases]]` entry (live catalog), the lakehouse, a BI tool |
| `table`, `view`, `column` | `Table` / `View` objects (scripts, live catalogs, dbt models); bronze, silver, gold tables (`LakehouseTable`); a column is a named entry of a table's `columns` (as RFC 0270's `ekos:hasColumn`) |
| `routine`, `job` | `Procedure`, `Trigger`, `TransformNode` jobs (Pentaho, Talend), ekos-flow assets (RFC 0312) |
| `mart`, `measure` | `LakehouseMart` and its approved specification's measures |
| `dashboard`, `chart` | dashboard bundles (RFC 0258) |
| `code` | `JavaType`, `PhpClass`, Perl, Python and other symbols that read or write data (`ReadsFrom` / `WritesTo`) |

### 3.1 Identity

An asset's id is a UUID v5 of its type and its **qualified name**:

- `<system>/<schema>.<table>[.<column>]` for a database object;
- `lakehouse/<layer>/<relation>` for a lakehouse table;
- `mart/<name>[.<measure>]`, `dashboard/<key>[/<chart>]`;
- `code/<language>/<qualified symbol>`.

The qualified name is what an import matches on (RFC 0316 §7, RFC 0317 §5). It survives a recompile, because
object ids that already exist are deterministic in what they name.

The same real-world entity in two systems is two assets linked by the existing `SameAs` hypothesis. Examples are a
source table, its bronze copy and its silver model. The link is unconfirmed until a person confirms it (RFC 0029).
Lineage already connects the layers; identity only says they are one thing to a reader.

### 3.2 Facets

Every asset page has the same facets. A facet is computed on read from current objects (the latest compile:
`ckm/model.json` and the `current.json` manifests). A deleted file's objects never show.

| Facet | From |
| --- | --- |
| description | author text first (comments, RFC 0146/0169), then annotations (RFC 0247), then documentation sections, then generated text, each marked with its source |
| owner, domain | `GovernDomain` (§4) |
| terms | `GovernTerm` links (RFC 0316) |
| labels | `GovernLabel` (RFC 0316) |
| lineage | RFC 0317 |
| quality | `GovernRule` results and the score (RFC 0318) |
| policies | `GovernPolicy` (RFC 0318) |
| approvals | sign-offs whose digest covers the asset (RFC 0213), mart approvals, term and label decisions; each with who, when, and whether it is still valid |
| history | the asset's facts over time (`AS OF`, RFC 0096) |
| evidence | every statement above links to its evidence record |
| freshness | when the asset's metadata was last compiled from its source, and whether the source changed since (RFC 0171, per asset) |

### 3.3 Service

The asset index is pure over objects, relationships and the current manifests:

- crate `govern`, module `assets`: built once per compile and kept as `<state>/govern/assets.json`, like the review
  state cache;
- `ekos-read` tools `govern_asset` and `govern_search`, so the CLI, the MCP server (`ekos_govern_asset`,
  `ekos_govern_search`, read-only, in `SCOPED_TOOLS`) and the Python package answer alike;
- a read scope (RFC 0181) restricted to a domain or a source sees only its assets, terms and lineage edges. The leak
  suite (`read_scope.rs`) gains a case per new tool.

## 4. Domains and owners

`GovernDomain` is a new custom kind, keyed by its name:

- **Holds:** name, description, owners, stewards, and membership rules.
- **Membership rules** match by system, schema, table glob or module.
- **Owners and stewards** are identities: OIDC subjects or group names (G5). They are not free text, and no contact
  details are kept beyond what the console already has.

The life cycle:

1. **Created by an admin** (`ekos govern domain add`, class admin).
2. **Membership proposed** from structure: functional areas (today a name prefix), schemas, Java packages, PHP
   module directories, Dolibarr's module list, iDempiere's `AD_Table.EntityType`. Each proposal shows the rule it
   came from.
3. **Confirmed by the domain's owner** (human-only).
4. **Every asset in exactly one domain or in "unassigned".** Unassigned is a count on the estate health page, never
   hidden.

`[[owners]]` in `lakehouse-docs.toml` (RFC 0296) becomes an import into domain ownership (G11).

## 5. Scans

A scan is the existing pipeline, `build` → `recover` → `resolve` → `compile` → `commit`, for the sources of a project.
It also covers a live catalog read (`[[databases]]`) and a profile run (RFC 0252) where configured. Nothing new
analyses anything.

- **Scheduled** per source on the orchestrator in use (P6.22): ekos-flow (RFC 0312) when the project uses it,
  console schedules (RFC 0132) otherwise.
- **Incremental by construction.** Build fingerprints and pass caches (RFC 0135) skip what did not change. The scan's
  report counts assets added, changed and removed.
- **Freshness per asset:** the time of the last compile that read it, and `FRESH001` when its source changed since.

## 6. Search and the catalog home

- **Search** ranks assets, terms and products together. It uses the existing retrieval: BM25 + vector, RRF
  (RFC 0118/0125).
- **Filters:** type, domain, label, owner, quality band, approval state.
- **An asset's search text** is its qualified name, its descriptions, its terms' names and synonyms, and its labels.
- **Browse** by domain, by product, by system.
- **The catalog home** (console, P6.11): search, the domains with their health, recently changed assets, and the
  reader's own queue (items they own that wait for a decision).

## 7. What must hold (tests)

- An asset never shows a fact from an object outside the current compile (a deleted model's table).
- Ids are stable across a recompile of an unchanged repository, and across a rename only through the qualified name.
- A restricted reader sees no asset, term, label or lineage edge outside its scope, through every new tool.
- No value from a source row is stored in any `Govern*` object. The ledger scan test of RFC 0154/0157 is extended to
  the new kinds, with zstd frames decompressed.
- The asset index is byte-identical for an unchanged ledger.

## 8. Measurements

On iDempiere:

- the asset count;
- search latency at the 50th and 95th percentiles;
- asset page time, cold and warm;
- the index build's time and memory;
- a full rescan and an incremental one.

These are published with the demo (P6.24).

## 9. Not in this RFC

- Glossary, labels and the Purview import: RFC 0316.
- Lineage and OpenLineage: RFC 0317.
- Quality, products, policies and requests: RFC 0318.
- Objectives and key results (G6).
