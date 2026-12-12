# Devlog 398 — RFC 0298: documentation people can read

**Date:** 2026-12-12
**PRs:** none (direct to main)
**Branch:** main

---

## Summary

RFC 0292–0297 made the data-project documentation complete (Must 20 of 20) but written for machines: iDempiere's
tree was 3,835 pages and 128 MB, `CO` never said "Completed", one table had two pages, and a newcomer's question had
no page that answered it. RFC 0298 (the user's draft, taken as written with its four proposed decisions) adds a
reader layer (`guide/`), applies fifteen readability rules to everything, and measures both. All six phases are
built. On iDempiere: 12,097 readability warnings → 326, 73 MB → 38 MB on disk without the twin (29 MB of text), 0 → 5 of 5 reader questions
answered; on Pagila 566 → 72 and 0 → 5 of 5. ekos-lakehouse's lakehouse-docs half is lakehouse devlog_55.

---

## H0 — `ekos docs check --readability` and reader evals

### What was built
| Component | What |
|---|---|
| `docs-gen/src/readability.rs` | R1–R15 as checks over `(path, text)` pages: a line parser (front matter, headings, paragraphs, lists, tables, fences, manual sections, HTML), one function per rule, findings grouped per page and rule, a score (pages without a finding, %) |
| `[docs.readability]` | thresholds (lead words, repeat N, empty %, guide words, table width/rows, diagram nodes, banner rows, identifier %) and per-rule severity `off`/`warn`/`fail` |
| `docs check --readability [--strict] [--reader-eval FILE]` | works with `--docs` on any tree (no recorded generation needed); writes `_model/readability.json`, which the twin check does not count as a hand edit |
| `evals/docs-reader/{idempiere,pagila}.yaml` | five newcomer questions each, with the page, section and the text the answer must hold |

### Decisions
- Guide pages are held to every rule; the reference to R1, R2, R4, R5, R7, R9, R11 (width), R12, R13 — what §4.6
  says it follows. R11's row limit is guide-only: a reference dictionary is long by nature.
- R5 ignores tables with a `Column`/`#` header (a dictionary lists different things) and shapes with fewer than
  two fixed words (a list of bare names is not a pattern).
- R7 looks at a row's id and rule cells only: a business rule may be *checked by* a `not_null` test.

---

## H1 — the reference, deterministic

### What was built
| Change | Where |
|---|---|
| R9/R13 in the table helpers: a column empty in ≥ 90 % of ≥ 3 rows becomes a sentence naming the few rows that have a value; a column with one value over > 5 rows becomes a line above the table | `docs-gen/src/md.rs`, `lakehouse_docs/md.py` |
| R2: code labels from the application model (`ModelTable.columns.<c>.values`, licence-gated) when no `EnumMeaning` exists; a Codes section; the column table shows `CO` Completed | `estate/passport.rs::coded_values` |
| R4: one source page per table. The estate's data-model page gets a 7-column table (business name, type, key with declared or code reference, required, values with labels, notes: comment, personal-data candidate, default, profile counts); the composer turns lakehouse-docs' `source/tables/<t>.md` into a stub pointing there and sends every link straight to it | `estate.rs::column_section`, `compose.rs::superseded` |
| R5: transformation steps of one shape (19 Y/N flags) become one line; rules of one shape are counted; the STM layer pages count rows by (expression on its own column, type change) and list only the rest; requirements count constraints by kind; the DQ register gets *Rules by pattern*; naming-convention breakers are grouped; data contracts state the form once | lakehouse-docs `steps.py`, `specs.py`, `governance.py`, `models.py`, `pages.py` |
| R7: code-declared value lists are constraints (`CON`), not business rules | `specs.py::_test_rule` |
| §4.5: an unfilled manual section renders nothing — its markers move to the end of the page with the prompt as a comment, an emptied heading goes; a filled one stays in place | `md.rs::settle_manual` (called by `docs_estate::write_files`), `md.py::settle_manual` |
| R1 lead sentences on silver, transformation and routine pages; R8 zero counts dropped (estate home, routine pages); R12: the data-project curated summary draws 30 data-flow sequences (was 33,574) and counts the data stores instead of listing 2,443 | `pages.py`, `specs.py`, `estate.rs`, `lib.rs::render_sequence_diagrams_capped`, `render_architecture_listing` |
| R14/R15: the home starts with "Start here" by reader, the coverage checklist is an appendix, provenance is a collapsed footer | `compose.rs::home_body` |
| Labels for the lakehouse side: `CodeFacts.labels` from the ledger at plan time, written as `meta.labels` on code-list `accepted_values` tests; `lakehouse docs generate` also writes a labels file from the ledger (`--labels`) for pipelines planned before | ekos-lakehouse `bronze`, `silver`, `lakehouse-ext/src/docs.rs` |

### Implementation details worth remembering
- `Test.describe()` is the key DQ ids are built from (`test:<model>:<col>:<describe>`): changing it would renumber
  every rule. Display goes through the new `Test.shown()`/`values_text()`.
- The STM rows of silver read `bronze."ad_alert_id"`, not the literal "pass-through": the shape replaces the row's
  own column name, case-insensitively, before grouping.
- The DQ shape masked `NOT`/`NULL` as identifiers at first (`IS … …`): the mask must take only tokens with an
  underscore.

---

## H2/H3 — ranking, the guide, process pages

### What was built
`docs-gen/src/estate/guide.rs` (pure, inside the estate so it reads the same `Model`), reached through
`docs_estate::build_with(config, cwd, Some(&reader))`. The reader input comes from the included generator's twin
(`docs_project::reader_input`): bronze datasets map to source tables by their page, silver datasets by their
inputs, gold datasets give each mart's description, grain and source tables.

| Page | Content |
|---|---|
| `guide/index.md` | by reader: analyst, engineer, steward, architect |
| `guide/entities/<t>.md` | tier 1: what it is (grain, splitting column), lifecycle (labels in product order, side exits), key fields grouped (≤ 14 rows; flags counted), relationships in sentences, in the lakehouse, watch out (personal data, a flag *named* like personal data, application-required but nullable, conflicts), for engineers (collapsed), notes |
| `guide/areas/<a>.md` | core entities and a diagram of ≤ 9 nodes; product area names for iDempiere's prefixes |
| `guide/processes/<p>.md` | iDempiere's four known flows; elsewhere chains of event tables (lifecycle, else an event date) by their references |
| `guide/questions.md`, `guide/attention.md` | marts by question; conflicts by what they touch, personal data, sign-offs, sections waiting (counted after the tree is written) |
| `source/scope.md` | why each table is core; what the lakehouse does not load (views, partitions, out of scope, not planned) |
| `_model/ranking.json`, `<page>.facts.json` | the ranking; the fact ids each block used |

Profile `data-project@2`: placement for `guide/**` and `scope.md`, artifact `GUIDE` (Must), section *Guide* first.
`[docs.reader] core` / `core-size`. The composer understands `@<generator>/<path>` (another generator's page) and
`@/<path>` (a composed path) in links.

### Decisions
- The guide is generated by the estate generator (so its links to estate pages rebase like any other) and lives
  in `guide/` by placement — the reference directories keep their names (decision 1 of the RFC).
- Tables no scope review classed (`unclassified`) are ranked like business tables: the RFC's zero list is config,
  translation, log, transient; a project without a review would otherwise have no guide.
- A partition's references count for its parent (matched by name against the partitioned tables, since the
  catalog records both kinds but not the parent): Pagila's `payment → rental` is declared on the partitions only.

---

## H4 — narration

`docs-gen/src/narrate.rs` (pure): a `Bundle` is one block's facts (`F1…`) and its template text; `check` splits the
answer into sentences and removes a sentence that cites nothing, cites an id the bundle lacks, or names a
backticked token, an upper-case code or identifier, or a number that its cited facts do not hold; nothing left →
the template text. Blocks sit in `<!-- ekos:narrated key facts status -->` markers in every run (`template`,
`drafted`, `reviewed`, `stale`): `keep_reviewed` keeps a person's reviewed block while the facts hash is the same
and marks it stale when it changes. `commands/docs_narrate.rs` makes the calls on a thread with its own runtime
(so a sync command inside the async CLI can call), caches by bundle hash and model under
`<state>/docs/narration/`, and is reached by `docs generate --layout data-project --narrate [--allow-metered]`
(a model that is not local needs the flag — `migrate_logic::model_call_allowed`).

**Live run (iDempiere, local llama3 through Ollama, no billed call):** 40 blocks, 40 model calls; 39 kept
narrated text, 1 kept the template text, 53 sentences removed by the check (the model's "Here is a short
paragraph…" preambles, sentences citing nothing, a sentence naming an identifier its facts did not hold). Reading
the kept text against the fact lists found no unsupported sentence. Runs 2 and 3 were answered by EKOS's LLM
response cache (`llm-cache/`, keyed by the prompt), not by the model again — identical by construction, so
"three runs" here measures one model pass. The scratch home that ran it had its own `ekos.toml` copy with
`[llm] provider = "ollama"`; the project's own file was not touched.

Sign-off is the marker's `status="reviewed"`, a file-level decision like the manual sections, not an RFC 0213
review subject: a paragraph is not a subject a team signs as a whole.

---

## H5 — publishers

`wiki_common.load_tree` gives `guide/index.md` the lowest order, so every wiki lists it first; Confluence turns
`<details><summary>…</summary>` into its expand macro. GitHub and Azure DevOps wikis render `<details>` themselves
(their documented Markdown); not checked against a live Azure DevOps wiki.

---

## Knowledge Captured
- **§8 answers.** (1) The code labels are in the ledger as `ModelTable.columns.<Col>.values` (`CO: Completed`…) but
  reached no page: the estate read codes only from `EnumMeaning`, which needs `[semantics]`; lakehouse-docs never
  had them. (2) iDempiere's usable area names come from a small prefix map; the application dictionary's entity
  types were not needed. (3) The old business overview's 41 "entities" were every in-scope table sorted by name —
  the ranking replaces that. (4) On Pagila the detected flow is `rental → payment` (inventory, customer and staff
  named per step) — useful, not noise. (5) Confluence needs the expand macro; GitHub renders `<details>`.
- `table_key` keeps the schema (`PUBLIC.RENTAL`) while the estate keys tables by name: a source table from another
  generator must be keyed by its last segment.
- An iDempiere "business name" is sometimes the column's own name (`A_Asset_Transfer_ID`): treat a name with an
  underscore and no space as none.
- Narration answers pass through two caches: `<state>/docs/narration/` (by bundle hash and model) and the LLM
  router's response cache (by prompt). Moving the first away does not make the model answer again.
- SonarCloud flags blocking `std::fs` calls inside an `async` block (rust:S7493) as a bug, even on a thread with
  its own runtime: use `tokio::fs` there.
- `du -sh` counts 4 KB blocks: 3,890 small files make 38 MB on disk for 29 MB of text.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0298-human-readable-documentation.md` | the RFC, accepted |
| `ekos/crates/docs-gen/src/readability.rs` | R1–R15, reader eval |
| `ekos/crates/docs-gen/src/md.rs` | tables for people, `settle_manual` |
| `ekos/crates/docs-gen/src/narrate.rs` | bundles, claim check, markers |
| `ekos/crates/docs-gen/src/estate/guide.rs` | ranking, guide pages, processes, scope |
| `ekos/crates/docs-gen/src/estate.rs`, `estate/passport.rs` | merged column table, labels from the application model, routine leads |
| `ekos/crates/docs-gen/src/compose.rs` | superseded source pages, `@generator/` links, reader-first home |
| `ekos/crates/docs-gen/src/lib.rs` | capped sequence diagrams, data stores counted |
| `ekos/crates/docs-gen/profiles/data-project.yaml` | version 2, guide |
| `ekos/crates/cli/src/commands/docs_check.rs`, `docs_project.rs`, `docs_narrate.rs`, `docs_twin.rs`, `docs_estate.rs`, `app.rs` | flags, reader input, narration, ranking in the twin |
| `ekos/crates/compiler-core/src/config.rs` | `[docs.readability]`, `[docs.reader]` |
| `evals/docs-reader/*.yaml` | reader evals |
