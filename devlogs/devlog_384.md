# Devlog 384 — RFC 0286: semi-structured steps and the expression tail, verified by probes (S10)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

Slice S10 of the Talend/Pentaho completion plan (RFC 0278). These steps now translate:
- Kettle: Split field to rows, Field splitter, Row normaliser and denormaliser, Data validator, Generate random
  value;
- Talend: `tNormalize`, `tDenormalize`, `tExtractDelimitedFields`;
- MySQL's `group_concat`.

Every one was verified by execution on a public fixture before shipping. That needed **probes**: the sandbox
captures one step's output rows and the verifier compares them with that step's translation. Results:
- Kettle samples: 19 of 20 probes equal, the 20th a reported gap;
- Packt's Talend jobs: 3 of 3 equal;
- `group_concat`: 5 of 5 forms equal to MySQL itself.

Running found seven errors in the first lowerings, all fixed. Pentaho went from 5 611 to 5 950 translated
steps. Compatibility-mode JavaScript, part of the plan's C8, was not built. All code is in ekos-lakehouse
(devlog_41).

---

## RFC 0286

### Problem / motivation

After S9 the largest step-level gaps were:
- MySQL `group_concat` (44);
- compatibility-mode JavaScript (43);
- Split field to rows (30);
- the validator (18);
- random values (13);
- Talend's split and normalise components (18).

The plan requires each new lowering to be verified by execution. The public samples that use these steps end
in a Dummy step, so nothing showed their rows.

### What was built

| Piece | Where (ekos-lakehouse) |
|---|---|
| `Op::Unnest`, array functions | `etl-rel`, `etl-expr` |
| Kettle and Talend lowerings | `kettle-rel`, `talend-rel` |
| `group_concat`, MySQL `CONCAT` | `etl-dbt/src/source_sql.rs` |
| Probes: plan, runners, probe models, verify | `scripts/{pentaho,talend}-sandbox`, `pentaho-dbt`, `talend-dbt`, `lakehouse-ext` |

### Decisions (owner)

- Probes allowed: the runner may add an output step to its own copy of a job. The Talend side needed none:
  it reads the job's own output file.
- A Talend lowering whose job does not build stays a gap. `tExtractJSONFields` stays one.
- Random values are translated and left out of comparisons by name.

---

## Knowledge Captured

- A lowering written from the documentation was wrong three times out of eight. The probes caught it: the
  denormaliser's output fields, the validator's type check, Kettle's date-to-text mask. Run before shipping.
- The engines split differently:
  - PDI keeps trailing empty pieces;
  - Talend `tNormalize` drops them and takes the separator as a regex;
  - `tExtractDelimitedFields` keeps them.
- Trino orders a `DISTINCT` aggregate only by its argument, and its `concat` refuses numbers.
- JSON input from a field was removed rather than shipped unverified. Compatibility-mode JavaScript is the
  next big item; its fixture is the script-values plugin's samples.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0286-semi-structured-and-expression-tail.md` | new RFC, Accepted, owner's decisions, result |
| `devlogs/devlog_384.md` | this file |
| `TODO.md` | S10 done; follow-ups |
| `CLAUDE.md` | highest RFC 0286; probes rule |
| `docs/generated/ekos-self-documentation.html` | probes and the new lowerings |
