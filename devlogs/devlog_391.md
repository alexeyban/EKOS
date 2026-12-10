# Devlog 391 — One documentation tree for a data project (RFC 0292–0297, P1)

**Date:** 2026-12-10
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Six RFCs proposed on 2026-12-08 as 0281–0286 (a documentation profile for data projects, plus five child RFCs) are
now in the repository as **0292–0297**. The old numbers already belonged to the ETL-verify series. Phase 1 of the
umbrella, RFC 0292, is built on the EKOS side.
`ekos docs generate --layout data-project` composes the estate, the curated architecture's summary pages and any
`--include`d tree (lakehouse-docs) into one tree. The tree is mapped onto ~60 standard artifacts by a profile, every
page carries the RFC's front matter, and `coverage.md` says what exists, what is partial and what is missing. On
iDempiere: 1,128 pages in 80 s, no broken link among 18,640, and a rerun writes nothing. Two old curated-layout
defects surfaced and were fixed: `render_sequence_diagrams` took 363 s on iDempiere (now 0.2 s), and curated pages
differed between two runs on one ledger.

---

## RFC 0292 P1 — the profile and the composer

### Problem / motivation

An architect taking over a data project expects one documentation set. EKOS wrote three separate ones: the estate
(`--layout estate`), lakehouse-docs (a Python tool in ekos-lakehouse) and the curated code architecture. None of
them said which standard deliverables were missing.

### What was built

| Component | What |
|---|---|
| `docs-gen/profiles/data-project.yaml` | The profile as data: placement rules per generator, 8 sections, 60 artifacts (20 Must) with id, priority, owner role, purpose, `fill` (generator / pending RFC / manual / composer), `covers`, `requires`, `review_subject` |
| `docs-gen/src/profile.rs` | Parse + check (unique ids and paths, one way to fill, known generators and composers, `deny_unknown_fields`), `place`, `claim`, `Level` |
| `docs-gen/src/compose.rs` | Pure composition: place → decide states → apply level → link moves → render placed pages, stubs, glossary, coverage, home |
| `cli/src/commands/docs_project.rs` | Reads the estate (in process), the curated summary (when the ledger holds code) and `--include` trees; writes with RFC 0208's file rules keyed on `ekos_docs_profile:`; records `<state>/docs/data-project.json` with the coverage |
| `docs_estate.rs` | Split into `build` (returns pages, provenance, licences, sign-offs, whether the ledger holds code) and `write_files(out, files, marker)` |
| `compiler-core` `[docs] owners` | Owner per artifact id or role |
| `cli/tests/docs_project_e2e.rs` | TPC-DS workspace through the binary: one tree, byte-identical rerun, record; an included tree with an unclaimed page that later goes; hand-written page kept; flag checks |

### Implementation details worth remembering

- **States.** A generator artifact is *generated*, or *partial* when the profile names what it lacks. It is
  *not applicable* when a required generator is absent, unless it has `fallback: manual`, which makes it a stub.
  A *pending* artifact (its builder is in a child RFC) is *partial* while a covered page stands in for it, else
  *missing*. A valid sign-off of `review_subject` makes a generated artifact *approved*; a stale one makes it
  *partial*, with the counts as the reason.
- **Stand-in page** for a pending artifact: the first `covers` pattern, then the shallowest page, `index.md`
  first. The first attempt took the alphabetically first page, so the physical model pointed at `a_asset.md`.
- **Level `auto`:** Must, plus anything generated, partial or approved. An artifact left out keeps its reason
  ("not built yet (RFC 0293)", "nothing to show: estate wrote no source/talend/index.md"); only a manual one
  says "available with --profile should".
- **Links.** `moves: (generator, original path) → Option<final path>`. Every relative link is resolved in the
  generator's own coordinates and written as `../`×depth + target, the estate's style. `None` (not rendered at
  this level) and a `.md` target that nobody produced both become plain text.
