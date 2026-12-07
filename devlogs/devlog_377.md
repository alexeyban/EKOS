# Devlog 377 — RFC 0279: Pentaho file inputs as lakehouse sources

**Date:** 2026-12-07
**PRs:** none (direct to `main`); ekos-lakehouse devlog_34 (the code)
**Branch:** `main`

---

## Summary

Slice S3 of the Talend / Pentaho completion plan (RFC 0278). RFC 0279 makes a Pentaho file input a dbt source on
the file as landed in the lakehouse, every field as text, with Kettle's own text conversion translated into the
model. All code is in ekos-lakehouse (devlog_34 there); EKOS holds the RFC and its result.

| Number (corpus scoreboard) | Before | After |
|---|---|---|
| Pentaho translated, PostgreSQL mode | 2 495 / 5 920 | 3 452 / 6 724 |
| TPC-DI share | 48 % | 85 % |
| root causes «file inputs are not translated yet» | 1 017 | 0 |

---

## RFC 0279 — decisions

- **Land as text, convert in SQL.** The landed table is the step's split text; the model does trim, null-if,
  empty-is-null, if-null and the format-mask conversion in Kettle's order, checked by execution on Trino against
  values worked out by hand from Kettle's rules.
- **The landing is a contract, not a loader.** `_pentaho_files.yml` carries the spec (`meta.ekos`); the proposal
  asks where each file lands.
- **Refused by name, never guessed:** run-time file names (RFC 0285), names with no design-time value, error
  handling that drops rows, four rare step types.
- As built, one IR node per step (the conversions ride in the source), so step counts stay honest.

---

## Knowledge Captured

- tranSMART-ETL names its files with per-study run parameters (`${DATA_LOCATION}/${FILENAME}`): 577 of the 649
  «no value at design time» file steps. They are orchestration's (S9, RFC 0285), not a reader's.
- TPC-DI's JavaScript `MarketingNameplate` produces SQL that does not parse; it was hidden behind untranslated file
  inputs until now. Recorded for S10 (RFC 0286) in `TODO.md`.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0279-pentaho-file-inputs.md` | new, Accepted, with its result |
| `CLAUDE.md`, `TODO.md` | RFC 0279 noted; S3 ticked; the S10 item added |
