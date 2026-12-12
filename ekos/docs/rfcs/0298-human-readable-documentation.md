# RFC 0298: Human-readable documentation — reader layer and readability rules

**Status:** accepted (2026-12-12) — the four decisions in §2 are taken as proposed · **Target:** data-project@2
**Umbrella:** RFC 0292. **Builds on:** RFC 0293–0296 (the content), RFC 0297 (the machine twin), RFC 0214/0254
(estate docs), RFC 0088 (grounded LLM descriptions), RFC 0213 (review and sign-off), RFC 0208 (publishers).
**Code:** EKOS `docs-gen`, `recovery` (list-value labels, already read), `cli` (`docs check`). ekos-lakehouse
`tools/lakehouse-docs`.
**Written against:** EKOS `main` at `b83de4f` (2026-12-11); the output measured is
`alexeyban/ekos-lakehouse-oracle/docs/data-project` (iDempiere on Oracle, generated 2026-11-08). The number
assumes nothing has taken 0298 since.

## 1. Problem

The data-project profile now generates every Must deliverable (`coverage.md`: "Must: 20 of 20 generated"). The
content is correct and complete. A person still cannot use it. It is written for machines: it answers "which
standard artifact exists" and not "what do I need to know".

Measured on the iDempiere output:

| # | Symptom | Evidence |
|---|---|---|
| P1 | Too much to read | 8,122 files, 128 MB. `quality/data-quality-rules.md` 2.6 MB, `source/er-diagram.md` 400 KB, `source/index.md` 118 KB, `business/business-rules.md` 18,854 lines |
| P2 | One subject is spread over several pages, and no page joins the pieces | `C_ORDER.DOCSTATUS` appears as `CHAR(2)` + `AD_Reference_ID=131` (`source/tables/`), as "Document Status" (`source/data-model/`), as `accepted_values ['??','AP','CL','CO','DR',…]` (TR-453, BR-292), as a glossary row with 33 links, and as "Complete ✓ 2131" (a line number in `MOrder.java`). No page says that `CO` means Completed. Two full sets of table pages exist: `source/tables` (849) and `source/data-model` (961) |
| P3 | Codes without labels | Every coded column is shown as raw codes. `recovery::app_model::read_list_values` already reads `DOCSTATUS_Completed = "CO"` from the X_ classes; the labels are dropped before the docs are rendered |
| P4 | Each instance is described, not the pattern | TR-453 has 24 numbered steps; 19 are the same `CASE … WHEN 'Y' THEN TRUE`. 849 silver transformations are nearly identical |
| P5 | Nothing is selected | The business overview's "Business entities" lists 41 tables, among them `T_REPORT`, `AD_PINSTANCE` and "Contariner Tree Nodes", beside `C_ORDER`. `business-rules.md` is mostly code-declared `accepted_values`, which are tests, not business rules |
| P6 | Internal details placed where people start reading | Frontmatter hashes, 5,280 empty `ekos:manual` prompts (often the first thing under the title), 27,542 "not run", constraint names (`CBPARTNERBILL_CORDER`), register IDs (`CON-4243`), "Talend jobs: 0", "Pipeline commit: not a git repository" |
| P7 | Numbers without meaning | "open conflicts: 440" with no weight or next step; functional areas named `A`, `AD`, `C`, `M` |
| P8 | Diagrams too large to read | an `erDiagram` with 92 attributes per table; a conceptual model with 546 entities and 1,464 relationships |
| P9 | Navigation by deliverable ID | The home page and `coverage.md` are organised as `DM-SRC-PHY`, `PR-TR`, `SA-C4-2` |

RFC 0297 changes what the Markdown has to do. Agents, validators and CI now read the twin (`_model/`), so the
pages no longer need to carry every fact for a machine. This RFC uses that freedom.

## 2. Decisions to take (owner)

