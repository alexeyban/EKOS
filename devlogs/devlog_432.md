# Devlog 432 — EKOS Studio P7.8: gold marts' Superset datasets from the ledger

**Date:** 2026-12-24
**PRs:** none (pushed to main); the code is ekos-lakehouse 6008e48
**Branch:** main

---

## Summary

P7.8 of EKOS Studio (RFC 0319 §4.4 point 3) is built in ekos-lakehouse. `lakehouse dashboards datasets` gives every
gold mart its dataset in Superset with the description, column descriptions and metrics its specification states,
and owners and certification from the governance catalog. A second run writes nothing. On the Dolibarr estate
(Superset 6.1.0) the three marts got their datasets, and drift made by hand was put back. Owners stay open: the
estate has no data product naming one.

---

## P7.8 — dataset sync

### Problem / motivation
RFC 0319's exit for P7.8: every gold mart has its dataset, descriptions, metrics and owners, and a second run writes
nothing.

### What was built
See ekos-lakehouse devlog_81 and RFC 0319 §9.3: a pure planner (`desired`, `plan`), an owner matcher, the sync over
Superset's REST API, a ledger fact per dataset written, and the `superset-datasets` switch (default off).

### Decisions
- Owners and certification come from ekos-govern products and domains, never from the specification text.
- Only EKOS's fields are rewritten, and a metric is EKOS's only when it carries EKOS's mark.

---

## Knowledge Captured

- Superset's dataset `PUT` deletes every column and metric whose id is not in the list sent. Send them all back.
- A dataset's certification is inside its `extra` JSON, unlike a dashboard's top-level `certified_by`.
- A Studio sync's exit can depend on catalog facts that are a person's act. Report the gap per object rather than
  writing a stand-in owner.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/docs/rfcs/0319-studio-superset-integration.md` | §9.3, P7.8's log |
| `TODO.md` | P7.8 done; owners on the live estate open |
| `CLAUDE.md` | latest devlog |
