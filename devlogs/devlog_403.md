# Devlog 403 — What recording the "EKOS + AI" docs video found: lead-ins, connectives, a rewrite per run, narration from the lakehouse

**Date:** 2026-12-14
**PRs:** — (direct to main)
**Branch:** main

---

## Summary

A narrated demo video of the data-project documentation (Pagila lakehouse, local llama3 narration) was recorded
from a fresh run. Recording found four things; three are fixed here and one is an open design limit:
a model's lead-in line survived the claim check by riding on the next cited sentence; removing an uncited
sentence could leave the kept one opening with "Additionally,"; `guide/attention.md` was rewritten (same
bytes) on every `docs generate`; and `lakehouse docs generate` could not narrate, so a narrated run had to call
`ekos docs generate` directly — which lacks the lakehouse's own `iceberg.*` exclusion and documented bronze as
source. The open limit: the check verifies citations, not meaning ("payments made to customers" was cited).

---

## The fixes

### Problem / motivation
- llama3 answered "Here is the plain English documentation:\n\nThe Payment table … [F1]." The splitter ended
  sentences only at `.`/`!`/`?`, so the lead-in and the first real sentence were one sentence, which cited F1.
- Film: only the third of three sentences cited a fact; the page became "Additionally, every film must be …".
- `write_files` wrote the attention page with its `TO_FILL_MARK` placeholder (≠ disk, so "written"), then
  `fill_attention` rewrote it with the text it had before: "1 written, 287 unchanged" on every unchanged run.
- `lakehouse docs generate` called `docs_project::generate(…, None)`; narration was only on the EKOS command.

### What was built
| Component | Change |
|---|---|
| `docs-gen/src/narrate.rs` | `sentences` splits into paragraphs at blank lines first (`paragraphs`, lines joined), then sentences; `check` tracks whether the previous sentence was kept and, after a gap, `without_connective` drops "Additionally,/Also,/Furthermore,/Moreover,/In addition,/Besides," and upper-cases the next letter. Tests `a_lead_in_line_is_its_own_sentence`, `a_connective_left_without_its_sentence_goes` |
| `cli/src/commands/docs_estate.rs` | `write_files_with(out, files, markers, finish)`: every page's final text (manual sections carried over, settled) is computed first, `finish` runs over them, then compare-and-write; `write_files` = `write_files_with(…, \|_\| {})` |
| `cli/src/commands/docs_project.rs` | `fill_attention` is pure over the settled pages (was: read the written tree, rewrite the file); test `a_second_run_rewrites_no_page_the_attention_page_included` |
| ekos-lakehouse `lakehouse docs generate` | `--narrate`, `--allow-metered` (requires `--narrate`) → `docs_project::generate_with(…, Some(Narration))` with the same `estate_config` (target catalog excluded) |

### Decisions
- Connectives are dropped only after a removed sentence (or at the start): "Also, …" after a kept sentence is
  the model's own prose and stays. The list is additive connectives only — "However" changes meaning.
- Cached answers are re-checked on every run, so these fixes apply to existing caches without a model call.

---

## Knowledge Captured
- The claim check is a citation check. A cited sentence can still say the opposite of its fact; narrated
  blocks stay `drafted` for that reason. Logged as an open TODO.
- `lakehouse docs check --live` compares the source with the pipeline's deployed plan (`lakehouse.lock.json`),
  not with the pages: after a recompile and regenerate it still reports a new column until the pipeline is
  re-planned. Correct, but the help text says "documented physical model".
- Calling `ekos docs generate --layout data-project` by hand in a lakehouse project needs `[docs-estate]
  exclude = ["iceberg.*"]`; `lakehouse docs generate` adds it itself.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/src/narrate.rs` | paragraph-aware sentences, dangling connective dropped, 2 tests |
| `ekos/crates/cli/src/commands/docs_estate.rs` | `write_files_with` (finish hook before compare/write) |
| `ekos/crates/cli/src/commands/docs_project.rs` | pure `fill_attention`, second-run test |
| `TODO.md`, `CLAUDE.md` | follow-ups; devlog number |