| # | Question | Proposal |
|---|---|---|
| 1 | Where the reader layer lives | A new top-level `guide/` beside the current directories, which become the *reference*. RFC 0292 keeps its directories; nothing is renamed |
| 2 | LLM in the default path | No. Every page is complete with templated prose (§4.4 level 1). LLM narration is opt-in (`--narrate`) and checked against the evidence (§4.4 level 2) |
| 3 | Readability checks: warn or fail | Warn in `ekos docs check` by default; `--strict` fails. The lakehouse CI uses `--strict` from H1 |
| 4 | Profile version | `data-project@2`. `@1` output stays reproducible |

## 3. The rules

These rules apply to every page EKOS generates for people. Each one has a check in `ekos docs check
--readability` (§5). Where a rule asks for a judgement, the check measures a proxy and the threshold is
configurable (`[docs.readability]`).

### Content

**R1 Lead with meaning.** The first block under the title is a sentence or two of prose: what the page covers and
who it is for. Not a table, a placeholder, a count or provenance.
*Check:* the first block after H1 is a paragraph of at least 8 words that is not inside an `ekos:manual` block.

**R2 Codes travel with their labels.** A coded value is never shown alone: `CO` Completed, `DR` Drafted. Lists of
allowed values are shown as code–label tables. Where no label is known, the page says "label unknown".
*Check:* no column with known list values is rendered with a bare code list.

**R3 Business name first, physical name second.** "Sales / Purchase Order (`C_ORDER`)", "Grand total
(`GRANDTOTAL`)". Functional areas get business names (Accounting, Materials, Application Dictionary), not table
prefixes.
*Check:* every entity and area heading on a guide page carries a business name; a heading that is only an
identifier fails.

**R4 One subject, one page.** Every fact about a table (columns, business names, codes, keys, lifecycle, glossary,
rules, lineage, conflicts) is on its entity page. Other pages link to anchors on it; they do not repeat it. The
two table page sets (`source/tables`, `source/data-model`) become one.
*Check:* no two generated pages describe the same table's column list.

**R5 Pattern first, then exceptions.** When N or more items render the same way (default N = 5), the page writes
one sentence with the count and lists only the items that differ. "19 Y/N flags become booleans; the other 73
columns pass through unchanged." "N of 849 silver models follow the standard pattern; these M differ: …"
*Check:* no list or numbered section repeats the same normalised line more than N times.

**R6 Rank before you render.** Tables are ranked (§4.1). Core entities get full guide pages. Standard entities get
a reference page. The rest are one row in an index plus the twin. No list meant for people mixes the tiers
without saying so.
*Check:* every guide list of entities is drawn from tier 1 or labelled with its tier.

**R7 Business rules are rules with business meaning.** The business-rules page holds mart definitions, filters,
lifecycle gates ("only CO and CL orders are sales"), and rules a person wrote. Code-declared allowed values,
not-null and relationship constraints go to the data-quality register (RFC 0296), where they are counted by
pattern (R5).
*Check:* no `accepted_values`, `not_null` or `relationships` row on `business/business-rules.md`.

**R8 Every number comes with a judgement.** A count on a guide page carries a comparison, a consequence or a next
step: "440 open code↔database conflicts; N of them touch columns the marts read — review these first." Counts that are
zero or don't apply ("Talend jobs: 0") are not shown.
*Check:* no zero-valued row in an at-a-glance table; a count row on a guide page has a non-empty "so what" cell.

**R9 Say nothing rather than show blanks.** A table column that is empty for at least 90 % of its rows is dropped
and its few values are stated in a sentence ("One PII candidate: `SENDEMAIL`"). An unfilled `ekos:manual`
section is not rendered (§4.5).
*Check:* no rendered table column that is ≥ 90 % empty; no visible placeholder text.

**R10 Every sentence is grounded.** Each sentence of generated prose is built from ledger facts, and the facts it
uses are recorded (§4.4). LLM sentences that no fact supports are removed, not shown with a warning. Prose a
person has not reviewed is marked "drafted by EKOS" until it is signed off (RFC 0213).
*Check:* every prose block in `guide/` has a fact list in its sidecar; with `--narrate`, the claim check
passes.

### Form

