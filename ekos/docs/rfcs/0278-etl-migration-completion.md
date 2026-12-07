# RFC 0278 — Talend / Pentaho → dbt with proof: umbrella, numbers, corpus harness

**Status:** Accepted (2026-12-06)
**Plan:** `docs/plans/talend-pentaho-completion-plan.md` (2026-12-06), Phases 0–5, slices S1–S12
**Related:** RFC 0200–0207 (Pentaho → dbt), 0213 (review and sign-off), 0262–0268 (Talend), 0266 (engine-neutral IR)

## Problem

EKOS Lakehouse translates Talend projects and Pentaho packages into dbt. On 6 December 2026 a one-off harness ran
it over 25 public projects it had never seen. The translator was safe — no panic, no model that does not parse as
Trino — but incomplete:

| Measure (6 Dec 2026, new corpus) | Talend | Pentaho |
|---|---|---|
| projects | 12 (+ the Packt Cookbook re-laid by hand, see D4) | 13 |
| translated (`exact` + `rewritten`) | 1 971 of 3 407 data components (58%) | 2 495 of 5 920 root-cause-relevant steps (42%, PostgreSQL mode) |
| generated packages passing `dbt parse` | 86 of 90 | 9 of 13 |
| proof by execution | fixture B only (three tables, Windows VM) | none |

The harness was examples in two crates (both named `corpus`, so one binary overwrote the other in `target/`), three
Python scripts and a shell loop. Nothing kept the numbers, so nothing could tell whether a later change made them
worse. This RFC turns the plan into numbered RFCs and builds the measuring instrument every later slice is held to.

## Definition of done (per job, from the plan)

A job is finished when it is (1) read completely, (2) translated or answered, (3) builds (`dbt parse`, `compile`,
`build` on Trino + Iceberg, no model disabled by a gate), (4) proven equal by execution on a first and a second
run, (5) guarded by reconciliation tests shipped as dbt tests, (6) documented in an evidence pack and signed off
(RFC 0213). The plan's text is binding; this RFC does not restate it.

## Owner's decisions (2026-12-06)

| Question | Decision |
|---|---|
| Phase 2 targets (TPC-DI ≥ 80%, oVirt ≥ 70%, MARLO-BI ≥ 40%) | confirmed |
| Where the verifier, data generator and evidence pack live | the lakehouse extension (`alexeyban/ekos-lakehouse`), like the translators |
| Depend on a headless Talend build | yes; customer-built jobs stay an accepted input |
| Brand of the evidence pack | EKOS brand and version stamp now; white-label later, so the brand is one setting, not text spread through templates |
| First customer estate | none yet: the pilot is the three public projects |

## Numbers reserved

Each RFC is written just before its slice, as RFC 0262 did for Talend. EKOS RFCs live in `ekos/docs/rfcs` even when
the code is in the lakehouse (RFC 0266–0268 did the same).

| Slice | RFC | Subject | Repos |
|---|---|---|---|
| S1 | **0278** (this) | umbrella + Phase 0 corpus harness | lakehouse, EKOS |
| S2 | amendments to 0264, 0268, 0204 | Phase 1 defects D1–D5 (D5 below), the Pentaho «no input» message | both |
| S3 | 0279 | C1 file inputs as lakehouse sources (Pentaho) | lakehouse |
| S4 | 0280 | C2 any database engine as a source | lakehouse (+ EKOS dialect plugins) |
| S5 | 0281 | `etl-verify`, test-data generator, mutation check (Phase 3.1, 3.4, 3.5) | lakehouse |
| S6 | 0282 | Pentaho runner in Docker, `lakehouse pentaho verify` (3.2, 3.6) | lakehouse |
| S7 | 0283 | Talend coverage: generic JDBC, routines, multi-statement SQL (C3–C5) | both |
| S8 | 0284 | Talend Linux runner, headless build (3.3) | lakehouse |
| S9 | 0285 | orchestration → dbt vars + Dagster (C6) | lakehouse |
| S10 | 0286 | semi-structured transforms + Pentaho expression tail (C7, C8) | lakehouse |
| S11 | 0287 | `VerificationRun` facts + evidence pack (3.7, Phase 4) | both |
| S12 | 0288 | `lakehouse migrate run`, MCP tools, pilot packs (Phase 5) | both |

