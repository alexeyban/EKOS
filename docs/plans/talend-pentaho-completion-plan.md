# Plan for Claude Code: complete Talend/Pentaho → dbt transformation with proof

Dec 6, 2026 · @Alexey

## Goal and definition of done

The goal: hand EKOS any Talend project or Pentaho package and get back a dbt project for the lakehouse plus an **evidence pack** that shows a customer, job by job, that the new pipeline produces the same data as the old one. Today the translator is safe (no crash, no invalid SQL on 25 new projects) but incomplete: 58% of Talend data components and 42% of Pentaho steps translate, 7 of 103 generated packages fail `dbt parse`, and only Talend has proof by execution (fixture B, three tables).

A transformation is **finished** for a job when all of these hold:

1. **Read completely.** Every job, component, link and context of the project is in the ledger; nothing in the project is silently skipped (unread items are counted and named).
2. **Translated or answered.** Every data component is `exact`, `rewritten`, or `llm-drafted` *and approved by a person*. Every remaining gap is a recorded question with the engineer's answer. Orchestration that has no dbt form is moved to Dagster or dbt vars, not dropped.
3. **Builds.** The generated project passes `dbt parse`, `dbt compile` and `dbt build` against the lakehouse (Trino + Iceberg), with no model disabled by a gate.
4. **Proven equal.** On the same input data, the legacy job and the dbt models produce the same rows in every target table (multiset equality per column, with excluded clock and surrogate columns named), for a first load **and** an incremental second run.
5. **Guarded.** Reconciliation checks derived from the legacy job (row counts, key uniqueness, sums of measures, reject counts) ship as dbt tests and pass.
6. **Documented and signed.** The evidence pack exists for the job, and a named person signed it off in the ledger (RFC 0213 review and sign-off).

The customer receives, per project: the evidence pack (HTML + PDF + machine-readable JSON), the dbt project on a branch, the Dagster assets for orchestration, and a manifest of hashes that lets anyone reproduce the run.

## Rules for Claude Code

Every slice follows the repositories' own conventions (`CLAUDE.md`, RFC-first, devlogs). In addition:

- **RFC before code.** Each phase below gets an RFC in `ekos/docs/rfcs` (numbers from 0278, reserved in section «Order of work»), written just before its slice, as RFC 0262 did for Talend.
- **Deterministic.** Reading, translation, checks and the evidence pack make no model calls. A model may only draft a gap's replacement (`llm-drafted`), always marked and never shipped without a person's approval.
- **No coverage claim without a real fixture.** A component type or step type counts as supported only when a real third-party project containing it translates and, from Phase 3 on, verifies by execution.
- **Corpora are fetched by commit, never vendored.** Committed artefacts hold counts and hashes only. Projects without a licence file are never quoted in public material.
- **Golden gates stay green.** The Pentaho golden manifests (bench-gold, Pentaho samples, AdventureWorks) and the new corpus scoreboard (Phase 0) must not regress. A change that moves a number explains it in the devlog.
- **A gate never relaxes to pass.** If a model is wrong, it is disabled with its reason and a question; gates are tightened, not loosened.
- **Each slice ends with:** tests (`cargo test --workspace`, clippy, fmt) green in both repos; the corpus scoreboard rerun and committed; a devlog with the before/after numbers; one commit per logical change, pushed to `main` as the repos do today.

## The pipeline at a glance

```
Scan → Assess → Plan sources → Translate → Review → Verify ──(outputs equal?)── yes → Evidence
                                              ↑                          no ─┐
                                              └────────────────────────────┘
```

Phases 0–2 make the top row reliable, Phase 3 builds Verify, Phase 4 the evidence pack, Phase 5 joins them into one command. A job whose outputs differ never reaches the pack: it goes back to Review.

## Phase 0 — Corpus regression harness and CI gates

Outcome: every later change is measured on the same 25 new projects plus fixtures B–E, and `dbt parse` is a test, not a manual step. Start from the harness in `talend-pentaho-corpus-harness.zip` (two examples, `fetch-corpus.sh`, `to_pg.py`, `rootcause.py`, `dbt_check.py`).