**R11 Size budgets.** A guide page takes at most about 5 minutes to read (≈ 1,200 words plus tables). A table
has at most 7 columns and 40 rows. Anything larger goes to the reference page with a link that says how much is
behind it ("all 92 columns →").
*Check:* word count, column count and row count per guide page.

**R12 Small diagrams.** A guide diagram has at most 9 nodes; a reference diagram at most 25. An ER diagram lists
keys only, never every attribute. Larger graphs are split by area or process.
*Check:* node count per Mermaid block.

**R13 Status as one banner.** When a status column has the same value in every row ("not run"), it becomes one
line above the table: "15,417 tests generated; none run yet (run `dbt build` to fill this in)."
*Check:* no rendered column with a single distinct value over more than 5 rows.

**R14 Provenance goes in the footer.** Frontmatter stays, because regeneration needs it. What is shown sits in a
collapsed footer: ledger commit, source revision, generator version, profile. Constraint names, register IDs
(`CON-`, `BR-`, `TR-`), dbt node names and `ADEMPIERE__` prefixes appear on guide pages only as link targets
or in a "for engineers" box.
*Check:* the share of identifier tokens in guide prose stays at or below 15 % (configurable).

**R15 Navigate by reader and task.** The home page starts from who is reading and what they want to do (§4.3).
The checklist view (`coverage.md`) moves to an appendix.
*Check:* the home page's first section links into `guide/`.

## 4. Design

### 4.1 Ranking

Every in-scope table gets a score from facts the ledger already holds:

| Signal | Weight (default) |
|---|---|
| Read by a gold mart (directly or through a join) | 5 |
| Has a document lifecycle (`DocAction`) | 4 |
| Header of folded line tables (RFC 0293) | 2 |
| Foreign keys pointing to it (in-degree, log-scaled) | 0–3 |
| Classed `business` by the scope review (RFC 0213); `config`, `translation`, `log`, `transient` score 0 | gate |
| Rows (when profiled) | 0–1 |
| A person marked it core (`[docs.reader] core = [...]`) | always tier 1 |

Tier 1 is the top 40 by default (`[docs.reader] core_size`). Tier 2 is the rest of the business class. Tier 3 is
everything else. The ranking is written to `_model/ranking.json` and shown on the reference index so a reader can
see why a table is or isn't core.

### 4.2 Pages in `guide/`

```
guide/
  index.md                    start here: what this data is, by reader (§4.3)
  areas/<area>.md             one per business area: purpose, its core entities, one diagram (≤ 9 nodes)
  entities/<entity>.md        tier 1 only (§4.2.1)
  processes/<process>.md      document flows (§4.2.2)
  questions.md                business questions the marts answer, with the mart and its definition
  attention.md                what needs a person: conflicts by impact, unfilled sections, unsigned pages
```

#### 4.2.1 Entity page (template)

1. **What it is.** One paragraph: the business name, what one row is (the grain), how it differs from similar
   entities. Splitting columns called out, e.g. `ISSOTRX` (Y sales order, N purchase order).
2. **Lifecycle.** Statuses with labels in their order (Drafted → In Progress → Completed → Closed; side exits
   Voided, Reversed), and which statuses the marts count.