S3, S4 and S5 may run in parallel once S2 is done; S6 and S8 need S5.

## Principles (binding on every RFC above)

1. **Deterministic.** Reading, translation, checks, verification and the evidence pack make no model calls. A model
   only drafts a gap's replacement (`llm-drafted`), always marked, never shipped without a person's approval.
2. **No coverage claim without a real fixture.** A component or step type is supported only when a real
   third-party project containing it translates and, from S5 on, verifies by execution.
3. **Corpora are fetched by commit, never vendored.** Committed files hold counts and hashes only. A project
   without a licence file is never quoted in public material (counts and table names only, as RFC 0262 E).
4. **Gates never relax to pass.** A wrong model is disabled with its reason and a question.
5. **Numbers do not regress silently.** The Pentaho golden manifests (bench-gold, samples, AdventureWorks) and the
   scoreboard below are rerun at the end of every slice; a change that moves a number explains it in the devlog.

## Phase 0 — the corpus harness (this slice)

### 1. `tools/corpus-eval` (lakehouse)

A workspace member: library + binary `corpus-eval`, so `cargo test --workspace` builds it and its tests run. It
replaces the two examples and the Python scripts:

| Subcommand | Replaces | Does |
|---|---|---|
| `corpus-eval talend <corpus-dir> --out <dir>` | `talend-corpus.rs` | every directory holding `talend.project` → read, synthetic plan, translate, write the dbt files and `_report.json`, one record per project |
| `corpus-eval pentaho <corpus-dir> --out <dir> [--pg-mode]` | `pentaho-corpus.rs`, `to_pg.py` | every project → `read_package`, synthetic plan, translate. `--pg-mode` sets every `<connection>`'s database type to PostgreSQL **in memory** (the files are never copied or changed), so the result says what the translator does once C2 has a source for every engine |
| `corpus-eval rootcause <out-dir>` | `rootcause.py` | splits Pentaho gaps into root causes and cascades (below) |
| `corpus-eval dbt-parse <out-dir>` | `dbt_check.py` | each generated package → a project with the lakehouse's own skeleton → `dbt parse` (below) |
| `corpus-eval scoreboard <corpus-dir> --out <dir>` | `run-all.sh` | all of the above, then writes `scoreboard.json` |
| `corpus-eval compare <old.json> <new.json>` | — | the no-regression check (below) |

The translation runs on a 64 MiB-stack thread under `catch_unwind`, as the harness did; a panic is recorded with
its message, not fatal to the run.

### 2. The corpus: `tools/corpus-eval/corpus.toml` and `scripts/corpus-fetch.sh`

One entry per project:

```toml
[[project]]
name    = "ovirt-dwh"
repo    = "oVirt/ovirt-dwh"
commit  = "<40 hex>"          # the harness's short hashes, resolved once in this slice
engine  = "talend"            # talend | pentaho
role    = "corpus"            # corpus | fixture (Talend fixtures B–E) | golden
licence = "Apache-2.0"        # what the licence file at that commit says, or "none"
```

`scripts/corpus-fetch.sh <dir>` clones each entry with `git init` + `fetch --depth 1 <commit>` (as
`talend-fixtures.sh` does — a short hash cannot be fetched that way, hence full hashes) into
`<dir>/<engine>/<name>`. A test fails an entry whose `commit` is not 40 hex digits or whose `licence` is empty.