1. Move the harness into `ekos-lakehouse/tools/corpus-eval` as a binary crate (not examples: both are named `corpus` and overwrite each other in `target/`). Subcommands `talend`, `pentaho`, `pentaho --pg-mode`, `rootcause`.
2. Pin the corpus in `tools/corpus-eval/corpus.toml` (repo, commit, licence, role) and fetch it with `scripts/corpus-fetch.sh <dir>`; extend EKOS `talend-fixtures.sh` to point at the same list.
3. Write `tools/corpus-eval/scoreboard.json` (counts only): per project — components/steps, exact/rewritten/gap, root-cause gaps, models enabled per layer, `dbt parse` pass, gate hits, panics. Commit it; CI-less repos run it locally before each push (as the Pentaho golden is run today).
4. Add a `dbt parse` gate in Rust tests: a test that writes each fixture's translation into a temp project with the lakehouse's own `dbt_project.yml`, groups and macros (not the stubs from the harness), runs `dbt parse` when `dbt` is on PATH, and is skipped with a message otherwise.
5. Add a no-regression check: `corpus-eval compare old.json new.json` fails if any project loses translated components, enabled models or `dbt parse`.

Done when: the scoreboard reproduces the 6 Dec 2026 numbers (Talend 1 971 / 3 407 translated; Pentaho root-cause 2 495 / 5 920; dbt parse 86/90 and 9/13) from a clean clone.

## Phase 1 — Fix the four defects

Outcome: every generated package passes `dbt parse` and the reader finds every job. Each fix lands with a failing test first, built from the smallest synthetic item that shows the defect (third-party items are not vendored).

| # | Defect | Where to change | Fix | Acceptance test |
| --- | --- | --- | --- | --- |
| D1 | Pentaho: an enabled model `ref()`s a disabled one (54 models in 4 projects) | `crates/pentaho-dbt/src/lib.rs` (`translate`, after `resolve_fixpoint`) | Disable every reader of a disabled model until none is left, with the reason «reads `X`, which is disabled» — the rule `talend-dbt` already applies. Move that pass into `etl-dbt` so both translators share it | Unit: three transformations A→B→C with A disabled ⇒ B and C disabled. Corpus: MARLO-BI, cgiar\_result\_dashboard, breadboard, motech-bi pass `dbt parse`. Pentaho golden manifests change only where this rule applies, explained in the devlog |
| D2 | Talend: two enabled models get the same `alias` in `gold_talend` (STG.DIM\_MATERIAL vs ODS.DIM\_MATERIAL, fixture E) | `crates/talend-dbt/src/lib.rs` (gold layout, alias choice) | Keep the target's schema: alias `ods__dim_material`, or schema `gold_talend_ods`. Add a gate «one database relation per enabled model» in `gates.rs` | Fixture E passes `dbt parse`; a unit test with two writers of `DIM_X` in two schemas |
| D3 | Talend: a file source whose name folds to `null` is written to `_sources.yml` as YAML null | `talend-dbt` sources writer | Quote every name and description in YAML (one quoting helper for all YAML the crate writes). A file name that does not fold becomes a question, not a source | 3 AODN projects pass `dbt parse`; a unit test with `FILENAME = context.missing` |
| D4 | Talend: job items outside `process/` are not read (export layout, Packt Cookbook = 0 jobs); `.zip` exports are not read | EKOS `ekos/crates/talend/src/lib.rs` (`role`, `read_project`) and the observer | Recognise a job item by its root element `talendfile:ProcessType` wherever it lies; read `.zip` exports from Studio. If `.item` files exist and 0 jobs were read, emit a diagnostic | Cookbook reads 79 jobs from its original layout; bump the `ekos-talend` rev in the lakehouse `Cargo.toml` |

Also in this phase: replace the Pentaho message «the step has no input» on file and generator steps with what it means («file inputs are not translated yet»), so reports stop pointing at the graph.

## Phase 2 — Coverage, ordered by impact

Outcome: the long tail shrinks to components that truly have no relational meaning. Order follows how many components or steps each item unblocks on the corpus. Each item is a slice: RFC section, code, fixture test on a corpus project that contains it, scoreboard rerun.

