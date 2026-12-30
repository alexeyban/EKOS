# Devlog 447 — v1.9.1: the PII name rule, Ask under `/bi`, the Superset image pin

**Date:** 2026-12-29
**PRs:** none (pushed to `main`; ekos-superset `6af273b772` + `63de53c48f` pushed to `studio`)
**Branch:** main

---

## Summary

The rule that classifies a column by its name missed `ssn` and `dob` in camelCase and run-together names
(`CustomerSSN`, `EMPLOYEESSN`, `PATIENTDOB`). A profile of a live database therefore kept the smallest and
largest value of such a column, in a ledger that cannot delete. The rule is fixed and measured against the
published 1.9.0 binary on a live PostgreSQL. The Ask page of ekos-superset now works under `/bi`, including
its dashboard link, with a browser check that asks a question through the console's proxy. Version 1.9.1
carries both, the new Superset image and the per-target checksums that were already on `main`.

---

## The PII name rule (`d992732c`)

### Problem / motivation

`ekos_common::pii::fragment_matches` gave a fragment of up to three letters a class only when it was a whole
word between separators. That was the fix for `ss_net_profit` (devlog_420), and it was too narrow: a name that
runs the fragment together with another word had no class. Every caller that suppresses values asks this rule.

### What was built

| Piece | Change |
|---|---|
| `pii::words_of` | the words of a name as written: split at separators and camelCase boundaries (`SSNNumber` is `ssn`, `number`), digits trimmed from both ends |
| `pii::fragment_matches` | a short fragment matches a word that starts or ends with it; the whole-word test on the lower-cased name stays |
| `review.rs::CACHE_VERSION` 6, `read/govern.rs::INDEX_VERSION` 21 | the review cache and the governance index are rebuilt |

### Implementation details worth remembering

- The split needs the name **before** lower-casing; `classify_name` lower-cased first and lost the boundaries.
- The old whole-word test stays because the camelCase split can take a class away: `sSN` splits as `s`, `sn`.
- Long fragments and the run-together match are unchanged.

### What was measured

- Three versions of the rule (v1.8.3, v1.9.0, new) over 4,120 iDempiere column names as written and in upper
  case, Dolibarr's table scripts and the test fixtures: **no name differs from 1.9.0**. Neither estate has a
  column of the missed shape. Against 1.8.3 only coincidences across words lost a class (`Classname`,
  `ProcessName`, `IsSuppressNull`, `I_BankStatement_ID` as `iban`, `Invoice_MailText_ID` as `email`), all of
  them already dropped in 1.9.0.
- PostgreSQL 16, one table with synthetic numbers and dates, `profile = "p2"`, the pipeline and
  `ekos profile run`. The published 1.9.0 binary wrote the bounds of `PATIENTDOB`, `EMPLOYEESSN`,
  `CustomerSSN`, `EmployeeDOB` and `ssn1` into artifacts, the compiled model and the ledger, and its PII review
  had 1 item. The fixed build wrote none, and its review has 6. Controls in both builds: the bounds of an
  ordinary date column are present, those of `customer_ssn` absent.

### Decisions

- Start **or** end of a word, wider than the TODO's "end of all-caps names": `SSNNUMBER` is covered. `ISSN` now
  has a class; a false positive costs a downgrade, a miss costs a rebuilt workspace.
- `REVIEW_VERSION` was not bumped: it is part of every sign-off's digest and would outdate every subject. A PII
  sign-off becomes outdated on its own where a new item appears.
- No recovery or semantic pass caches the rule's result (live sources run outside the build fingerprint, and a
  new read is a new artifact), so no pass version moved.

---

## Ask under `/bi` (ekos-superset `studio`)

### Problem / motivation

devlog_446 recorded the defect and a local fix for the page's three requests. The "Open dashboard" link was
still built from the site root: the service returns `/superset/dashboard/<id>/`, and the page used it as `href`.

### What was built

| Piece | Change |
|---|---|
| `templates/ekos_ai/ask.html` | requests from `request.script_root` (`6af273b772`); the link is `root + r.url` (`63de53c48f`) |
| `tests/test_templates.py` | no `fetch("/…")`; the page adds the root to a server path, and the server does not |
| `scripts/ask-check.py` | Playwright: asks on a running instance, fails when a request or the link leaves the app root |
| Image | `ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.33`, `sha256:1189cd165dc2a342463f6b8c67d553a4600dba54f170009bff33710290fdc0a8` |

### Decisions

- The prefix is added in the page, not in `service.py` or `bundle.py`: the bundle and ekos-lakehouse read the
  address as a path inside Superset, the form Superset's own API uses.

### What was measured

A local stack on copies of the Dolibarr demo's Superset data, the model a local `qwen2.5-coder:3b`: under `/bi`
behind the console and at the site root, Answer with SQL, Build a dashboard (the model built one) and the link
passed. Against `6.1.0-ekos.32` under `/bi` the check fails on every request. 206 package tests pass in the image.

---

## Release 1.9.1