- **`last_updated`** is the committed manifest's `committed_at`, never the wall clock. `ledger_commit` is the
  first 12 hex digits of SHA-256 over the committed-manifest file, which changes with every commit and only then.
  A `version` is `<profile version>.<FNV-1a of the body, 6 hex>`.
- **The coverage JSON stays out of the tree** until RFC 0297 lets the user choose where the twin goes, so a
  publisher never uploads it.

### Decisions

- **Default level `auto`**, as the RFC proposed.
- **The composer takes other trees as input instead of running them.** Public EKOS never runs lakehouse-docs.
  The lakehouse step will stage its tree and pass `--include lakehouse-docs=<dir>`. The RFC had described step 2
  as already running lakehouse-docs; it runs only the estate (corrected in the RFC's architecture review).
- **No path map in the estate builder.** Moving all estate pages under one prefix keeps relative links right,
  and no estate page links to its own home or glossary index. So the profile's placement does the moving, and
  the composer's rebase handles the merged pages. `--layout estate` output is unchanged.
- **Curated: summary pages only.** On iDempiere the curated layout writes 38,966 per-symbol pages. They are no
  use to a data architect, and their loop filters every relationship per object. `curated_summary_pages` returns
  README/Architecture/API/SequenceDiagrams and their SVGs in memory. The composer turns their links to entity
  pages into text.

---

## Curated layout: two old defects

### `render_sequence_diagrams` was quadratic

For every transformation origin it rescanned all nodes and all relationships. iDempiere has many origins and
millions of relationships: 363 s of a 384 s composition. Nodes and `FeedsInto` edges are now grouped by origin
in one pass each, keeping input order and the sorted origin order. The output is unchanged and takes 186 ms.

### Two runs on one ledger wrote different pages

`render_api` sorts symbols by name and leaves ties (overloads such as `save`) in input order. The store's
`all_objects()` order is not stable between runs. Both the curated layout and the composer now sort objects and
relationships by id first (`docs::sorted_by_id`), so the second and third runs write nothing.

---

## Knowledge Captured

- **`all_objects()` / `all_relationships()` order is not stable between runs** on the fact engine. Any renderer
  that breaks ties by input order is nondeterministic. Sort by id before rendering, or use a total order in the
  renderer.
- **Time a slow docs run from the run log, not with a profiler.** `ptrace_scope = 1` blocks attaching gdb and
  `perf_event_paranoid = 4` blocks perf on this machine. The `docs` stage lines (`estate built`,
  `curated: <renderer>`, `composed`) with `ms` found the slow renderer in one run.
- **`rm -rf` in a Bash call is refused here.** Write each run to a new scratch directory instead.
- The lakehouse-docs generator needs Python ≥ 3.11 (`tomllib`); the system `python3` is 3.10. Run it with
  `uv run --python 3.12 --with pyyaml --with sqlglot`.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0292`–`0297-*.md` | The six RFCs, renumbered, accepted; 0292 gains its architecture review and P1 status |
| `ekos/crates/docs-gen/profiles/data-project.yaml` | New: the profile |
| `ekos/crates/docs-gen/src/profile.rs`, `compose.rs` | New: profile types and checks; the composer (+ tests) |
| `ekos/crates/docs-gen/src/lib.rs` | Modules; `render_sequence_diagrams` grouped by origin |
| `ekos/crates/docs-gen/Cargo.toml` | `serde`, `serde_yaml` |
| `ekos/crates/cli/src/commands/docs_project.rs` | New: `--layout data-project` |
| `ekos/crates/cli/src/commands/docs_estate.rs` | `build` / `EstateRun`, `write_files` with a marker |
| `ekos/crates/cli/src/commands/docs.rs` | `Layout::DataProject`, `curated_summary_pages`, `sorted_by_id`, per-renderer run-log timings |
| `ekos/crates/cli/src/app.rs` | `--profile`, `--include`, dispatch |
| `ekos/crates/compiler-core/src/config.rs` | `[docs] owners` |
| `ekos/crates/cli/tests/docs_project_e2e.rs` | New: end to end through the binary |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | The new layout |