| Order | Work | Engine | Where | Unblocks on the corpus | Done when |
| --- | --- | --- | --- | --- | --- |
| C1 | **File inputs as lakehouse sources.** TextFileInput, CsvInput, ExcelInput, XBaseInput, JsonInput, getXMLData, GetFileNames become sources in a `pentaho_files` source set, as `talend_files` does for Talend (file spec: separator, header, encoding, date formats, from the step) | Pentaho | `kettle-rel` source lowering, `pentaho-dbt` sources writer | 2 174 root-cause steps (63%) and their cascades; tranSMART, TPC-DI, national-voter-file | Root-cause share of file steps ≈ 0; TPC-DI ≥ 80% of steps translated |
| C2 | **Any database engine as a source.** Replace `is_postgres` in `etl-dbt/src/catalog.rs` (`Resolver::is_source`) with a source map: connection → lakehouse source (bronze schema). Source SQL is parsed in its own dialect (MySQL, MSSQL, Oracle, H2) via the EKOS SQL dialect plugins and rewritten for Trino | both | `etl-dbt` catalog + `pgsql.rs` generalised to `source_sql.rs`; lakehouse plan gains non-PG sources | Pentaho 4% → ≈ 10% of all steps; 243 Talend gold models with a MySQL or connection-less source | MARLO-BI ≥ 40% as is (today 1%), no `is_postgres` call left in the translators |
| C3 | **Generic JDBC components** `tJDBCInput/Output/Row/SP/Connection`: engine from the JDBC URL or driver class | Talend | EKOS `talend` catalogue + `talend-rel` lowering | 251 components; 239 of oVirt's 308 gaps | oVirt DWH ≥ 70% translated |
| C4 | **Custom routines.** Read `code/routines/*.item` Java; lower pure static methods (string, date, number helpers with no I/O or state) through the existing Java expression parser; anything else stays a gap offered to the LLM drafter | Talend | `talend-rel/src/expr.rs`, a routine catalogue built per project | 180 components in 5 projects; 161 gold models | No «routine … not in the catalogue» for a routine whose body is one return expression |
| C5 | **Multi-statement SQL components** (`tPostgresqlRow`, `tMysqlRow`, … with `;`-separated statements): split into one `Op::Statement` each, keep order | Talend | `talend-rel/src/lower.rs` `statement` | 206 components in 4 projects | No «N statements in one component» gap |
| C6 | **Orchestration and run-time values.** `tContextLoad`, `tFlowToIterate`, `tSetGlobalVar`, `globalMap`, Pentaho GetVariable, SystemInfo, `${VAR}` in SQL, BlockUntilStepsFinish, Rows from/to result: become dbt `var()`s, Dagster run config or asset dependencies, each recorded with how its value is resolved. Not counted as gaps once mapped | both | new `orchestration` module in `etl-dbt`; Dagster asset generator in `lakehouse-ext` | ≈ 240 Talend components, ≈ 460 Pentaho steps | A job with `tFlowToIterate` over a file list runs as a Dagster partitioned asset in the demo |
| C7 | **Semi-structured transforms.** `tXMLMap`, `tExtractJSONFields`, `tExtractDelimitedFields`, `tNormalize`, `tDenormalize`; Pentaho Split field to rows, Row normaliser, Denormaliser → Trino `json_extract`, `UNNEST(split(...))`, `xpath`-free XML only where Trino can | both | `talend-rel` lowering, `kettle-rel` steps | 110 Talend components in 7 projects + ≈ 30 Pentaho steps | Each lowering verified by execution on a fixture (Phase 3) |
| C8 | **Pentaho expression long tail.** JavaScript in compatibility mode, `if()`/`convert()` without a checked Trino equivalent, Data validator, Generate random value | Pentaho | `kettle-expr` | ≈ 100 steps | Each new function has a Trino equivalent proven by an execution test |

Out of scope on purpose: third-party and web components (`iNetCDF*`, `sOGR*`, `HTTPClient`, `tREST*`; 238 on the corpus) stay gaps with a question. The evidence pack lists them as «not migrated by EKOS» with the suggested replacement (a Python asset in Dagster).

## Phase 3 — Proof by execution