Corpus: the 12 Talend and 13 Pentaho projects of the 6 Dec run plus Talend fixtures B–E (`role = "fixture"`).
Until D4 is fixed (S2), the fetch script also re-lays the Packt Cookbook under `process/` into
`<dir>/talend-relaid/packt-cookbook`, as the harness did; S2 deletes that step, and the Cookbook must then read 79
jobs from its original layout.

EKOS side: `scripts/talend-fixtures.sh --corpus <corpus.toml>` fetches the toml's Talend `corpus` entries into
`.local/talend-corpus/` (git-ignored), and `scripts/talend-census.py --corpus` writes
`evals/talend/corpus-census.json` — counts only, computed with Python's XML parser independently of the Rust reader,
as the fixture census is. Besides the fixture census's counts it holds `job_items_anywhere`: job items found by their
root element (`ProcessType`) wherever they lie, and the distinct jobs among them. That is D4's oracle: the Packt
Cookbook has 0 jobs under `process/` and 79 by root element.

### 3. `tools/corpus-eval/scoreboard.json` (committed)

Counts only, keys sorted, no timings and no absolute paths, so an unchanged translator gives a byte-identical file.
Per project:

| Field | Meaning |
|---|---|
| `jobs`, `components` | Talend: latest-version jobs and their components; Pentaho: transformations + jobs and their steps |
| `not_read`, `diagnostics` | what the reader counted and did not read, by code |
| `fidelity` | `exact` / `rewritten` / `gap` counts over data components (Talend) or steps (Pentaho) |
| `translated` | `exact + rewritten` |
| `root_cause` (Pentaho) | gaps whose reason is not a cascade (below), and `root_cause_types` / `root_cause_reasons` (top 15, reasons with back-quoted names folded to `` `…` ``) |
| `models` | per layer and per rule: total and enabled |
| `dbt_parse` | `pass` / `fail` / `skipped` (no `dbt` on PATH) and the first error line |
| `gate_hits` | disabled models whose reason is a gate (Trino parse, anti-invention, Java text left, scope) |
| `panic` | the message, or absent |

Totals per engine and mode head the file: Talend translated / components over role `corpus`; Pentaho
`translated / (translated + root_cause)` in PostgreSQL mode; `dbt_parse` passes / packages per engine.

**Cascade rule** (from `rootcause.py`, unchanged so the 6 Dec numbers reproduce): a Pentaho gap is a cascade when its
reason, after the step-name prefix, consists only of «input `X` is not translated» clauses, or contains «depends on»,
or starts with «the step only receives rows», or the gap text starts with «input». Everything else is a root cause.

### 4. The `dbt parse` gate

`corpus_eval::dbt::assemble(plan, translation) -> Files` builds the project a real run would deploy: the dbt part
of `lakehouse generate` for the synthetic plan (`ekos_lakehouse_silver::files`: `dbt_project.yml`, profile, the
schema macro, the generic tests, the silver models and their sources), then the translation's files. Nothing stands
in for a missing model, group or macro. `corpus_eval::dbt::parse(dir)` runs `dbt parse --no-partial-parse` with the
lakehouse's own Trino profile, which parsing never connects through; anonymous usage statistics are switched off.
dbt is `EKOS_DBT` (a dbt with dbt-trino, e.g. a venv under `.local/`), else `dbt` on PATH when it has the Trino
adapter.

`tools/corpus-eval/tests/dbt_parse.rs` assembles and parses: the in-repo `bench-gold` package always, Talend
fixtures B–E when `EKOS_TALEND_FIXTURE_*` are set, and every corpus project when `EKOS_CORPUS_DIR` is set. It is
skipped, saying so, when there is no dbt with the Trino adapter. On the corpus, the packages that fail today are
listed in `tools/corpus-eval/known-dbt-parse-failures.txt`: a ratchet, not an allowance — the test fails on an
unlisted failure **and** on a listed package that parses (it must leave the list) or no longer exists. S2 empties
the list.

The harness's stubs could mask a failure (a missing ref became `select 1`) or cause one. Any project whose result
differs between the stub check and the real skeleton is listed in the devlog with the reason.

