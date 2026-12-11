# RFC 0297: Machine-readable documentation twin, OpenLineage export and `ekos docs check`

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0286, renumbered — 0281–0286 were taken by the ETL-verify series)
**Status of the work:** built 2026-12-11 (EKOS devlog_396, ekos-lakehouse devlog_53): the twin, the required
`[docs.twin] publish` choice, `ekos docs check` and the publishers' `--twin attach|skip`. On iDempiere + the Pagila
fixture the twin holds 913 files, the check passes fresh and fails on a hand edit; the 17 OpenLineage documents
validate against the published schemas. `--live` is on `ekos-lakehouse lakehouse docs check` (see the notes).
**Umbrella:** RFC 0292. **Builds on:** RFC 0293–0296 (the models the twin serialises), RFC 0208 (publishers), the
existing Ossie, RDF and LinkML exports.
**Code:** EKOS `docs-gen`, `cli` (`docs check`). ekos-lakehouse `tools/lakehouse-docs` (`publish/`).

## Problem

The standard asks for two linked representations: human-readable pages, and machine-readable specifications for
validation, tooling and AI agents. They must stay consistent. Today EKOS has machine-readable exports (dbt
manifest, Ossie, RDF, LinkML), but nothing ties them to the documentation pages, and nothing tells a reader or CI
that the documentation is out of date.

## Design

### 1. The twin

The twin is written to `_model/` beside the docs. Its contents are rendered from the same in-memory model as the
Markdown, so the two agree by construction.

| File | Content |
|---|---|
| `datasets/<layer>.<name>.yaml` | name, layer, description, `doc_id`, primary key, columns (type, nullable, classification, logical type), rules (DQ ids with expression), lineage inputs; plus ISO/IEC 11179 data-element fields: definition, value domain (allowed values), steward, registration status (`approved` when signed off) |
| `stm.csv` | the RFC 0294 mapping rows |
| `dq-rules.yaml`, `business-rules.yaml`, `requirements.yaml` | RFC 0296 / 0294 registers |
| `ids.json` | stable `TR` / `BR` / `REQ` / `CON` / `DQ` / `ADR` numbering |
| `coverage.json` | the RFC 0292 coverage data |
| `openlineage/<job>.json` | one OpenLineage RunEvent-shaped document per job: input and output datasets, `schema` and `columnLineage` facets |
| `manifest.json` | the list above with hashes, `ledger_commit`, profile version |

The OpenLineage files describe **design-time** lineage compiled from code and plans, not events from real runs.
Their job facet says so, and so does the lineage page.

Existing exports stay where they are and are linked from `governance/metadata.md`.

### 2. Where the twin goes (decision: the user chooses)

Configuration, overridable per run:

```toml
[docs.twin]
publish = "repo"     # repo | wiki | both | none
```

```
ekos docs generate --layout data-project --twin repo|wiki|both|none
python publish/publish_confluence.py … --twin attach|skip
```

- `repo`: `_model/` is written and committed with the pipeline repository. Publishers skip it.
- `wiki`: publishers upload `_model/` as attachments of the home page (Confluence, Azure DevOps) or as files in
  the wiki repository (GitHub).
- `both`: both of the above.
- `none`: not written. `docs check` then checks only ledger drift.

`publish` must be set. When a project runs `--layout data-project` without it, the first run stops and asks the
user, with the four options and what each does. Interactive runs show a prompt, and the console shows a choice
on the Documentation page. The answer is saved to `ekos.toml`. Non-interactive runs fail with the setting's name
until it is set. Nothing leaves the repository before the user has chosen.

### 3. `ekos docs check`

```
ekos docs check [--docs <dir>] [--min-must <pct>] [--live]
```

| Check | Finding |
|---|---|
| ledger drift | docs generated at commit X; the ledger is at Y; lists the pages whose objects changed |
| twin drift | a `_model/` file was edited by hand: its hash is not the one in `manifest.json`, or it disagrees with the page |
| manual-section drift | a manual section refers to a column or table that no longer exists |
| live drift (`--live`) | the physical model disagrees with the live catalog (reuses the lakehouse start-of-run schema comparison) |
| coverage | Must coverage below `--min-must` |

Exit 1 on any finding. `--json` writes the findings for the console. The lakehouse docs step runs `docs check`
after generating and shows its result on the Documentation page.

## Done when

`docs check` passes on a fresh generation. It fails after a ledger commit that changes a documented table, and
after a hand edit of a dataset YAML. The OpenLineage files validate against the published OpenLineage JSON
schema in CI. Publishing with `publish = "repo"` uploads no `_model/` file to any wiki.

## Implementation notes (2026-12-11)

Decisions taken while building it, against the text above:

- **Who writes what.**
  - lakehouse-docs writes its part under its own `_model/` (`lakehouse_docs/twin.py`):
    - one YAML per bronze, silver, gold and other dataset;
    - `stm.csv`, the three registers and `ids.json`;
    - `openlineage/bronze.<table>.json` and `dbt.<model>.json`;
    - a manifest.
  - EKOS (`commands/docs_twin.rs`) copies each included generator's `_model/` except its manifest, and adds:
    - one `datasets/source.<table>.yaml` per in-scope source table (`docs-gen/src/estate/twin.rs`);
    - `coverage.json`;
    - the combined `manifest.json` (SHA-256 per file, `ledger_commit`, profile, generators).
  - Every dataset's `page:` is rewritten to its place in the composed tree, followed by the `doc_id` of the
    artifact that claims it. A dataset with no steward of its own gets the person `[docs] owners` names for that
    artifact.
- **Source datasets carry no classification.** The class of a source column is decided by lakehouse-docs (the
  approved masks); it is on the bronze dataset, whose `inputs` name the source column. Their registration status is
  `approved` when the scope review is signed off, else `candidate`. Gold datasets are `approved` (merged into the
  pipeline repository only by an approval), silver and bronze `recorded`.
- **OpenLineage.**
  - Each document is a RunEvent with `eventType: OTHER`, `eventTime` the epoch, and a `runId` that is a UUID v5
    of the job. The files are therefore byte-identical while the lineage is unchanged.
  - The `documentation` job facet and the lineage page say the lineage is design-time.
  - Facets used: `schema` 1-2-0, `columnLineage` 1-2-0 (`transformations` with `DIRECT` / `IDENTITY` or
    `TRANSFORMATION`), `jobType` 2-0-4 and `documentation` 1-1-0.
  - The schemas are vendored in `tools/lakehouse-docs/tests/fixtures/openlineage/` (OpenLineage `main` at
    `346b2c004f77`, Apache 2.0). `tests/test_twin.py` validates the event and each facet against its own
    schema.
  - The new workflow `.github/workflows/lakehouse-docs.yml` in ekos-lakehouse runs those tests. That repository
    had no CI before.
- **The choice** is `[docs.twin] publish` (`EkosConfig.docs.twin`), or `--twin` for one run.
  - Unset, a run at a terminal asks once and saves the answer with `toml_edit`, keeping comments.
  - A run with no terminal fails before writing anything. The message names the setting, `ekos docs twin`
    and the four options.
  - `ekos docs twin <choice>` (class admin) and `lakehouse docs twin --repo|--wiki|--both|--none` save it. The
    console's Documentation page has the four choices as actions, the two that publish with a confirmation, and
    shows the current choice.
- **Publishers.**
  - The default is `--twin skip`, and `load_tree` already ignores folders that start with `_`.
  - `lakehouse docs publish` passes `--twin attach` only for `wiki` and `both`. A test holds that `repo` and
    `none` never attach.
  - Confluence attaches the files to the top page as `model__<path with __>` and puts their content in that page's
    digest, so a changed file is re-sent. Azure DevOps uploads the same names as wiki attachments. GitHub writes them
    to `_model/` (or `_model-<prefix>`) in the wiki repository and refuses that folder when another tool wrote it.
- **`ekos docs check`** reads the generation record (`<state>/docs/data-project.json`). The record gained the
  choice, `ledger_commit` and one digest per source-table page.
  - **Ledger drift:** when the ledger commit differs, the estate is rebuilt and the digests compared. Each changed,
    gone or new table page is a finding. A commit that changed no documented table is only a note.
  - **Twin drift:** a hash mismatch, a listed file missing, a file the manifest does not list, or a dataset whose
    `page:` is not in the tree.
  - **Manual-section drift:** a backticked `table.column` or `schema.table.column` inside a manual section, whose
    table is a documented dataset that lacks that column. Only documented tables are checked; any other identifier
    is left alone.
  - **Coverage:** `(generated + approved) / total` of the Must artifacts, against `--min-must`.
  - `--json` gives the report; any finding exits 1. On iDempiere the check takes 0.15 s when the ledger has not
    moved.
- **`--live` moved to the extension.** EKOS cannot reach the lakehouse's start-of-run comparison.
  `ekos-lakehouse lakehouse docs check --live` adds one finding per change `changes::diff` reports between the
  deployed plan and a plan built from the live catalog. It builds that plan directly rather than through the sync
  path, which records capability facts, so a check writes nothing to the ledger. Its catalogue class is
  *external*: it reads the source.
- **After generating,** `lakehouse docs generate` runs the check, keeps the report in
  `<state>/lakehouse/docs/check.json`, and the Documentation page shows it as "Last check".

