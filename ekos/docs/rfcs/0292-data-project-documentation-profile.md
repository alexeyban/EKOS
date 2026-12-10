# RFC 0292: Data-project documentation profile (umbrella)

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0281, renumbered — 0281–0286 were taken by the ETL-verify series)
**Builds on:** RFC 0214 / 0254 (source-estate docs), RFC 0208 (lakehouse-docs and publishers), RFC 0230 (lakehouse
step 2), RFC 0037 / 0090 (curated and solution-architect layouts), RFC 0213 (review and sign-off).
**Children:** RFC 0293 (data modeling), 0294 (processing and requirements), 0295 (architecture and operations),
0296 (governance, quality and decisions), 0297 (machine-readable twin and `docs check`).
**Code:** EKOS `docs-gen`, `cli`. ekos-lakehouse `tools/lakehouse-docs`, `lakehouse-ext::docs`.

## Problem

A data architect or solution architect taking over a data project expects one documentation set that answers six
questions: what we have, how it works, what happens to the data, where it goes, why it is built this way, and how
we operate it. The usual reference combines DAMA-DMBOK, C4, ER modeling, ISO/IEC 11179, OpenLineage and ADRs, and
ranks about 40 deliverables as Must, Should or Enterprise.

EKOS already generates much of the content, but as three separate sets:

| Generator | Covers |
|---|---|
| `ekos docs generate --layout estate` (RFC 0214/0254), written to `docs/estate` | the source: areas, table passports, ER per area, glossary, lifecycles, logic, schema history, findings |
| `lakehouse_docs generate` (RFC 0208), written to `pipeline/docs` | business, architecture, source, target, lineage, quality, governance, operations |
| `--layout curated` / `solution-architect` | application code: context, decomposition, API, sequences, risks |

There is no single tree for a reader. Nothing says which standard deliverables exist, which are missing and which
need a person.

This RFC defines the frame: the profile, the tree, page metadata, composition and the coverage page. The child
RFCs add the missing content.

## Decisions taken

- **Keep the current directories.** `business/`, `architecture/`, `source/`, `target/`, `lineage/`, `quality/`,
  `governance/` and `operations/` stay as they are. The standard is reached by mapping its artifacts onto these
  directories, not by renaming them.
- **English only.** No page-text localisation.
- **Requirements** (RFC 0294): ids come from the user or from documentation in the ledger. By default the
  requirements page describes the constraints that already exist.
- **Twin publishing** (RFC 0297): the user chooses where it goes.

## Design

### 1. Profile manifest

The profile is a versioned YAML compiled into `docs-gen` (`profiles/data-project.yaml`). Every standard artifact
gets one entry:

```yaml
- id: DM-SRC-LOG
  title: Source logical data model
  priority: must            # must | should | enterprise
  owner_role: Data Architect
  path: source/logical-model.md
  fill: { generator: estate, builder: logical_model }   # RFC that provides the builder
```

The profile is the only place that maps the standard onto the tree. A future `arc42` or company-specific profile
can remap the same builders to other paths.

### 2. One tree, existing directories

The composer writes one root. The lakehouse-docs top-level sections stay. The estate set moves under `source/`:

| Today | In the combined tree |
|---|---|
| `docs/estate/data-model/**` | `source/data-model/**` |
| `docs/estate/logic/**`, `lifecycles/`, `history/`, `findings/`, `talend/` | `source/logic/**`, `source/lifecycles/`, `source/history/`, `source/findings/`, `source/talend/` |
| `docs/estate/glossary/**` | merged into `business/glossary.md` (one glossary, both sources) |
| estate home and lakehouse home | one `index.md`: at-a-glance numbers from both, provenance of both |
| curated architecture (when the ledger holds application code) | `architecture/application/` |

New pages from the child RFCs go into the existing section they belong to. ADRs become
`architecture/decisions/ADR-nnn-*.md` (RFC 0296). The only new root page is `coverage.md`.

Without the lakehouse extension (estate only), the composer writes the same tree. Target-side slots are listed as
*not applicable* on the coverage page.

### 3. Page metadata

The RFC 0208 front matter is extended. The publishers ignore keys they do not know.

```yaml
doc_id: DM-SRC-LOG
purpose: Entities, attributes, relationships and cardinality of the source, independent of the engine.
owner: Data Architect            # ekos.toml [docs.owners] or lakehouse-docs.toml, else the profile owner_role
status: generated                # generated | partial | manual | approved
version: 1.3f9a2c                # profile version + content hash
last_updated: 2026-12-08T09:00Z  # ledger commit time, not the wall clock
ledger_commit: 9f3c…
related_components: [bronze.c_order, silver.c_order]
related_requirements: [REQ-004, CON-112]
```

`approved` requires a valid RFC 0213 sign-off for the page's review subject. A stale sign-off shows `partial`
with the reason. lakehouse-docs' `Generated: <today>` line is replaced by `last_updated`, so a rerun on the same
ledger is byte-identical.

### 4. Composition

1. Build the estate pages (in process).
2. Run lakehouse-docs into staging, when the extension is present (as step 2 does today).
3. Build the curated architecture pages, when the ledger holds code.
4. Run the child RFCs' builders.
5. Place every page by the profile and add front matter. A page no slot claims goes to `architecture/other/` and
   is counted. Nothing is dropped silently.
6. Build `coverage.md` last.

The command is `ekos docs generate --layout data-project [--profile …]`. The ekos-lakehouse step 2 calls the same
layout.

### 5. Coverage page