### 5. `corpus-eval compare old.json new.json`

Exit 1 when any project present in `old`:
- is missing from `new`, or gains a `panic`;
- reads fewer jobs or components;
- has fewer `translated`, or fewer enabled models in any layer;
- goes from `dbt_parse = pass` to `fail`.

Improvements and changes that are neither are printed, not failures. Each later slice ends with a scoreboard rerun,
`compare` against the committed file, and the new file committed with the code.

## Done when

From a clean clone: `scripts/corpus-fetch.sh` + `corpus-eval scoreboard` reproduce the 6 Dec numbers — Talend
1 971 / 3 407; Pentaho 2 495 / 5 920; `dbt parse` 86 / 90 and 9 / 13 — or each difference is caused by the stub vs
real skeleton and explained; `compare` of the file against itself passes and against a planted regression fails;
the gate test and the Pentaho golden manifests pass; clippy and fmt clean in both repos.

## Result (2026-12-06)

Reproduced from a clean fetch (`scoreboard.json` in ekos-lakehouse, devlog_32 there, EKOS devlog_375):

| Number | 6 Dec harness | `corpus-eval` |
|---|---|---|
| Talend translated / components (corpus role) | 1 971 / 3 407 | **1 971 / 3 407** |
| Pentaho translated / (translated + root causes), PostgreSQL mode | 2 495 / 5 920 | **2 495 / 5 920** |
| Talend packages passing `dbt parse` | 86 / 90 | **95 / 99** — the same four fail |
| Pentaho packages passing `dbt parse` (PostgreSQL mode) | 9 / 13 | **7 / 13** |

Every difference has a cause:
- **Talend 90 → 99 packages.** The harness wrote each package to `<corpus>/<project label>`; 8 AODN and EEA
  projects share a label with another and were overwritten, and `ex-talend-utbm` produces no model. Packages are
  now keyed by path.
- **Pentaho 9 → 7.** The harness's stub `_groups.yml` defined the groups `gold`, `silver`, `bronze`. Pentaho model
  YAML says `group: gold`, and nothing the lakehouse generates defines that group, so dbt refuses two packages the
  stub let through (monitoramentopde, SICONV-Analytics). This is defect **D5**, added to S2:
  define the group where the model needs it, or drop the key.
- Two corpus differences the harness had internally, fixed in the corpus definition: `pentaho-kettle` is only its
  `assemblies/samples` (`path` in `corpus.toml`; the harness read 144 files, the checkout holds 406). The harness's
  fourth Pentaho failure, breadboard, is D1 like the other three, and
  tranSMART-ETL's directory symlink was followed by the Rust walk but not by `to_pg.py`. Neither walk follows links.

## Amendment (2026-12-06, S2): what `compare` calls a regression after a package starts parsing

S2 fixes packages that `dbt parse` refused. Making one parse disables models that read a disabled one (D1) and
turns unfoldable file names into gaps (D3), so the package has fewer enabled models or translated components
than before. Those numbers counted models dbt would not load: the old package delivered nothing. Rule: when a
project's old `dbt_parse` is `fail` and its new one is `pass`, fewer enabled models or translated components are
listed under `other` with both numbers, not under `regressions`. Every other drop is still a regression, and a
package that still fails gets no exception.

S2's exit: every corpus package passes `dbt parse` (Talend 99, Pentaho 13 + 13), `known-dbt-parse-failures.txt`
is empty, the Cookbook reads 79 jobs without `relay`, and `compare` against the S1 scoreboard has no regression.

## Not in this RFC

- No translator change: S1 measures only. The four known `dbt parse` failures stay until S2.
- No CI in the lakehouse: as today, the scoreboard runs locally before each push.
- No independent Trino parse with sqlglot (the harness's second check): the translators already gate every model
  through the Trino grammar (`gate_hits`), and a Python dependency would add nothing the gate does not catch.
