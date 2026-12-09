# RFC 0288 — `lakehouse migrate run`: one workflow for a Talend or Pentaho project, and the pilot packs

**Status:** Accepted (2026-12-09)
**Umbrella:** RFC 0278 (slice S12, plan Phase 5: the last slice).
**Builds on:**
- RFC 0262–0268 (Talend reading, assessment, translation, verify);
- RFC 0200–0207 and 0279–0286 (Pentaho translation, verify, probes, orchestration);
- RFC 0287 (verification facts, answers, sign-off, the evidence pack);
- RFC 0198 / 0207 (extension console pages);
- RFC 0149 (extension MCP tools).

**Code:** ekos-lakehouse only (`migrate` command group, MCP tools, console page, docs). EKOS: docs.

## Problem

Every piece of the migration exists, but as eight commands an engineer chains by hand, each with its own
inputs:
- `scan`, `ekos talend assess`, `translate`;
- `plan-verify` → fill the plan → the sandbox runner → `gen-inputs` → the runner again;
- `verify`, `migration evidence`.

Nothing says where a project stands, what the next step is, or which step waits for a person. The plan's
Phase 5 asks for one workflow that stops only where a human decision is needed, exposed in the CLI, the
console and to agents. It also asks for three public pilot packs.

## Design

### 1. A workflow over the existing commands

`lakehouse migrate run <engine> <project> [--data <dir>] [--trino-url <url>] [--allow-metered]` walks the
steps in order. Each step is **derived from what already exists** — the ledger facts and the files a step
writes — so the workflow has no state of its own to drift. Rerunning it resumes at the first step that is not
done. `lakehouse migrate status <engine> <project> [--json]` shows the same steps without running anything.

| # | Step | Done when | Runs | Stops for a person when |
|---|---|---|---|---|
| 1 | Scan | the ledger has the project's objects (compiled) | `ekos build` … `commit` if not | — |
| 2 | Assess | assessment and findings are in the ledger (Talend) / the package scanned (Pentaho) | nothing new: reads them | — |
| 3 | Plan sources | every connection the translation reads is bound to a lakehouse source (RFC 0280) | — | a connection is unbound: names it and the `[[extensions.lakehouse.etl-sources]]` entry to add |
| 4 | Translate | a translation fact of the current inputs exists | `translate --out <state>/migrate/<pkg>/dbt` | — |
| 5 | Draft gaps | only with `--allow-metered` (or an Ollama route) | the translate route's drafts | drafts wait for review |
| 6 | Review | no **blocking** question is open | — | lists the open blocking questions with the `migration answer` command for each |
| 7 | Verify | a `VerificationRun` of the current translation exists | `plan-verify` (written to `<state>/migrate/<pkg>/plan.json`) → the sandbox runner → `verify` | the plan has `TODO` values: names each |
| 8 | Evidence | the pack is written for the current facts | `migration evidence --out <state>/migrate/<pkg>/evidence` | sign-off is a person's: listed, never run |

- **The sandbox runner:** steps 7 and 8 start the Docker sandbox runner (`scripts/{talend,pentaho}-sandbox`) as
  a child process. It is the only external process; `--no-verify` stops before it.
- **Records:** each step the workflow runs writes a `LakehouseRun` fact (`layer: "migrate"`, the step and its
  outcome), so the ledger keeps the history.
