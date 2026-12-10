# RFC 0297: Machine-readable documentation twin, OpenLineage export and `ekos docs check`

**Status:** Accepted (2026-12-10, owner: "start work"; proposed 2026-12-08 as 0286, renumbered — 0281–0286 were taken by the ETL-verify series)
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