`coverage.md` lists every artifact of the profile: id, title, priority, state (*generated*, *partial*, *manual*,
*not applicable*, *missing*, *not requested*), page link and what is missing. It starts with one headline line,
for example: *Must: 15 of 17 generated, 2 partial*. The data is also written to `coverage.json` (RFC 0297) for
the console and CI.

### 6. Profile level

The level selects which artifacts are rendered as pages and counted on the coverage page.

| Level | Contains | Typical reader |
|---|---|---|
| `must` | ~17 artifacts: overview, glossary, source inventory, source and target logical/physical models, data dictionary, data flow, component architecture, STM, transformation specs, lineage, DQ rules, security, NFR, ADRs | migration review, hand-over to a new team |
| `should` | `must` plus ~12: process and lifecycle, integration patterns, pipeline catalog, infrastructure and deployment, ownership matrix, monitoring, SLA/SLO, backup and recovery, runbooks, capacity | a platform in production |
| `enterprise` | `should` plus MDM, metadata management, governance framework, privacy impact, compliance mapping, DR architecture, roadmap, maturity assessment | regulated or multi-domain organisations |

Three options for the default:

- **`must`.** The set stays short and mostly generated. Should items appear only as *not requested* lines on the
  coverage page.
- **`should`.** More complete, but EKOS can fill only part of the Should items from evidence. Owners, RTO/RPO
  and alert routes are manual. The set gains pages that are mostly empty manual sections.
- **`auto` (recommended).** Every `must` artifact, plus every `should` or `enterprise` artifact the builders
  fill at least partly from evidence. A purely manual artifact above `must` is not rendered: it is listed on the
  coverage page as *available with `--profile should`*. The set holds as much as EKOS knows, and the only empty
  pages are the Must ones a reviewer has to see.

**Decided (2026-12-10): `auto`**, as proposed. `--profile must|should|enterprise` selects a fixed level.

## Architecture review (2026-12-10)

Checked against the code before P1:

1. **Step 2 today runs only the estate layout.** `lakehouse docs generate` (ekos-lakehouse
   `lakehouse-ext/src/docs.rs`) calls `ekos docs generate --layout estate`'s function and writes
   `docs/estate`; lakehouse-docs is a separate Python tool run on a pipeline repository, and only its
   publishers are compiled into the binary. §4 step 2 is therefore new work on the lakehouse side, not a
   reuse.
2. **Public EKOS never runs the extension's generator.** The composer takes other generators' trees as
   staged input: `ekos docs generate --layout data-project --include <generator>=<dir>` (repeatable).
   The lakehouse step runs lakehouse-docs into a staging directory and passes it as
   `--include lakehouse-docs=<dir>`. The profile places an included page by `(generator, path)`; a page
   no slot claims goes to `architecture/other/` (§4.5). Nothing in public EKOS names the lakehouse.
3. **Links follow their pages.** Every generator writes relative links. The composer knows where each
   original page went (`(generator, path)` → final path), so it rewrites every relative link to its
   target's new place, and a link to a page this level does not render becomes its text. The estate
   builder is unchanged (`--layout estate` keeps its paths and bytes); the profile's `placement` rules
   move it under `source/`, its home to `source/overview.md`, and merge its glossary index and the
   lakehouse home and glossary into the composed pages.
4. **One deletion marker.** Both generators already write `ekos_generated: true`; the composer adds
   `ekos_docs_profile: <profile>@<version>` and deletes only pages carrying it, with RFC 0208's file rules
   (manual sections kept, unchanged files not rewritten, hand pages never touched).
5. **`last_updated` and `ledger_commit` come from the committed manifest** (`committed_at`, `git_head`) —
   the same values the estate home shows — so a rerun on the same ledger is byte-identical. A run with no
   committed manifest writes `unknown`, never the wall clock.
6. **`approved`** reads the RFC 0213 review state already loaded for the estate; each profile entry names
   its review subject (`review_subject:`), and an entry without one can never be `approved`.
7. **The profile is data.** `profiles/data-project.yaml` is `include_str!`'d and parsed with
   `serde_yaml` (already a workspace dependency); a test parses it, checks ids are unique, paths are
   unique, and every `fill.builder` names a builder that exists or is listed as pending a child RFC (so
   P1 shows those slots as *missing*, not as errors).

8. **`coverage.json` waits for the twin's publishing choice.** Until RFC 0297 lets the user choose where
   `_model/` goes, the coverage data is written only to the state directory
   (`<state>/docs/data-project.json`, beside the estate's RFC 0218 record), so nothing machine-readable
   enters the docs tree a publisher uploads.
9. **Curated architecture** is composed when the ledger holds application code (a `Custom` kind ending in
   `Module` or `Symbol`, or `Crate`); it is rendered into a temporary directory and placed under
   `architecture/application/`.

## Phases

| Phase | Content | Done when |
|---|---|---|
| P1 | manifest, composer, combined tree, front matter, merged home and glossary, coverage page | iDempiere and Pagila render as one tree; every existing page has a slot; the three publishers publish it unchanged; a rerun is byte-identical |
| P1 | **done 2026-12-10** — EKOS devlog_391 (`fa7b644d`, `b5c9bbe9`: the composer also clears the standalone estate's pages); ekos-lakehouse devlog_48 (`1420c76`: step 2 stages lakehouse-docs and composes; pipeline commit date instead of the run date; the three publishers take the tree unchanged) | |
| P2+ | the child RFCs, in the order 0293 → 0294 → 0296 → 0295 → 0297 | see each RFC |

## Testing

Golden files for the combined tree on the Pagila fixture and the estate fixture. A slot-coverage test: every page
both generators produce is claimed by the profile or reported. Determinism: two runs, identical bytes.