- **Agents:** the MCP tools `ekos_migration_status` (the steps, as `migrate status --json`) and
  `ekos_migration_evidence` (the pack's `evidence.json` from the ledger) are read-only, served by the extension
  and allowed under a read scope. No tool runs a step or answers a question.
- **Console:** a «Migration» extension page (RFC 0198/0207 page format) shows `migrate status` per project,
  with the open questions and a link to the pack. Answering stays the `migration answer` command (class
  `review`).

### 2. Blocking questions

A question **blocks** when its answer changes what the models compute. On Talend these are the kinds `append`,
`update`, `delete` and `two-writers`. A question about where a file is landed, a watermark or bookkeeping does
not block. A Pentaho question never blocks: they all name a step whose model is disabled.

An open blocking question stops **sign-off** of its job (`migration sign-off` refuses, naming it). Verify and the
pack still run: a verification is how an answer is informed. The pack lists the job's blocking questions in its
verdict line.

### 3. The pilot packs (plan Phase 5)

Three public projects with a licence file, run end to end with `migrate run`. Each pack states its licence
and source:

| Project | Engine | What can be proven |
|---|---|---|
| oVirt DWH (ASL 2) | Talend, PostgreSQL | as S11: the jobs that build, with generated data |
| Kettle samples (Business Source License 1.1 at `a53f75e`, not ASL 2) | Pentaho, files | 11 of 127 transformations through probes; the pack carries no source text |
| CCAFS `cgiar_result_dashboard` (GPL 3) | Pentaho, **MySQL** | see open question 1: the repository holds no schema or data, and the Pentaho sandbox runs only PostgreSQL |

## Owner's decisions (2026-12-09)

| Question | Decision |
|---|---|
| CCAFS | **build a MySQL sandbox** for Pentaho and source tables derived from the transformations' queries, so its pack can prove something |
| Publish | **ekos-lakehouse `docs/demos/`**, one directory per pack with its licence, source commit and the reproduce commands |
| Blocking | **sign-off only**: verify and the pack run with open questions; sign-off refuses while one of the job's blocking questions is open |

This makes S12 two parts:
- **Part A** (this session): `migrate run` / `status`, the MCP tools, the console page, blocking sign-off, and
  the oVirt and Kettle samples packs in `docs/demos/`.
- **Part B** (next session): MySQL in the Pentaho sandbox, source tables from the queries, `gen-inputs` for them,
  and the CCAFS pack.

## Result, Part A (2026-12-09)

Built in ekos-lakehouse `c802bef` (devlog_43).

- **`lakehouse migrate status [engine] [project] [--json]` and `migrate run <engine> <project> [--run <dir>
  --trino-url <url>] [--locale <tag>]`.**
  - Steps are derived by a pure `status` over the ledger's objects plus the files the steps wrote.
  - Sub-steps run as child processes of the same binary for the same project.
  - Each step taken is a `LakehouseRun` fact (layer `migrate`).
- **Two departures from §1:**
  - «Compiled» is `committed-manifest.json`, which a successful `ekos commit` writes, not `ckm/model.json`:
    the model is stored compressed.
  - `run` does not start the sandbox runner. It writes the plan and prints the runner's command, and verifies a
    run given with `--run`. Starting the runner from `migrate run` needs a run of it to be tested on, so it moves
    to Part B, which runs the sandbox for CCAFS.
- **Blocking questions:** `migration sign-off` refuses while one of the job's blocking questions is open, naming
  each. The pack marks questions `blocking` and counts the open ones per job.
- **Agents and console:** read-only MCP tools `ekos_migration_status` and `ekos_migration_evidence` (allowed
  under a read scope), a console «Migration» page, and catalogue classes (`status` read, `run` external).
- **oVirt from an empty workspace:**
  1. the first `run` compiled the ledger and wrote the plan;
  2. `run --run ovirt-r11` verified that run and wrote the pack (0 of 16 proven; 125 of 126 questions blocking);
  3. a third `run` started nothing.
- **Kettle samples:** 11 of 127 proven.
- **Fixture B:** `sign-off jOdsClient` was refused, naming its 5 blocking questions.
- **Published packs:** ekos-lakehouse `docs/demos/ovirt-dwh` and `docs/demos/pentaho-samples`. They contain no
  local path and no secret value.

**Part B** (next): MySQL in the Pentaho sandbox, source tables from the queries, the runner started by
`migrate run`, and the CCAFS pack in `docs/demos/`.

## Result, Part B (2026-12-09)

Built in ekos-lakehouse `3a4b6c7` (devlog_44). This completes RFC 0278's slice plan: three public pilot packs are
in ekos-lakehouse `docs/demos/`.

- **MySQL sandbox:** the Pentaho runner runs a connection whose `engine` is `mysql` against a throwaway
  `mysql:8.4`. Its settings go into the manifest, Connector/J is pinned by SHA-256 and mounted into PDI, and
  every database operation is per engine. `plan-verify` proposes each connection with its engine.
- **Tables from the ETL itself:** `gen-inputs --create` puts each table in its connection's database with a
  `create.sql` in that engine's dialect. The columns come from:
  - the IR's generator;
  - the SQL text of queries it cannot trace (`sql_fixture.rs`: shared join domains, filter literals and one
    non-matching value, numeric types where compared with numbers);
  - the Kettle steps (`kettle_tables.rs`: a Table output that lists no fields, `SELECT *` sources, Dimension
    lookup/update key, version and dates).
- **Types to the translation:** `pentaho verify` gives the translation the run's source catalog, so each
  column is read with the type the sandbox database gave it.
- **The workflow starts the runner:** `migrate run --sandbox <scripts> [--data <dir>]` (the Part A
  departure, now built).
- **CCAFS `cgiar_result_dashboard`** (no schema, no data, 214 transformations):
  - all 194 transformations of its eleven cubes ran, and 129 ran to their end;
  - 32 failures call a stored function of MARLO's own database that the repository does not contain;
  - 22 tables are equal, 18 differ, and 22 of 214 transformations are proven by execution;
  - 17 of the 18 differences are one translator defect, a type 1 dimension that receives a repeated key in one
    load, recorded as a follow-up;
  - the pack is byte-identical on rerun.
- **Earlier verifications re-checked, none regressed:** Kettle samples (both runs), SICONV and TPC-DI. TPC-DI
  builds 62 models where it built 41.
- **A wrong fix, reverted:** I changed the dimension's open end date to match CCAFS, and SICONV dropped from 4
  to 2 equal tables. The cause was MySQL rounding `DATETIME`; the sandbox now creates `DATETIME(3)`.