3. **Key fields, grouped.** Identity, parties, money, dates, status, flags (flags summarised by R5). At most 15
   rows. Each has a business name, a meaning, the decoded values and a short note where it matters ("in document
   currency").
4. **Relationships in sentences.** "Each order belongs to one business partner. An order has many order lines.
   Shipments (`M_INOUT`) and invoices (`C_INVOICE`) are created from it." Built from FKs, cardinality and line
   folding.
5. **In the lakehouse.** Bronze → silver → which marts, in one line each, with what changes on the way.
6. **Watch out.** Open conflicts on this table, nullable-but-mandatory columns, PII candidates, and known quirks
   from the manual section.
7. **For engineers** (collapsed). Physical names, types, constraint names, register IDs, links to reference and
   twin.

#### 4.2.2 Process pages

A process is a chain of documents linked by foreign keys and lifecycles. EKOS detects chains among tier-1 entities
with a lifecycle and names known ones from a small per-product map shipped with the estate profile:

| Process | Chain (iDempiere) |
|---|---|
| Order to cash | `C_ORDER` → `M_INOUT` → `C_INVOICE` → `C_PAYMENT` → `C_ALLOCATIONHDR` → `FACT_ACCT` |
| Procure to pay | the same tables with `ISSOTRX = N`, plus `M_REQUISITION` |
| Inventory | `M_INVENTORY`, `M_MOVEMENT`, `M_PRODUCTION` → `M_TRANSACTION` |
| Record to report | `GL_JOURNALBATCH` → `GL_JOURNAL` → `FACT_ACCT` |

An unknown product gets chains detected but unnamed ("Document flow 1") until a person names them. Each page has
a diagram (≤ 9 nodes), a step-by-step paragraph per hop (what creates the next document, which status changes),
and the marts that measure the process.

### 4.3 Home page by reader

| Reader | First links |
|---|---|
| Analyst | `questions.md`, the core entities, how to filter sales from purchases, the code tables |
| Engineer joining the team | data flow (one diagram), the standard silver pattern and its exceptions, runbooks |
| Data steward | `attention.md`, glossary, PII and classification |
| Architect / reviewer | architecture pages, decisions, risks, coverage (appendix) |

### 4.4 Prose: two levels

**Level 1, templated (default, no model).** Sentences are built from facts with fixed templates: relationships,
lifecycles, grain, pattern summaries, judgement lines (R8). Each sentence records the fact ids it used in
`guide/<page>.facts.json`. Output is deterministic, so `docs check` can compare it.

**Level 2, narrated (`--narrate`, opt-in).** For tier-1 entities, areas and processes, the RFC 0088 provider gets
the page's fact bundle (and nothing else) and writes the "what it is" paragraph and the process steps. Every
sentence has to cite fact ids. A claim check:

1. splits the text into sentences;
2. rejects any sentence without a citation, or one citing an id that isn't in the bundle;
3. compares identifiers, codes and numbers in the sentence with the cited facts; any mismatch rejects the
   sentence;
4. falls back to the level-1 sentence for whatever was rejected.

Narrated text is cached by the hash of its fact bundle, so it is regenerated only when the facts change. It stays
marked "drafted by EKOS" until signed off (RFC 0213). Once signed off, a narrated block is kept like a manual
section until its fact bundle changes; then it is marked "facts changed since sign-off".

### 4.5 Manual sections

`ekos:manual` markers stay, so regeneration keeps what people write. An unfilled section is rendered as nothing:
the markers are written as HTML comments at the end of the page, and the section is listed on
`guide/attention.md` ("N entity pages have no business owner"). A filled section is shown where its template puts
it.

### 4.6 Reference pages (current directories)

They keep their place and their completeness, and follow R2–R5, R9, R13 and R14:

- `source/tables/*` and `source/data-model/*` merge into one page per table (R4); `source/tables/` stays as
  redirect stubs for one release.
- Transformation specs collapse to pattern + exceptions (R5). TR-453 becomes about six lines.
- `quality/data-quality-rules.md` and `business/business-rules.md` are split by area, and rules are counted by
  pattern.
- `er-diagram.md` becomes one diagram per area, showing keys only.

### 4.7 What the data needs

| Need | Source | State |
|---|---|---|
| Code labels | `recovery::app_model::read_list_values` (X_ class constants) | read; must be stored as facts and passed to `docs-gen` and `lakehouse-docs` (verify, §8) |
| Business names of columns | the application model | already on `source/data-model` pages |
| Area names | product map (iDempiere: entity types and menu tree), else the prefix | new, small |
| Mart → table use | dbt manifest / plan | exists |
| Conflict impact | conflicts × columns read by marts | new join |

## 5. `ekos docs check --readability`

`ekos docs check --readability` runs R1–R15 on the generated tree and writes `_model/readability.json` and a
one-page report (numbers illustrative):

```
guide/entities/c_order.md     ok      4 min read
source/tables/adempiere.ad_column.md
  R11  table has 12 columns (max 7)
  R13  column "Checked by" has one value ("not run") in 41 rows
summary: 812 pages, 37 warnings, 0 failures — score 94/100
```

`[docs.readability]` sets thresholds and per-rule severity. `--strict` turns warnings into failures. The score is
shown on `coverage.md` beside the Must/Should counts.

**Reader evals.** `evals/docs-reader/<project>.yaml` holds questions a newcomer asks, each with an expected answer
and the page that should answer it. Examples for iDempiere:

- What does `DOCSTATUS = 'CO'` mean?
- How do I count sales orders without purchase orders?
- Which tables does an invoice touch from order to payment?
- Which columns may hold personal data on an order?
- Why is table X not in the lakehouse?

An answer passes when the expected page holds the answer within its first two screens (heading path plus at most
40 lines). The eval runs without a model: it checks that the answer's facts are on the page, in that region.

## 6. Phases

| Phase | Content | Exit |
|---|---|---|
| **H0 Rules and baseline** | `docs check --readability` with R1–R15; baseline on iDempiere and Pagila | Baseline report recorded in a devlog; reader eval files for both |
| **H1 Fix the reference (deterministic)** | R2 labels, R4 merge, R5 patterns, R7 rule split, R9 blanks, R13 banners, R14 footer, R12 per-area ER | iDempiere warnings cut by at least 80 %; total size under 40 MB excluding `_model/`; TR-453 under 10 lines |
| **H2 Ranking and entity pages** | §4.1, §4.2.1 at level 1, `guide/index.md`, `areas/`, `attention.md` | 40 tier-1 pages; reader eval questions 1, 2, 4 and 5 pass |
| **H3 Process pages** | §4.2.2 with the iDempiere map; unnamed chains elsewhere | Order to cash and Procure to pay pages; question 3 passes |
| **H4 Narration** | §4.4 level 2, claim check, cache, sign-off states | Zero unsupported sentences on iDempiere across three runs; level-1 fallback seen in tests |
| **H5 Publishers** | `guide/` first in the Confluence, Azure DevOps and GitHub wiki trees; collapsed footer where the target supports it | The published wiki opens on `guide/index.md` |

H1 doesn't depend on H2–H5 and gives the largest gain by itself. H4 needs H2.

## 7. Tests (written first)

- **Rules:** one fixture page per rule that fails it and one that passes; thresholds read from config.
- **Labels:** `C_ORDER.DOCSTATUS` renders `CO` Completed on the entity page, the transformation spec and the DQ
  register.
- **Merge:** one column list per table across the tree.
- **Patterns:** the TR-453 fixture renders a summary sentence, the 19 booleans counted, and only the non-standard
  steps listed.
- **Ranking:** deterministic on a fixture; a `core` override wins; config tables never reach tier 1.
- **Manual sections:** filled sections are kept in place, unfilled ones produce no visible text, and
  regenerating keeps both.
- **Narration:** a fake provider that returns an uncited sentence, a sentence citing a wrong code, and a correct
  one; only the correct one survives; cache hit on an unchanged bundle.
- **Twin:** RFC 0297's `docs check` still passes; `_model/` is unchanged by the reader layer except
  `ranking.json` and `readability.json`.
- **Reader evals:** run in CI on the Pagila fixture.

## 8. To verify, not assumed

1. The list-value labels read in `recovery::app_model` reach the ledger as facts that `docs-gen` and
   `lakehouse-docs` can query. If they stop at the recovery stage, H1 adds the fact type.
2. Which iDempiere metadata gives usable area names (entity type, menu tree, window) without a hand-made map.
3. Why the business overview picked its 41 "business entities" (the rule in `lakehouse-docs`), so the
   replacement doesn't bring the same mix back.
4. Process detection on a product with no map (Pagila): are the chains useful, or noise to hide behind a
   threshold?
5. Whether Confluence and Azure DevOps wikis render a collapsed footer (`<details>`), or need a separate
   provenance page.

## 9. Not in scope

- Translation (RFC 0292 keeps English only).
- New facts about the source beyond §4.7.
- A documentation website or search engine; publishers stay as they are apart from H5.
- Changes to the twin's schema beyond the two new files.
