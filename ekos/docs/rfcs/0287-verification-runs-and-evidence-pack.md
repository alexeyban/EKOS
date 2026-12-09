# RFC 0287 — Verification runs in the ledger, and the customer evidence pack

**Status:** Accepted (2026-12-09)
**Umbrella:** RFC 0278 (slice S11, plan Phase 3.7 and Phase 4).
**Builds on:**
- RFC 0213 (review and sign-off; human-only writes);
- RFC 0226 (`LakehouseApproval`);
- RFC 0262–0268 (Talend facts, findings, translation);
- RFC 0204 (`PentahoTranslation` facts);
- RFC 0281 (`etl-verify` reports, mutation check);
- RFC 0282 / 0284 (the Docker runners);
- RFC 0285 (`orchestration/<package>.yml`);
- RFC 0286 (probes).

**Code:**
- **EKOS:** two rows in `custom_kinds::REGISTRY` (`VerificationRun`, `TalendTranslation`); nothing else.
- **ekos-lakehouse:** `facts.rs`, `talend_cmd.rs`, `pentaho_verify.rs`, a new `evidence` module and command,
  and `docs/`.

## Problem

`talend verify` and `pentaho verify` prove a translation by execution, but the proof lives in a JSON file in the
state directory. A customer cannot read it. Nothing ties it to the job, the models, the inputs or the tool versions.
Nothing stops a pack from calling a model «verified» without a passing run.

The plan's promise (RFC 0278, definition of done 6) is one pack per project that an architect, a data owner and an
auditor can each read without EKOS. Every statement in it must have a source fact and a hash, and the same ledger
must give the same bytes. Two pieces are also missing on the way: an engineer's **answer** to a translation's
question, and a person's **sign-off** on a job. Neither is recorded anywhere today.

## Design

### 1. `VerificationRun` facts (plan 3.7)

At its end, `talend verify` and `pentaho verify` write one `Custom("VerificationRun")` object per run:

| Property | What |
|---|---|
| `engine`, `project` | `talend` / `pentaho`, the project or package |
| `run` | the sandbox run directory's name; `manifest_sha256` of its manifest |
| `inputs` | each input file the run read: path relative to the run, SHA-256 |
| `legacy_outputs` | each dump the comparison read: name, SHA-256 |
| `dbt_outputs` | per compared model: row count and the SHA-256 of its rows as compared (sorted, normalised text) |
| `results` | per target and probe: model, table, `equal` / `differs` / `not_verified`, rows, the reason, excluded columns and tolerances, mutation score |
| `second_run` | the same for run 2, when there is one |
| `control`, `coverage` | the planted-difference control's result; paths not exercised |
| `tools` | EKOS, ekos-lakehouse and the runner image versions; `etl-verify`'s report version |
| `translation` | the hash of the translation the models came from |

- **Id:** derived from engine, project and the manifest's hash, so a rerun of `verify` on the same run writes
  the same fact.
- **Edges:** `About` to the `TalendJob` / `PentahoTransformation` objects of the jobs that ran, when the ledger
  has them, matched by name.
- **Privacy:** no row value is written, only counts, hashes and the reasons the report already holds, which name
  columns, never values. That follows the RFC 0192 rule for lakehouse facts.

The JSON file stays as it is. The pack reads only the facts.

### 2. `TalendTranslation` facts

`talend translate` (and `verify`, which translates) records its report the way `pentaho translate` records
`PentahoTranslation` (RFC 0204): one fact per model plus one for the whole report, keyed by the report's hash.
This is what the pack's mapping, questions and lineage read.

### 3. Answers and sign-off (human-only)

| Command | Writes | Notes |
|---|---|---|
| `lakehouse migration answer <engine> <project> <job>:<component> --question <kind> --text "…" [--as <name>]` | `LakehouseApproval` with `record: "answer"` | the question as asked, the answer, who and when |
| `lakehouse migration sign-off <engine> <project> <job> --role <role> [--as <name>]` | `LakehouseApproval` with `record: "sign-off"` | the job's `VerificationRun` ids and the translation hash it signs |