Outcome: for any job, one command runs the legacy job and the dbt models on the same data and proves the targets equal. This is the evidence a customer believes; everything else supports it. Today only Talend has it (`lakehouse talend verify`, fixture B, Windows VM); Pentaho has none.

**3.1 Shared verifier (`etl-verify` crate).** Move the pure parts of `talend-dbt::verify` (file readers, normalisation, multiset comparison, excluded clock and surrogate columns) into a new engine-neutral crate, as RFC 0266 did for the IR. Both engines call it. Add: per-column difference report with up to 20 sample rows each side; explicit tolerances (float epsilon, timestamp precision) that are printed in the report, never silent.

**3.2 Pentaho runner — Linux, Docker, no VM.** Kettle runs `.ktr`/`.kjb` directly, so this is the easier engine to prove end to end:

1. `docker/verify/pdi.Dockerfile` with PDI CE (pan/kitchen) and the JDBC drivers the package names.
2. A throwaway source database per engine the package uses (PostgreSQL, MySQL, MSSQL via compose), loaded with the test data (3.4).
3. Run the transformations in job order (`kitchen` for `.kjb`, else `pan`), dump every target table and output file.
4. Land the same inputs in Trino (Iceberg on MinIO, the lakehouse compose), `dbt build` the enabled models, compare with `etl-verify`.
5. Command: `lakehouse pentaho verify --package P [--runs 2]`.

**3.3 Talend runner — Linux first, VM as fallback.** Talend jobs must be built to jars first. Add a headless build in Docker with Talend's command line (`buildJob`) where the customer's Studio version allows it; otherwise accept the customer's own «Build Job» zips as input. Run with `java -cp`, the plan's JVM locale and context rows, exactly as `scripts/talend-sandbox/vm-run.ps1` does today. Keep the libvirt VM path for Windows-only jobs.

**3.4 Test data that can catch a wrong translation.** Three sources, in order of preference: the customer's sample (masked with the existing PII key), the project's own input files, and a generator. The generator (`etl-verify::gen`) builds rows from the source schemas and the job's own logic:

- keys that hit and miss every lookup and join, duplicates on keys used by unique-row and aggregate steps;
- values on both sides of every filter and `RUN_IF` condition read from the IR;
- the known semantic traps: nulls vs empty strings (Kettle treats `""` as null), null in Java string concatenation, integer division, zero-based months in `TalendDate`, leap years, DST boundaries, decimals at the column's scale, Unicode and long strings.

**3.5 Prove the proof is sharp.**

- **Path coverage:** row counts per hop on the legacy side (Kettle step metrics; Talend `tFlowMeter`-style counts from the run log) show every filter branch, reject link and lookup miss saw at least one row. A path with zero rows is listed as not exercised.
- **Mutation check:** for each verified model, generate 3–5 mutants of the translated SQL (flip a comparison, drop a filter, swap a join type, change a constant) and confirm each mutant makes the comparison fail. Report the share of killed mutants; below 100% means the test data is too weak for that model.
- **Control:** the planted-difference control the Talend verifier already has stays in every run.

**3.6 Two runs.** First load and an incremental second run (edited and appended inputs), as `talend verify` does: merge, append, snapshot and keyed-replace models are compared after both.

**3.7 Results in the ledger.** Each verification writes a `VerificationRun` fact: inputs' hashes, legacy and dbt outputs' hashes, per-table result, mutation score, tool versions, linked to the job and its models. The evidence pack reads only these facts.

Done when: TPC-DI, SICONV-Analytics and Pentaho samples verify on Linux in one command; fixture B and oVirt DWH verify for Talend; every verified model has a mutation score of 100% or a listed reason.

## Phase 4 — The customer evidence pack

Outcome: `lakehouse evidence --project P` writes one self-contained pack that a customer's architect, data owner and auditor can each read without EKOS installed. It is rendered only from ledger facts and the verification runs, so every statement has a source line and a hash. Deterministic: the same ledger gives byte-identical output.

Contents, in reading order:

