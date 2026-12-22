# Devlog 421 — ekos-govern P6.8 (first slice): quality scores computed from the pipeline's own checks (RFC 0318 §2–3)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

Every lakehouse table now has a quality score, and the score is computed, never asserted:

- **Rules** are the checks the pipeline already runs:
  - every dbt test on a silver or gold column;
  - every bronze reconciliation;
  - every mart reconciliation.
- **Results** come from the lakehouse's own run and reconciliation facts.
- **The score** is the severity-weighted share of rules that passed on the last run.
- **Two gates:**
  - a failed reconciliation, or a planted control that did not fire, makes a table *unverified*, and its number is
    then not a grade;
  - a table with no rule has *no score*.

**On Dolibarr:**

| Measure | Value |
| --- | --- |
| Rules | 3,188: 1,856 not_null, 422 relationships, 411 unique, 53 accepted_values, 440 bronze reconciliations, 6 mart reconciliations |
| Tables scored | all 883 lakehouse tables |
| Failing rules | 14, each with dbt's failing count: 13 orphan references and one accepted_values breach (`llx_webhook_target.trigger_codes`) |
| Bands | 6 silver tables in the warning band, the rest good |

**Two bugs were found on the way:**

- **One was mine, and caught before commit:** runs matched on the table alone.
- **One was in P6.4's asset model:** 440 silver tables were also counted as bronze.

---

