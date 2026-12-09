# Devlog 385 — RFC 0287: verification runs in the ledger and the customer evidence pack (S11)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Slice S11 of the Talend/Pentaho completion plan (RFC 0278: Phase 3.7 and Phase 4). Proof by execution was in a
JSON file in the state directory. It is now a ledger fact, `VerificationRun`, and a customer pack is written from
the facts alone.
- **The pack:** `lakehouse migration evidence` writes one self-contained HTML page and a JSON file, in ten
  sections from a verdict per job to sign-off.
- **The rule:** it never calls a job proven without a passing run and control.
- **Decisions:** two human-only commands record an engineer's answer and a person's sign-off.
- **Packs:** oVirt DWH (the exit check, 0 of 16 jobs proven, each with its reason), fixture B (1 of 14), Packt
  (3 of 49) and the Kettle samples (11 of 127). Each is byte-identical on a second run.

EKOS gained two registry rows; the code is in ekos-lakehouse (devlog_42).

---

## RFC 0287

### Problem / motivation

The plan promises a pack an architect, a data owner and an auditor can each read without EKOS, where every
statement has a source fact and a hash, and the same ledger gives the same bytes. Nothing tied a verification run
to its job, translation, inputs or tool versions. Nothing stopped a «verified» label without a passing run. And no
engineer's answer or sign-off was recorded anywhere.

### What was built

| Component | Where |
|---|---|
| Registry rows `VerificationRun`, `TalendTranslation` (structurally keyed); `ekos.ttl` regenerated | EKOS `kir/src/custom_kinds.rs`, `rdf-gen/ekos.ttl` |
| `VerificationRun` facts from both verify commands; dbt's compared rows hashed in the harness | lakehouse `migration_facts.rs`, `verify_run.rs` |
| `TalendTranslation` facts from `talend translate` and `verify` | lakehouse `migration_facts.rs`, `talend_cmd.rs` |
| `lakehouse migration answer / sign-off` (class `review`) → `LakehouseApproval` records | lakehouse `migration_cmd.rs` |
| `lakehouse migration evidence` → `evidence.html`, `evidence.json`, `manifest.json` | lakehouse `evidence.rs` |
| `[extensions.lakehouse] evidence-brand` (default `EKOS`) | lakehouse `settings.rs` |

### Implementation details worth remembering

- **A run's id:** engine, project and the SHA-256 of the run's manifest. Recording the same run again appends a
  newer version under the same id, and readers take the newest.
- **What decides the verdict:** the latest run whose translation hash equals the newest translation. A run on an
  earlier translation is listed but decides nothing.
- **Privacy:** the fact keeps result, counts, the columns compared, excluded and differing, the reason and the
  mutation check. It drops the sample rows of a difference and keeps only the number of the job's error lines,
  since those quote values. A unit test plants values and scans for them.
- **Stale sign-offs:** a sign-off stores the translation hash and the ids of that translation's runs. It is
  valid only while both are unchanged, computed on read, as RFC 0213 does.
- **Determinism:** no clock in the pack, everything sorted. The footer's facts hash is over a canonical form
  (keys sorted at every level).

### Decisions

- **PDF (owner):** none in S11. The page has print styles; a Chromium PDF would embed its creation date and break
  the byte-identical promise.
- **Answers and sign-offs (owner):** `LakehouseApproval` records rather than a new EKOS kind. RFC 0213's
  `SignOff` is per review subject, not per job.
- **Source text:** an explicit `--with-source-text` instead of RFC 0214's licence detection. A Talend or Pentaho
  project has no licence file of its own to detect. The RFC lists the licence gate as a follow-up.
- **Probes count:** a probe (RFC 0286) counts as a compared table. It is how the Kettle samples, whose outputs
  are Dummy steps, prove anything at all.

---

## Knowledge Captured

- **Indexing `KirObject.properties` panics on a missing key.** It is a map, not a `serde_json::Value`, so
  `o.properties["x"]` panics. Read through `.get()`.
- **Hash ledger properties canonically.** Serialising them directly gave a different hash on each run.
- **The Talend project has two names.** The ledger's objects carry the technical label (`OVIRT_ENGINE_DWH`), the
  lakehouse uses the scan name (`tos_project`). Match through job names.
- **The verify options must match the earlier run.** Fixture B needs `--locale fr_FR`, or `jGenerateCalendar` is
  disabled. A verify with probes writes its own translation, so earlier runs become «an earlier translation».

---

## Files Changed

| File | Change |
|---|---|
| `ekos/crates/kir/src/custom_kinds.rs` | `TalendTranslation`, `VerificationRun` |
| `ekos/crates/rdf-gen/ekos.ttl` | regenerated |
| `ekos/docs/rfcs/0287-verification-runs-and-evidence-pack.md` | new: accepted, decisions, result |
| `TODO.md`, `CLAUDE.md`, `docs/generated/ekos-self-documentation.html` | S11 done, follow-ups, highest RFC 0287 |
