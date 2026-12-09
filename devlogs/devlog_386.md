# Devlog 386 — RFC 0288 Part A: `lakehouse migrate run`, the Migration tab, two public pilot packs (S12)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Slice S12 of the Talend/Pentaho completion plan (RFC 0278, plan Phase 5). The eight migration commands an
engineer chained by hand are one workflow, `lakehouse migrate run`. It resumes where it stopped and stops only
where a person has to act. The same steps show in `migrate status`, a console «Migration» tab and two read-only
MCP tools. A blocking question now stops its job's sign-off. The oVirt DWH and Kettle samples packs, produced by
the workflow, are public in ekos-lakehouse `docs/demos/`.

The owner chose a real MySQL sandbox for the third pilot, CCAFS, over a pack without proof. That makes S12 two
parts; Part B is next. All code is in ekos-lakehouse (devlog_43).

---

## RFC 0288 Part A

### Problem / motivation

Migrating a project meant chaining eight commands by hand, each with its own inputs: scan, assess, translate,
plan-verify, the sandbox runner, gen-inputs, verify and evidence. Nothing said where a project stood, what came
next, or which step waited for a person. The plan asks for one workflow, exposed in the CLI, the console and to
agents, and for public pilot packs.

### What was built

| Component | Where |
|---|---|
| `migrate status` / `migrate run`, steps derived from ledger + files, sub-steps as child processes, each step a `LakehouseRun` fact | lakehouse `migrate_cmd.rs` |
| Blocking questions stop sign-off; marked and counted in the pack | lakehouse `migration_cmd.rs`, `evidence.rs` |
| MCP `ekos_migration_status`, `ekos_migration_evidence` (read-only, scoped) | lakehouse `lib.rs` |
| Console «Migration» page | lakehouse `console.rs` |
| Pilot packs | lakehouse `docs/demos/` |
| RFC 0288 (accepted, decisions, Part A result) | `ekos/docs/rfcs/0288-migrate-run-and-pilot.md` |

### Decisions

- **The workflow keeps no state of its own.** Every step's state is computed from the facts and files that
  already exist, so it cannot drift from what the commands did. The `LakehouseRun` facts are history, not state.
- **Sub-steps are child processes of the same binary**, given `--home/--tenant/--project` or an absolute
  `--config`. The alternative was calling the commands' functions in process. Each sub-step then runs exactly as
  a person would run it, with its own run log and its own failure.
- **No sandbox start in Part A.** Starting the runner needs a run of that code to test it on. Part B runs the
  sandbox for CCAFS anyway, so the starter moves there rather than shipping untested.
- **Blocking (owner):** only sign-off is blocked. Verification is how an answer gets informed.
- **Pilots (owner):** published in ekos-lakehouse `docs/demos/`. CCAFS gets a MySQL sandbox (Part B).

---

## Knowledge Captured

- **The compiled model is stored compressed** (`ckm/model.json.zst`). «Is the ledger compiled» must test for
  `committed-manifest.json`, which only a successful `ekos commit` writes.
- **pentaho-kettle is under the Business Source License 1.1 at `a53f75e`.** The plan called the samples Apache
  2.0. The published pack has no source text and its README names the licence.
- **A Talend sandbox plan has no `TODO` markers.** A workflow cannot tell a reviewed plan from a fresh one, so the
  status asks for a review instead of claiming the plan is complete.

---

## Files Changed

| File | Change |
|---|---|
| `ekos/docs/rfcs/0288-migrate-run-and-pilot.md` | new: accepted, owner's decisions, Part A result |
| `TODO.md`, `CLAUDE.md`, `docs/generated/ekos-self-documentation.html` | S12 Part A done, Part B open, highest RFC 0288 |