| Section | What it shows | Source |
| --- | --- | --- |
| 1. Verdict page | Per job: migrated / migrated with answered questions / not migrated, and why. One line per job, one colour per status | ledger: models, questions, verification runs, sign-offs |
| 2. Scope and inventory | Jobs, components by type, contexts, connections, routines; what was read and what was out of scope (`not_read`, third-party components) | RFC 0263/0264 facts |
| 3. Lineage | Source → legacy job → dbt model → target, table and column level, side by side with the legacy data flow | ledger lineage + dbt manifest |
| 4. Component-by-component mapping | For each component or step: original configuration (`talend explain` / Kettle XML excerpt), the SQL it became, fidelity, every `rewritten` note in words (e.g. «`a.equals(b)` lowered to `IS NOT DISTINCT FROM`»), LLM drafts with who approved them | translation report |
| 5. Questions and answers | Every gap turned question, the engineer's answer, who answered and when | ledger |
| 6. Proof by execution | Per target table: rows legacy vs dbt, equal or the difference with samples; first and second run; excluded columns and tolerances; path coverage; mutation score; the planted-difference control | `VerificationRun` facts |
| 7. Ongoing guarantees | The reconciliation tests shipped with the dbt project (row counts, keys, measure sums, reject counts) and their last results | dbt `run_results.json` |
| 8. Findings in the legacy jobs | RFC 0265 findings (probable defects, copy-paste, dead jobs) — what the old system did wrong and was kept or fixed on purpose | `TalendFinding` facts |
| 9. Reproduce | Commit hashes of EKOS, ekos-lakehouse and the customer repo, tool versions, input and output hashes, the exact commands | manifest |
| 10. Sign-off | Names, roles, dates, per job (RFC 0213) | ledger |

Formats: HTML (one file, no external assets), PDF from the same HTML, and `evidence.json` for machines. Upload to Confluence, Azure DevOps Wiki or GitHub Wiki through the existing docs uploaders. The console's Talend tab and a new Pentaho tab show the same sections live.

A customer-facing rule: the pack never says «verified» for a model without a `VerificationRun` that passed, and states the share of jobs proven by execution on the first page.

## Phase 5 — One command for any project, and the pilot

Outcome: an engineer runs one workflow on a customer's project and stops only where a human decision is needed.

```
lakehouse migrate run --source <dir|zip|git> [--engine talend|pentaho] [--data sample.zip]
```

Steps, each resumable and recorded in the ledger:

1. **Scan** — detect the engine and layout (workspace, export, zip), read everything, report what is not read.
2. **Assess** — inventory, findings, clone clusters, a size estimate: components by fidelity, expected questions, expected manual work in hours per gap kind.
3. **Plan sources** — map every connection and file to a lakehouse source (C2); unknown ones become questions.
4. **Translate** — dbt project on a branch, Dagster assets for orchestration (C6).
5. **Draft gaps** — optional, `--allow-metered`: the router drafts replacements for gaps with one known input; every draft waits for review.
6. **Review** — the console's Talend/Pentaho tab: answer questions, approve or edit drafts, accept findings. Nothing past this step runs with an open blocking question.
7. **Verify** — Phase 3, both runs, mutation check.
8. **Evidence** — Phase 4 pack; sign-off.

Exposed the same way in the CLI, the web console, and as MCP tools (`ekos_migration_status`, `ekos_migration_evidence`) so Claude Code can drive it.

**Pilot.** Before any customer, run the full workflow end to end on three corpus projects with a licence file and publish the packs as demos: oVirt DWH (Talend, production DWH, JDBC-heavy), CCAFS cgiar\_result\_dashboard (Pentaho on MySQL, a real BI estate) and the Pentaho samples. TPC-DI stays an internal benchmark: its repository has no licence file. Then one real customer estate under NDA, where the pack is the deliverable of Stage 1 of the consulting offer.

## Order of work for Claude Code

Run the slices in this order; give Claude Code one slice per session with this document and the slice's row. S3, S4 and S5 may run in parallel once S2 is done; S6 and S8 need S5. RFC numbers are proposals: reserve them in an umbrella RFC 0278 first, as RFC 0262 did.