## P6.8 slice 1

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/quality.rs` | `Rule` (id = UUID v5 of asset and check; dimension; severity; source; dbt test name; `active`), `facts` (run and reconciliation facts from the ledger), `rules`, `results` (each rule's last result: pass, fail with count, or not run, with its basis in words), `score` (weighted share; unverified and no-rules gates; band; worst five), `View`, `trend`, `facet` |
| Page facet `quality` | the score, every rule with its last result (failed first), and the trend over the last 10 runs. Quality left `not_yet`; only policies remain |
| `ekos-read::govern::quality` | every bronze, silver and gold table worst first (unverified, then by score), with the roll-up per domain; filters `domain`, `state`, `band`, `layer` |
| `ekos govern quality` | class read; prints the domains, then each scored table and its three worst rules |
| Cache | rules, run facts and reconciliation facts travel in `<state>/govern/assets.json` (`INDEX_VERSION` 13) |

### How a result is read

| Rule | Last result from | Pass | Fail | Not run |
| --- | --- | --- | --- | --- |
| dbt test | the model's latest run of **its layer**: silver or gold, matched on table and layer | the run is `ok` (the lakehouse marks a model ok only when it built and every test on it passed), or the run failed on other tests | the run's message names it: `<test>: Got N results…`; N is the failing count | the model did not build, so its tests did not run; or no run is recorded. Never counted as a pass |
| reconciliation | the table's latest reconciliation metric | `green`, with the planted control fired (or no rows to plant in) | `diverged`: fail and unverified | the control did not fire: fail and unverified ("agreement proves nothing") |
| mart reconciliation | the measure's latest `mart_reconcile` | `equal` | not equal: fail and unverified | — |

**Matching a failure to its rule:**

- A test name is `<check>_<model>_<column>`. Relationships and accepted_values tests add `__…` after it. Long names are
  cut by dbt at the end, so a prefix still matches: `…ref_dolibarr__llx_esta`.
- dbt marks both models of a relationships test failed, and the lakehouse writes the message on both. A failure counts
  against the model that declares the test. The referenced table's own tests still pass: `llx_user` and `llx_projet`
  stay good.

**Checked on Dolibarr:** every failing test named in the 17 latest failed silver runs lands on a rule. That is 26
entries: 14 the declaring models' own, 12 the referenced models' copies.

### Severity and bands

| Check | Dimension | Severity |
| --- | --- | --- |
| not_null | completeness | high (3) |
| unique | uniqueness | high (3) |
| accepted_values | validity | medium (2) |
| relationships | consistency | low (1): generated as warnings, so the load goes on |
| reconciliation | reconciliation | critical (4) |

**Bands:** good at 95 % or more, warning at 80 % or more, failing below. These are default thresholds; thresholds per
domain and for critical data elements are slice 2.

**Roll-up:** per domain over all its tables' rules. Both estates have no domains yet, so everything is
`(unassigned)`. Dolibarr is at 99.8 %: 3,174 of 3,188 passed.

### Bug 1 (mine, caught before commit): bronze loads read as silver test runs

- **The bug:** bronze and silver runs of one table share its run key (`dolibarr.llx_ecm_files`).
- **How it showed:** the first trend alternated 8/8 and 6/8. The "8/8" points were bronze loads.
- **Why it mattered:** latest-run selection had the same flaw. Whenever a bronze load came after the silver build,
  silver's failing tests would have read as passed.
- **The fix:**
  - each rule records the layer of the runs that test it, and a run is matched on table and layer;
  - `a_bronze_load_is_not_a_silver_test_run` fails if the layer is dropped from the key (checked).
- **The trend now:** 6 of 8 on every silver run of `llx_ecm_files` (two orphan `fk_user_*` references, 65 and 52
  rows).

### Bug 2 (P6.4): silver tables counted again as bronze

- **The bug:** the gold-duckdb dbt project declares the silver models as its own source, `silver_doli_dolibarr`. The
  asset index placed every dbt source under bronze. So each of Dolibarr's 440 silver tables also appeared as a bronze
  table, `lakehouse/bronze/silver_doli_dolibarr.dolibarr__llx_…`, with no rules.
- **The fix:** a dbt source that names a dbt model is now that model's asset. The declaration is kept as `also`, never
  dropped. Test: `a_source_that_names_a_model_is_that_model`.
- **The effect:** Dolibarr's lakehouse tables go from 1,323 to 883, and "tables without a rule" from 440 to 0. Labels
  are unchanged at 567: the phantom tables never matched a source name.

### Tests

| Test | Holds that |
| --- | --- |
| `rules_are_the_tests_and_reconciliations_the_pipeline_runs` | rule ids are stable |
| `a_planted_failing_row_fails_its_rule_and_moves_score_and_band` | the latest run decides; the score drops 1.0 → 4/7 and the band good → failing; the column's own score moves, its neighbour's does not |
| `a_relationships_failure_belongs_to_the_model_that_declares_it` | — |
| `a_model_that_did_not_build_has_tests_not_run_never_passed` | mutation-checked: counting it a pass fails the test |
| `without_the_planted_control_the_asset_is_unverified_whatever_its_pass_rate` | mutation-checked: a control that did not fire, counted as a pass, fails the test. Covers green with no control, diverged, a later unverified run, and no rows (not applicable) |
| `an_asset_with_no_rule_has_no_score` | — |
| `results_hold_counts_never_values_and_facts_are_read_from_the_ledger` | a result's keys are exactly `at, basis, failing, outcome, rule, run_id` |
| `a_bronze_load_is_not_a_silver_test_run` | — |
| e2e `quality_has_no_score_without_rules_and_the_page_says_so` | TPC-DS (no lakehouse) has 0 rules, no score, and never a made-up 100 % |

### Not in this slice

- **Steward-authored rules** (`govern/rules/*.yaml`, the closed set `pattern`, `range`, `freshness`, `sql`), compiled
  into the pipeline's tests by `lakehouse generate` and made active by the owner (human-only). This crosses into
  ekos-lakehouse.
- **Per-test result facts.** A run fact records the model's status and the failing tests, not every test it ran, so a
  pass is read from `ok`. RFC 0318 §2.2 step 3 wants one fact per rule per run: lakehouse `record_dbt_results` should
  write them from `run_results.json`.
- **`DQ-nnn` ids from lakehouse-docs' register (G11).** Rules have their own stable ids for now.
- **Thresholds per domain, critical data elements, alerts** (scenario 4), and the product roll-up (P6.9).
- **iDempiere:** its EKOS project holds no lakehouse pipeline, so it has no rules. The run (154 s, debug build)
  reported 0 rules and 0 tables, not a score.

---

## Knowledge Captured

- **Two kinds of lakehouse fact:**
  - `LakehouseRun` facts are keyed by `(table, layer, run_id)`, and `table` is the same for bronze and silver
    (`owner.table`). Gold's is `gold.<mart>`.
  - Reconciliation `LakehouseMetric`s carry `verdict` (`green`, `diverged`, `unverified`) and `control_fired`. A null
    `control_fired` means no rows to plant in, not a failure.
- **A failed silver run's message** is `<test unique-id's name>: <dbt message>` joined with `"; "`. The failing count
  is dbt's "Got N results". A run that failed to build has a message that names no test.
- **dbt status `warn` counts as a failure** in the lakehouse's `dbt_results`, in both dbt and the native engine
  (`lake-run` writes `warn`). That is why relationships tests, generated with severity `warn`, fail the model's run.
- **A gold-duckdb project re-declares silver models as a dbt source.** Any reader of dbt `source` objects must not
  take every source for bronze.
- **`INDEX_VERSION` must move whenever anything in the cached index changes shape**, rules included. The first
  Dolibarr rerun read old rules without a layer and reported every test "not run".

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/quality.rs`, `facets.rs`, `lib.rs` | quality rules, results, scores; page facet |
| `ekos/crates/govern/src/assets.rs` | a dbt source naming a model is that model |
| `ekos/crates/govern/tests/quality.rs`, `assets.rs` | tests |
| `ekos/crates/read/src/govern.rs` | rules and facts in the cache; `quality`; facet; `INDEX_VERSION` 13 |
| `ekos/crates/cli/src/commands/govern.rs`, `app.rs`, `catalogue.rs` | `ekos govern quality` |
| `ekos/crates/cli/tests/govern_e2e.rs` | quality with no rules |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | quality |