- Both are catalogue class `review`, so the console forces the reviewer to the person signed in. No MCP tool
  reaches them (the extension's MCP tools are read-only).
- A sign-off goes **stale** when the job's latest verification or translation hash differs from the one signed.
  The pack shows it as stale, never as signed. Validity is computed on read, as RFC 0213 does.

### 4. `lakehouse evidence <engine> <project> --out <dir>` (plan Phase 4)

It writes `evidence.html` (one file, no external asset, CSS inline, with print CSS so a browser prints a PDF), `evidence.json` and `manifest.json`. It reads
the ledger only:
- translation facts, `VerificationRun` facts and approvals;
- the RFC 0262–0265 objects (`TalendJob`, `TalendComponent`, `TalendFinding`, column lineage) or the Pentaho
  ones;
- the package's orchestration manifest, through the translation fact.

| Section | Content | Source |
|---|---|---|
| 1. Verdict | one line per job: **proven** (every compared table equal on every run, control passed), **migrated, not proven**, **migrated with answered questions**, **not migrated** (with why). The share of jobs proven by execution, first | translation, `VerificationRun`, approvals |
| 2. Scope and inventory | jobs, components by type, contexts, connections, routines; what was not read; third-party components («not migrated by EKOS», with the suggested replacement) | Talend / Pentaho objects |
| 3. Lineage | per job: sources → job → models → targets; Talend column lineage where recorded | translation report, `TalendColumnLineage` |
| 4. Mapping | per component or step: type, fidelity, each `rewritten` note in words, the SQL it became, LLM drafts and who approved them | translation facts |
| 5. Questions and answers | every question, its answer, who and when, or «open» | translation facts, answers |
| 6. Proof by execution | per target and probe: legacy vs dbt rows, result, first and second run, excluded columns and tolerances, mutation score, the control, paths not exercised | `VerificationRun` |
| 7. Ongoing guarantees | the dbt tests shipped with the models; their last results when `--dbt-results run_results.json` is given, else «not run yet» | translation files, dbt results |
| 8. Findings in the legacy jobs | RFC 0265 findings, by rule | `TalendFinding` |
| 9. Reproduce | versions, the verification runs' manifest, input and output hashes, the exact commands | `VerificationRun` |
| 10. Sign-off | per job: name, role, date, valid or stale | approvals |

Rules:
- **Never «verified» without a passing run.** A model is shown as verified only when a `VerificationRun` holds
  `equal` for its table, with the control passed. Anything else says why it is not.
- **Deterministic.** Everything is sorted, there is no clock, and the dates shown are the facts' own. The same
  ledger gives byte-identical HTML and JSON; a test runs the pack twice and compares. The file ends with a
  SHA-256 of the facts it read.
- **Brand.** `[extensions.lakehouse] evidence-brand` (default `EKOS`) and the version stamp, in one place, so
  white-labelling is one setting (owner's decision, RFC 0278).
- **Text.** Notes and reasons come from facts already written for a reviewer. Source text (a component's code) is
  shown only under RFC 0214's licence gate, else «source text withheld: no licence file».

### 5. Proof

- **Unit tests:**
  - a pack from a fixture ledger is byte-identical across two runs;
  - «verified» appears only with a passing run, and a failed control or a `differs` blocks it;
  - a stale sign-off is shown as stale;
  - no row value reaches a fact (planted value, scanned);
  - the HTML holds no external URL.
- **Packs:**
  - **oVirt DWH** (the exit check): its S8 run recorded, the pack written twice and compared byte for byte. It
    will say honestly that no job is proven yet, with the S8 reasons.
  - Fixture B (3 tables proven, run 2's differences with the jobs' own errors).
  - Packt «Getting started» and the Pentaho samples, for the probes.

## Out of scope

- Upload to Confluence / Azure DevOps / GitHub Wiki;
- the console tab;
- MCP tools (`ekos_migration_evidence`).

All three are S12 (RFC 0288), with `migrate run`.

## Owner's decisions (2026-12-09)

| Question | Decision |
|---|---|
| PDF | **HTML and JSON only** in S11; the HTML has print CSS, so a browser's print makes the PDF |
| Answers and sign-off | **as described**: `LakehouseApproval` records through human-only `lakehouse migration answer` / `sign-off` |
| Packs | **oVirt DWH** (the exit check) plus **fixture B, Packt «Getting started» and the Pentaho samples** |

## Result (2026-12-09)

Built in ekos-lakehouse `078edba` (devlog_42) and EKOS `a9afc036` (the two registry rows).

- **Facts:**
  - `talend verify` and `pentaho verify` record a `VerificationRun` at their end, keyed by the run's manifest
    hash, with the dbt side hashed in the comparison harness;
  - `talend translate` and both verify commands record their translation;
  - `lakehouse migration answer` / `sign-off` record a person's decisions as `LakehouseApproval`.
- **The pack:** `lakehouse migration evidence <engine> <project> --out <dir>` writes `evidence.html`,
  `evidence.json` and `manifest.json`. The page is one file with no script or external asset, and has print
  styles. Source text needs `--with-source-text`: the operator states the right to publish it, instead of the
  licence detection of RFC 0214.

| Pack | Proven by execution | Byte-identical on rerun |
|---|---|---|
| oVirt DWH (exit check) | 0 of 16 jobs; 12 migrated, each with why it is not proven; 4 not migrated | yes |
| Fixture B (`--locale fr_FR`) | 1 of 14 (`jGenerateCalendar`); the two ODS jobs differ on run 2 (their own refused statements) | yes |
| Packt «Getting started» | 3 of 49 | yes |
| Kettle samples (S10 probes) | 11 of 127 transformations, from 19 equal probes | yes |

- **Answers and sign-off:** an answer and a sign-off were recorded on fixture B and shown in its pack. An
  answer to a question the translation does not ask is refused.
- **Unit tests:**
  - «proven» requires a passing run and control;
  - two runs give the same bytes, with no external reference;
  - a sign-off goes stale when the runs change;
  - an answer closes its question;
  - no row value reaches a `VerificationRun` (planted values);
  - the dbt row hash ignores row order.

Not done here, for S12 (RFC 0288): upload to wikis, the console tab, an MCP tool, and the PDF.

