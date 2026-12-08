# Devlog 379 — `etl-verify`: one verifier, generated test data, a mutation check (RFC 0281, S5)

**Date:** 2026-12-08
**PRs:** none (direct to `main`); code in ekos-lakehouse (devlog_36)
**Branch:** `main`

---

## Summary

Slice S5 of RFC 0278. Only Talend could be checked by running it (RFC 0268 phase 3), and a pass said less than it
looked: the comparer sat inside the Talend translator, a difference did not say which column, there was no
tolerance, and nothing measured whether the input rows could tell a right model from a wrong one. RFC 0281
(accepted) moves the comparer to an engine-neutral `etl-verify` crate in ekos-lakehouse and adds per-column
differences, explicit tolerances, a mutation check and a test-data generator built from the relational IR. No EKOS
code changed. This repository holds the RFC, TODO, CLAUDE.md and the capabilities page.

---

## RFC 0281 — `etl-verify`

### Problem / motivation

Fixture B verified equal on three gold models, but its input data had never been tested against a wrong model. S6
(Pentaho runner) and S8 (Talend on Linux) need the comparer without depending on the Talend translator.

### What was built

See lakehouse devlog_36 for the table. In short: `etl-verify` (`files`, `compare`, `mutate`, `generate`,
`report`), `lakehouse talend verify --decimals --fraction-digits --no-mutants`, `lakehouse talend gen-inputs`,
`scripts/talend-sandbox/gen-inputs.sh`.

### Results

| | Own inputs | Generated inputs |
|---|---|---|
| Fixture B run 1 | 3 equal, control passed: same report as the old code | 3 equal, control passed |
| Rows | 2 192 · 3 · 3 | 2 192 · 5 · 5 |
| Mutation score | 8 / 11 | 8 / 11, the same survivors |

The survivors are structural. The snapshot flag's `ELSE 0` needs a closed version, which only a second run
produces. The calendar's `coalesce` never sees a null, because the job generates its own dates.

### Implementation details worth remembering

- "Unchanged" was proved against the previous commit's binary, built in a `git worktree`, on the saved run: the
  JSON diff was empty apart from the documented renames (`talend_*` → `legacy_*`) and the new fields.
- The first two runs gave the same mutants different ids. The hash covered SQL naming the run's random Trino
  schemas. Fixed (`mutate::check(…, volatile, …)`) and tested. The RFC's Result section records it.
- `US-ASCII` file components (fixtures D, E) are now read and written. Java's decoder replaces an unmappable byte
  with U+FFFD rather than failing.

### Decisions

Reasons for surviving mutants are a person's file (`<pkg>.mutation-reasons.json`). None were written for fixture B
in this session, because the person decides whether "needs a second run" is an acceptable reason.

---

## Knowledge Captured

- **The `ekos-sandbox` libvirt network does not autostart.** After a host reboot the runner fails with
  "network 'ekos-sandbox' is not active". `virsh -c qemu:///system net-start ekos-sandbox` restores it, and it
  stays isolated (no `<forward>`).
- **A stable id must not hash anything the run invents** (schema prefixes, temp names, times). Test it with two
  different prefixes.
- **Generated inputs add rows, not necessarily kills.** Before blaming the generator for a survivor, check where
  the mutated value comes from.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0281-etl-verify.md` | new; accepted, with its result |
| `TODO.md` | S5 ticked; follow-ups |
| `CLAUDE.md` | highest RFC 0281 |
| `docs/generated/ekos-self-documentation.html` | the verifier's per-column report, tolerances, mutation check, generated inputs |
| `devlogs/devlog_379.md` | this |
