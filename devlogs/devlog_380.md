# Devlog 380 — `pentaho verify`: Kettle in a Docker sandbox against the translation (RFC 0282, S6)

**Date:** 2026-12-08
**PRs:** none (direct to `main`); code in ekos-lakehouse (devlog_37)
**Branch:** `main`

---

## Summary

Slice S6 of RFC 0278. Pentaho translations had no proof by execution: `docs/pentaho-verify.md` asked
the community to compare by hand, and nobody had. RFC 0282, accepted with four owner decisions, runs a
package's transformations in PDI CE inside a Docker sandbox:
- PDI comes from a zip the owner supplies;
- the network has no route out;
- the package's connections point at a throwaway PostgreSQL, in a staged copy only.

The translated models are built on a throwaway Trino from the same rows, and every gold table is
compared through RFC 0281's verifier. Talend's verify steps became a harness both engines share, and
fixture B gives byte-identical reports on it. No EKOS code changed. This repository holds the RFC,
TODO, CLAUDE.md and the capabilities page.

---

## RFC 0282 — `lakehouse pentaho verify`

### Problem / motivation

Every Pentaho number so far said the SQL exists and Trino plans it. None said it returns Kettle's rows.

### Results

| Package (data) | Equal | Differs | Not verified | Mutants |
|---|---|---|---|---|
| SICONV-Analytics (generated) | 4, the fact among them | 6 dimensions | 1 | 12/15 |
| TPC-DI (generated) | 5 | 1 | 2 | no site |
| Pentaho samples (own) | 2 of 2 | 0 | 0 | 4/9 |

The control passed on every run. All 20 Kettle transformations ended without an error.

**Five translation bugs found by execution and fixed** (translator side in ekos-lakehouse):
1. a dimension's first version starts at `min_year`;
2. an open version ends at `max_year-12-31 23:59:59.999`;
3. Kettle's unknown-member row is added;
4. a lookup of a dimension's technical key defaults to `'0'` (the integer default made SICONV's fact
   fail to plan);
5. `parse_datetime` is cast to `timestamp(3)`, because dates came out `… UTC`. Shared with Talend;
   fixture B is unchanged.

**Questions left** (S10): a null business key and duplicate keys within one load, which a Kettle
dimension and a dbt snapshot handle differently; and target table column types the translation
does not apply.

### Decisions

1. **PDI build:** owner-supplied zip, image never published.
2. **Isolation:** Docker for public corpora, a VM later for customer packages.
3. **Build:** Trino `memory`, as Talend's verify does.
4. **TPC-DI data:** generated now, DIGen later.

### Implementation details worth remembering

- SICONV's own dump holds **no source rows**: the authors truncated the ODS and staging tables. It
  runs on generated data, and the RFC's data table was amended.
- The runs needed new plan options, each recorded in the manifest with its reason:
  - `sources` (the run's source tables);
  - `drop_constraints` (TPC-DI's keys, `NOT NULL` and lengths rolled back Kettle's batches on
    generated traps);
  - `unix_paths`;
  - SQL taken from a job entry.

  `run.py --catalog` gives the generator the database's types.

---

## Knowledge Captured

- **Run what you can before the comparison is designed in detail.** Every one of the five fixes
  above, and most of the verifier's own corrections, came from a failed or differing run, not from
  reading code.
- **Count the rows of a project's data dump before calling it "own data".**
- **Kettle's DimensionLookup on PDI 9.4:** an unknown-member row (key 0) in an empty dimension;
  versions span `min_year-01-01 00:00:00` to `max_year-12-31 23:59:59.999`; a null key never matches.
- **PDI's H2 connections use self-closing tags and a `PORT_NUMBER` attribute.** Rewrite both when
  pointing one elsewhere.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0282-pentaho-verify.md` | new; accepted, decisions, result, amendments |
| `TODO.md` | S6 ticked; follow-ups |
| `CLAUDE.md` | highest RFC 0282 |
| `docs/generated/ekos-self-documentation.html` | Pentaho proof by execution |
| `devlogs/devlog_380.md` | this |
