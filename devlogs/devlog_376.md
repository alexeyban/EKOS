# Devlog 376 — Talend job items wherever they lie; RFC 0278 S2 amendments

**Date:** 2026-12-07
**PRs:** none (direct to `main`); ekos-lakehouse devlog_33
**Branch:** `main`

---

## Summary

Slice S2 of the Talend / Pentaho completion plan (RFC 0278). EKOS's part is defect D4: the Talend reader looked
for jobs only under `process/`, so a flattened export (Packt's *Talend Open Studio Cookbook*) read as 0 jobs with
no diagnostic. An `.item` outside every repository folder is now read by its root element. The slice's design is
four RFC amendments: 0204 (D1, D5, the Pentaho «no input» message), 0264 (D4), 0268 (D2, D3), 0278 (`compare`
after a package starts parsing). With the lakehouse half (devlog_33 there), all 125 corpus packages pass
`dbt parse` and the corpus scoreboard has no regression.

| Number (corpus scoreboard) | S1 | S2 |
|---|---|---|
| Talend translated / components | 1 971 / 3 407 | 2 048 / 3 520 |
| `dbt parse` Talend · Pentaho pg · Pentaho | 95/99 · 7/13 · 8/13 | 99/99 · 13/13 · 13/13 |
| Cookbook jobs | 0 (79 only re-laid by the harness) | 79 from its own layout |

---

## D4 — job items outside `process/` (`ekos-talend`)

### What was built

| Part | What |
|---|---|
| `Role::Unplaced` (`"unplaced"`, text kept) | an `.item` whose path matches no repository folder |
| `job::process_root` | `ProcessType` → job, `JobletProcess` (bare or in `xmi:XMI`) → joblet, else `None` (counted `not_read["unplaced"]`) |
| folder | the item's directory as written; `mark_latest` keys an unplaced job by folder + id, so copies of one job in two chapters stay two jobs |
| `TALEND007` | items present, 0 jobs and 0 joblets read |
| `tests/corpus_census.rs` (gated, `EKOS_TALEND_CORPUS`) | every corpus project's distinct jobs equal `evals/talend/corpus-census.json`'s `job_items_anywhere.jobs` |

### Decisions

- Known folders keep their path rule (a `ProcessType` under `process_mr/` stays out of scope), so no existing
  fixture count moved; fixtures A–E and the recovery tests are unchanged.
- The folder ignores what `.properties` remembers: the Cookbook's chapter copies share ids, and as versions of one
  job only one would be "latest".
- Zip exports needed nothing: read in place since phase 1; the Cookbook's zip holds data files only.

---

## Knowledge Captured

- Besides the Cookbook, two AODN workspaces (ANFOG_DM, ANFOG_RT) keep job items outside `process/`: 25 more jobs,
  78 more translated components on the scoreboard.
- **`ANTHROPIC_API_KEY` in the shell turns `crates/cli/tests/run_log.rs` red** (`recover` makes one real, paid
  model call; the test asserts 0). CI has no key, so it is green there. Run local suites with
  `env -u ANTHROPIC_API_KEY -u OPENCODE_API_KEY`. The test should clear provider keys itself (not done).
- SonarCloud on `172e8930`: 0 new issues; the gate stays red on new_coverage 79.3 %, unchanged since RFC 0277.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/talend/src/{lib,job}.rs` | `Role::Unplaced`, `process_root`, `TALEND007`, latest key, tests |
| `ekos/crates/talend/tests/corpus_census.rs` | new gated corpus test |
| `ekos/docs/rfcs/0204, 0264, 0268, 0278` | S2 amendments (accepted 2026-12-07) |
| `CLAUDE.md`, `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | D4, the shared cascade, S2 ticked |