| Slice | Content | RFC | Repos | Exit check |
| --- | --- | --- | --- | --- |
| S1 | Umbrella RFC + Phase 0 (corpus-eval, scoreboard, `dbt parse` test) | 0278 | lakehouse, EKOS evals | Scoreboard reproduces 6 Dec numbers |
| S2 | Phase 1: D1–D4 + clearer Pentaho message | amendments to 0264, 0268, 0204 | both | 103 of 103 packages pass `dbt parse`; Cookbook = 79 jobs |
| S3 | C1 file inputs (Pentaho) | 0279 | lakehouse | File-step root causes ≈ 0 |
| S4 | C2 any engine as a source | 0280 | lakehouse (+ EKOS dialect plugins) | No `is_postgres` in translators |
| S5 | Phase 3.1 + 3.4 + 3.5: `etl-verify`, data generator, mutation check | 0281 | lakehouse | Talend fixture B verify unchanged on the new crate; mutation score reported |
| S6 | Phase 3.2 Pentaho runner + `pentaho verify` | 0282 | lakehouse | TPC-DI, SICONV, samples verify in Docker |
| S7 | C3–C5 Talend coverage (JDBC, routines, multi-statement) | 0283 | both | oVirt ≥ 70% translated |
| S8 | Phase 3.3 Talend Linux runner | 0284 | lakehouse | Fixture B verifies without the VM |
| S9 | C6 orchestration → dbt vars + Dagster | 0285 | lakehouse | `tFlowToIterate` demo runs as partitioned asset |
| S10 | C7–C8 semi-structured + Pentaho expression tail | 0286 | lakehouse | Each new lowering verified by execution |
| S11 | Phase 3.7 + Phase 4 evidence pack | 0287 | both | Pack for oVirt DWH, byte-identical on rerun |
| S12 | Phase 5 `migrate run` + MCP tools + pilot packs | 0288 | both | Three public demo packs published |

Prompt template for each session:

```
Read docs/plans/talend-pentaho-completion-plan.md, section "<phase>", and slice <S#>.
Write RFC <number> first (ekos/docs/rfcs), following RFC 0262–0268 style. Wait for my OK.
Then implement, tests first. Fetch the corpus with scripts/corpus-fetch.sh; never vendor it.
Finish with: cargo test/clippy/fmt green in both repos, corpus-eval scoreboard rerun and
compared, devlog with before/after numbers, commits pushed to main.
```

Save this plan in the EKOS repo as `docs/plans/talend-pentaho-completion-plan.md` (export the doc to Markdown) so every session reads the same text.

## Risks and open questions

Risks:

- **Talend jobs need a build to run.** The headless `buildJob` path depends on the Studio version and licences; old projects (5.x) may not build on current Talend tooling. Fallback: customer-supplied built jobs, or the Windows VM.
- **Test data can make a wrong translation look right.** Mitigated by path coverage and mutation checks (3.5); a model below 100% killed mutants is reported, not hidden.
- **Dialect drift in C2.** MySQL and MSSQL SQL rewritten for Trino can change semantics (collation, implicit casts, `NULL` ordering). Every rewrite rule needs an execution test, not only a parse.
- **Corpus licences.** 9 of the 25 new projects have no licence file, TPC-DI-PDI and SICONV among them. They stay internal test inputs; public demos use only projects with a licence file.
- **Scope creep in C6.** Orchestration can grow into a Talend/Kettle runtime clone. Limit: map to dbt vars, Dagster assets, partitions and sensors; anything else is a question.

Open questions for the owner:

- [x] Confirm the target numbers in Phase 2 and the slice table (TPC-DI ≥ 80%, oVirt ≥ 70%, MARLO-BI ≥ 40%): they are proposals.
- [x] Where does the generic verifier, data generator and evidence pack live — public EKOS, or the lakehouse extension (as the translation path today)? -  lakehouse extension
- [x] Is a headless Talend build acceptable to depend on, or do customers always supply built jobs? - Talend build acceptable to depend on
- [x] Should the evidence pack carry the EKOS brand and a version stamp, or be white-label for consulting delivery? Now,  yes, evidence pack carry the EKOS brand and a version stamp, but later may be white-labeled
- [x] Which real customer estate is the first after the public pilot? - No real customer so far