- Version in the workspace, the desktop app, the four lock files and `docs/REFERENCE.md`.
- `studio-set.toml`: Superset `6.1.0-ekos.33` with its digest, and **EKOS itself 1.9.1** (`version`, image tag).
  The plan listed only the Superset pin; left at 1.9.0, a Studio server install from 1.9.1 would have started
  the console image with the defect. `deploy/studio/*` regenerated, `deploy/helm/ekos/values.yaml` moved.
- `studio_upgrade.rs` tests: `.32` meant "the built-in set's image" everywhere and is now `.33`; `.31` and
  `.30` are the earlier sets of the fixtures and stay.
- Published 2026-12-29: tag `v1.9.1` on `76063403`, 16 assets + `SHA256SUMS` (every checksum checked after
  download), `ekos` and `ekos-bin` 1.9.1 on PyPI, image `ghcr.io/alexeyban/ekos:1.9.1`
  (`sha256:7362995a5652d84fb96f2d794865c081ce6044b56aeaa48aa4b2b3d1776c93d8`). The macOS jobs were cancelled
  three times for lack of a runner ("not acquired by Runner of type hosted"); `gh run rerun <id> --failed`
  four attempts in all, no job failed for a real reason.

---

## Known issues

### v1.9.0 and earlier — fixed in v1.9.1

- **The PII name rule** gave no class to a column whose name runs `SSN` or `DOB` together with another word
  (`CustomerSSN`, `EMPLOYEESSN`, `PATIENTDOB`, `ssn1`). For a number or date column with such a name, a profile
  of a live database could keep the column's smallest and largest value in the artifacts, the compiled model
  and the ledger, and the PII review did not list the column. What to do: the v1.9.1 section of
  `CHANGELOG.md` (upgrade, re-open the PII review, rebuild a workspace that profiled such a column).
- **Ask (AI) under `/bi`** in EKOS Studio: every question ended in "Request failed" with image
  `6.1.0-ekos.32`. Fixed in `6.1.0-ekos.33`, which the 1.9.1 set pins.

### v1.9.1 — open

- `ShipAddress` and similar names are labelled as an IP address (`ip` + `address` across a word boundary).
- A lower-cased camelCase name with the fragment in a middle word (`customerssnhash`) has no class.
  Both are `TODO.md` item 1a.
- Under `/bi` the Superset logo image is broken (seen in the Ask check, not investigated).
- **RUSTSEC-2026-0736, `html2text` 0.17.1** ("unfiltered terminal output", fixed in 0.17.5). The advisory was
  published on 2026-12-30, a day after the release, so the v1.9.1 binaries, wheels and image carry 0.17.1. The
  crate is used only by the `localdocs` connector, to turn an HTML document into text. `main` has 0.17.5 since
  the commit after this devlog (lock files only: `ekos/Cargo.lock`, `tests/integration/Cargo.lock`); the fix
  reaches users with the next release.

---

## Knowledge Captured

- **A name rule that lower-cases first cannot see camelCase.** Split, then lower-case.
- **Check a suppression rule against the published binary, not only by unit test.** The proof here is a ledger
  that 1.9.0 wrote with values in it. Read every zstd frame, and keep a control that must be found.
- **The Studio set pins EKOS's own version.** A release bump has to move `[components.ekos]` and
  `studio.rs`'s test with it; the 1.9.0 bump did not need to, because the set already said 1.9.0.
- **`ShipAddress` is labelled an IP address** (`ipaddr` inside `shipaddress`). Suppressed either way; the label
  is wrong. Open.
- **A camelCase name an engine folded to lower case** (`customerssnhash`) has no boundaries left: a fragment
  in a middle word is not matched.
- **`mcp.sh start … | tail` never returns**: the server's wrapper keeps the pipe open. Redirect to a file.
- **`uv run pytest` in ekos-superset creates `uv.lock` and `.venv`**; its tests run in the built image.
- The image's digest in the set is the one `docker image inspect` shows after a pull (`RepoDigests`).
- **A markdown-only push can turn Audit red**: `audit.yml` reads the advisory database of the day. Look at
  the advisory's date before looking for a cause in the commit.
- **A full `/mnt/discd` shows as rustc crashes** ("IO failure on output stream", `core.*` files in `ekos/`),
  not as a clear error. The debug cache in `ekos-target` had grown to 259 GB; `cargo clean` there.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/common/src/pii.rs` | `words_of`, the word-edge rule, tests |
| `ekos/crates/cli/src/commands/review.rs`, `ekos/crates/read/src/govern.rs` | cache versions |
| `ekos/crates/cli/studio/studio-set.toml`, `deploy/studio/*`, `deploy/helm/ekos/values.yaml` | Superset `6.1.0-ekos.33`, EKOS 1.9.1 |
| `ekos/crates/cli/src/commands/studio.rs`, `studio_upgrade.rs` | tests follow the set |
| `ekos/Cargo.toml`, `desktop/src-tauri/*`, four `Cargo.lock`, `docs/REFERENCE.md` | version 1.9.1 |
| `CHANGELOG.md`, `TODO.md`, `CLAUDE.md` | the release's notes |
