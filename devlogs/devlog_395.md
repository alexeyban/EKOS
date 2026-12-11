# Devlog 395 — Solution architecture and operations documentation (RFC 0295)

**Date:** 2026-12-11
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

RFC 0295 is built. Almost all of it is lakehouse-docs (ekos-lakehouse devlog_52):
- source systems;
- the logical data flow, integration patterns, data lifecycle and consumers;
- C4 at three levels, drawn from the deployment files the project declares;
- deployment, security, the technology stack, NFRs and capacity;
- monitoring, a runbook per pipeline, backup and recovery, CI/CD.

ekos-lakehouse also gained `lakehouse runs --json`, the run history the runbooks and NFR page measure from.
EKOS switches the 17 profile entries to lakehouse-docs.

Checked on iDempiere composed with the Pagila fixture:
- Must coverage went from 13 to 20 of 20.
- 1,310 files, 39,996 links, 0 broken; a second run writes nothing.

On the local iDempiere demo (`idemsales`):
- The containers page draws all 8 services of the stack's compose file with their versions.
- Its ledger holds no recorded run, so its runbook and NFR page say nothing was measured yet.

---

## RFC 0295 — EKOS side

### Problem / motivation

17 of the profile's artifacts were `pending: RFC 0295`. Seven of them are must-haves: source systems, the data flow,
C4 L1–L3, security and the NFRs.

### What was built

| Component | Change |
|---|---|
| `docs-gen/profiles/data-project.yaml` | the 17 RFC 0295 artifacts filled by `lakehouse-docs`; `requires: [lakehouse-docs]` on all but DA-SRC and SA-C4-3 |
| `docs-gen/src/compose.rs` | the lakehouse page list extended; a test that the 17 are generated with lakehouse-docs and behave right without it |

### Decisions

- **DA-SRC and SA-C4-3 have no `requires`.**
  - Their `covers` match pages other generators write: the estate's `source/overview.md` and the curated
    `architecture/application/**`.
  - With `requires`, those artifacts would be "not applicable" without lakehouse-docs, and the composer would drop
    the pages they cover.
  - Without it, RFC 0296's rule applies: a covered page makes the artifact partial.

---

## Knowledge Captured

- **`requires` on an artifact with broad `covers` drops other generators' pages.** A not-applicable artifact is not
  rendered. Give `requires` only to artifacts whose covered pages all come from the generator they require.
- **The only local projects with a lakehouse have no run facts.** `idemsales`, `idempiere` and
  `idempiere-lakehouse` have empty `lakehouse runs` and `lakehouse status`. Any measured value on the demo needs a
  pipeline run with run reports first.
- **mermaid-cli is not on `PATH` here.** A cached copy is at
  `~/.npm/_npx/668c188756b835f3/node_modules/.bin/mmdc` (version 11.16). It renders `C4Context`, `C4Container` and
  `C4Component`.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/profiles/data-project.yaml` | RFC 0295 fills |
| `ekos/crates/docs-gen/src/compose.rs` | page list, test |
| `ekos/docs/rfcs/0295-solution-architecture-and-operations-docs.md` | status, implementation notes |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | RFC 0295 |
