# Devlog 389 — Talend `migrate run --sandbox` with generated data (RFC 0290)

**Date:** 2026-12-10
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

A Talend project that ships no data now runs end to end from one command, as Pentaho already did
(RFC 0288 Part B). With `"data": "generated"` in its sandbox plan, `lakehouse migrate run talend
<project> --sandbox <scripts>`:
- reads the sandbox databases' catalog;
- writes a project root with generated inputs and tables;
- runs the jobs, verifies the run and writes the pack.

oVirt DWH went from an empty workspace to its pack in one call, with the same verify result as the
hand-made `ovirt-r11`. Code in ekos-lakehouse `d0a9631` (devlog_46).

---

## RFC 0290 — generated data for the Talend sandbox

### Problem / motivation

`ovirt-r11` took three manual steps: `run.py --catalog`, `gen-inputs.sh … --create-in engine`, and
`run.py` on the new root. `migrate run --sandbox` for Talend ran only the last one, on the project's
own root. The logic for "a root with generated inputs" lived in a shell script with two embedded
Python programs.

### What was built

| Component | Where |
|---|---|
| `talend gen-inputs --plan --root`: the generated root and its rewritten plan; `gen-inputs.sh` calls it | lakehouse `talend_cmd.rs` |
| `migrate run --sandbox`, Talend with generated data: catalog → generated root → runner → verify → pack | lakehouse `migrate_cmd.rs` |
| Plan value `create_in` (proposed as null by `plan-verify`); `ovirt.json` sets `data`, `create_in` | lakehouse `talend_plan.rs`, `scripts/talend-sandbox/ovirt.json` |
| Runner root = the observed directory that holds the project | lakehouse `migrate_cmd.rs` |
| RFC | `ekos/docs/rfcs/0290-talend-sandbox-with-generated-data.md` |

### Results

| Check | Result |
|---|---|
| oVirt, empty workspace, one call | 0 equal, 0 differ, 90 not verified; 77 models built, 19 failed; 0 of 16 proven, as `ovirt-r11` |
| oVirt root and fixture B root, new code vs the old script | byte-identical files; equal plans |
| Lakehouse tests | 586 pass; clippy, fmt clean |

### Decisions

- The rule moved into Rust, and the script calls it. It now exists in one place.
- `create_in` is stated in the plan. The project cannot say where an external system's views should
  live, so nothing guesses it.

---

## Knowledge Captured

- **A Talend runner's root is the repository, not the project directory.** Plans name setup scripts
  and generated Java relative to the observed directory that holds the project. The workflow's
  `--sandbox` path had never run on oVirt, and it failed on the first try.
- **`serde_json` `value["k"]` used mutably inserts `"k": null`.** Use `get_mut`.
- **Generated data alone proves nothing for oVirt.** All 90 tables are blocked by translation gaps:
  - two writers of one table;
  - a run-time date;
  - `tLogCatcher` and `tJDBCSP`;
  - an ambiguous lookup column.
  Closing them is RFC 0284's follow-up list. Two writers is the largest group.

---

## Files Changed

| File | Change |
|---|---|
| `ekos/docs/rfcs/0290-talend-sandbox-with-generated-data.md` | new RFC with result |
| `devlogs/devlog_389.md` | this |
| `TODO.md` | RFC 0290 ticked; RFC 0288 follow-up narrowed |
| `CLAUDE.md` | highest RFC 0290; crate-map note |
| `docs/generated/ekos-self-documentation.html` | new paragraph |
