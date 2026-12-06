# Devlog 375 — Talend / Pentaho → dbt with proof: the plan, RFC 0278, the corpus harness (S1)

**Date:** 2026-12-06
**PRs:** none (direct to `main`); ekos-lakehouse devlog_32
**Branch:** `main`

---

## Summary

The owner's plan for finishing the Talend / Pentaho → dbt translation, with proof by execution and a customer
evidence pack, is in the repository (`docs/plans/talend-pentaho-completion-plan.md`). RFC 0278 is its umbrella: it
records the owner's decisions, reserves RFCs 0279–0288 (one per slice), and specifies Phase 0, the corpus harness
every later slice is measured with. S1 built it: `tools/corpus-eval` in ekos-lakehouse, and in EKOS the corpus
mode of the Talend fixture scripts. The 6 Dec numbers reproduce (Talend 1 971 / 3 407, Pentaho PostgreSQL mode
2 495 / 5 920); reproducing them found three inconsistencies in the one-off harness and a fifth defect, D5.

---

## RFC 0278 — umbrella + Phase 0

### Problem / motivation
On 6 Dec a one-off harness measured the translators on 25 unseen public projects: safe but incomplete (58% of Talend
data components, 42% of Pentaho steps; 7 of 103 packages fail `dbt parse`; proof by execution for one Talend
fixture only). Nothing kept those numbers, so no later change could be held to them.

### What was built
| Part | Where |
|---|---|
| The plan, as Markdown | `docs/plans/talend-pentaho-completion-plan.md` (the embedded workflow diagram became a text line) |
| RFC 0278: decisions, numbers 0279–0288, principles, Phase 0 spec, result | `ekos/docs/rfcs/0278-etl-migration-completion.md` |
| `corpus-eval` crate, `corpus.toml`, `scoreboard.json`, `corpus-fetch.sh` | ekos-lakehouse (devlog_32 there) |
| `scripts/talend-fixtures.sh --corpus <corpus.toml>` | the 12 Talend corpus projects into `.local/talend-corpus/` |
| `scripts/talend-census.py --corpus` | `evals/talend/corpus-census.json`, with `job_items_anywhere` (job items by root element wherever they lie) |

### Decisions
- **Owner's answers recorded:** targets confirmed; verifier, data generator and evidence pack live in the lakehouse
  extension; a headless Talend build is an acceptable dependency; the pack carries the EKOS brand and a version stamp
  (one setting, so white-label stays possible); no customer estate yet.
- **The corpus census is computed by Python, not the Rust reader.** It is D4's oracle: the Packt Cookbook has
  0 jobs under `process/` and 79 by root element. An oracle written with the reader would agree with it by
  construction.
- **The `dbt parse` gate uses the lakehouse's own generated project, not stubs**, and the packages that fail today
  sit in a ratchet list that may only shrink.

---

## Knowledge Captured

- **Reproducing a number is the cheapest audit of how it was made.** The harness's Pentaho dbt check passed 9 / 13
  only because its stub `_groups.yml` defined `gold`. With the real project it is 7 / 13: Pentaho model YAML says
  `group: gold` and nothing the lakehouse generates defines it (D5, added to S2).
- The harness read different packages in its two Pentaho modes for tranSMART-ETL (a directory symlink followed by
  Rust's walk, not by `os.walk`), read only `assemblies/samples` of `pentaho-kettle` without saying so, and wrote
  Talend packages by label, so 8 overwrote each other.
- 13 of the 29 projects (9 of the 25 new ones) have no licence file at the pinned commit; GitHub's licence API
  answers for the default branch only, so `corpus.toml` records what the fetch script found at the commit.

---

## Files Changed

| File | Change summary |
|---|---|
| `docs/plans/talend-pentaho-completion-plan.md` | new: the plan |
| `ekos/docs/rfcs/0278-etl-migration-completion.md` | new: umbrella RFC, accepted, with the result |
| `scripts/talend-fixtures.sh` | `--corpus <corpus.toml>` |
| `scripts/talend-census.py` | `--corpus`, `job_items_anywhere` |
| `evals/talend/corpus-census.json` | new: counts for the 12 Talend corpus projects |
| `CLAUDE.md` | highest RFC 0278, 0279–0288 reserved |
| `TODO.md` | RFC 0278 slices |
