# Devlog 396 — Machine-readable documentation twin and `ekos docs check` (RFC 0297)

**Date:** 2026-12-11
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

RFC 0297 is built. It is the last of the data-project series (RFC 0292–0297).

- **The twin.** `--layout data-project` now writes `_model/` beside the pages. It holds:
  - datasets with ISO/IEC 11179 fields;
  - the source-to-target mapping as CSV;
  - the rule registers, ids and coverage;
  - design-time OpenLineage documents;
  - a manifest of hashes.
- **The choice.** Where the twin goes must be chosen first, as `[docs.twin] publish`. Nothing is written before
  that.
- **`ekos docs check`** reports:
  - pages whose tables changed since generation;
  - hand-edited twin files;
  - manual sections naming columns that are gone;
  - low Must coverage.

ekos-lakehouse (devlog_53):
- writes its part of the twin;
- validates the OpenLineage files against the published schemas, in a new CI workflow;
- adds `--twin attach|skip` to the three publishers;
- runs the check after generating.

Checked on iDempiere composed with the Pagila fixture:
- 913 twin files; a rerun writes nothing;
- `docs check` passes in 0.15 s, and fails with exit 1 on a hand-edited dataset;
- 17 OpenLineage files, 0 invalid;
- 39,996 links, 0 broken.

---

## RFC 0297 — EKOS side

### What was built

| Component | Change |
|---|---|
| `compiler-core/src/config.rs` | `[docs.twin] publish` → `DocsTwinConfig` / `TwinPublish` (repo, wiki, both, none; `meaning`, `writes`, `to_wiki`) |
| `docs-gen/src/estate/twin.rs` (new) | `datasets`: one YAML per in-scope source table + a FNV digest of what its page shows (columns, keys, checks, description, foreign keys) |
| `cli/src/commands/docs_twin.rs` (new) | `resolve` (flag, config, terminal question saved with `toml_edit`, else refuse), `set`, `files` (includes' `_model/` + source datasets + coverage + manifest, `page:` → composed path + `doc_id` + steward), `write` (changed files only; removes only what the old manifest listed) |
| `cli/src/commands/docs_check.rs` (new) | ledger, twin, manual-section and coverage checks; `Report` with `--json`; exit 1 on findings |
| `cli/src/commands/docs_project.rs` | `generate(…, twin)`; the record gains `twin`, `ledger_commit`, `digests`; `ledger_commit()` and `page_digests()` shared with the check |
| `cli/src/commands/docs_estate.rs` | `EstateRun.twin` |
| `cli/src/app.rs`, `catalogue.rs` | `docs generate --twin`, `docs check` (read), `docs twin` (admin) |
| `cli/tests/docs_project_e2e.rs` | the RFC's "Done when" end to end (see below); the other tests pass `--twin repo` |

### Implementation details worth remembering

- **The end-to-end test** (`docs_check_passes_fresh_and_fails_on_each_kind_of_drift`) covers each case:
  - a run without a choice is refused and writes nothing;
  - after `docs twin repo` the check passes;
  - a hand edit of `datasets/source.store.yaml` fails it, and regenerating clears it;
  - a manual section naming `store.s_no_such_column` fails it;
  - a column added to `store` in the DDL, followed by a recompile, fails it with `store.md: its table changed`;
  - `--twin none` removes the twin and the check then looks at the ledger only.
- **The ledger commit** is the first 12 hex digits of the SHA-256 of the committed manifest, as before. The check
  rebuilds the estate only when that differs.

### Decisions

- **Page digests, not object ids.**
  - Ids and evidence ids can change on a recompile that changes nothing a reader sees.
  - The digest covers only what the page shows. So a commit that changed no documented table is a note, not a
    finding.
- **`--live` is on the extension's command.** EKOS cannot run the lakehouse's live schema comparison.
- **The choice blocks non-interactive runs.**
  - The RFC asks that nothing leaves the repository before the user has chosen.
  - The lakehouse console's Generate fails with the setting's name until one of the four choice actions is used.

---

## Knowledge Captured

- **The composer skips `_` folders.** That is why each generator's `_model/` reaches the composed tree only through
  `docs_twin::files`, which reads `<include>/_model/` explicitly.
- **Saving the choice keeps the rest of `ekos.toml`.** `toml_edit` keeps comments and the `[docs] owners` already
  there, and the edited text is parsed as an `EkosConfig` before it is written (unit test
  `the_choice_is_saved_without_touching_the_rest`).
- **A twin file must be byte-identical on a rerun.** On its first run, lakehouse-docs wrote `ids.json` in insertion
  order; read back from disk the order was sorted, so the second run rewrote it. Write it with sorted keys.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/compiler-core/src/{config,lib}.rs` | `[docs.twin]` |
| `ekos/crates/docs-gen/src/estate.rs`, `estate/twin.rs` | source datasets and page digests |
| `ekos/crates/cli/src/commands/{docs_twin,docs_check}.rs` | new |
| `ekos/crates/cli/src/commands/{docs_project,docs_estate,catalogue,mod}.rs`, `app.rs` | wiring |
| `ekos/crates/cli/tests/docs_project_e2e.rs` | end-to-end test |
| `ekos/docs/rfcs/0297-docs-machine-twin-and-check.md` | status, implementation notes |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | RFC 0297 |
