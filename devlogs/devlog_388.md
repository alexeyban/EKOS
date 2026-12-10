# Devlog 388 — RFC 0289: repeated keys in one load of a Kettle dimension

**Date:** 2026-12-10
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

The first follow-up after the RFC 0278 plan. CCAFS's pilot (devlog_387) left 17 dimension tables that
differed. The cause: Kettle keeps a type 1 dimension's last repeat of a key in arrival order, while the dbt
snapshot versioned every repeat.

The owner's rule:
- **"Last"** is last in the order the transformation states.
- **No stated order:** the result is `order_dependent`, which is never equal and never proof.

Two more Kettle behaviours came out of reading the cases and are matched now:
- a null key never matches;
- the unknown member comes only with a first row.

| Run | Before | After |
|---|---|---|
| CCAFS | 22 equal / 18 differ | 23 equal / 15 order-dependent / 2 differ |
| SICONV | 4 equal / 6 differ | 9 equal / 1 order-dependent / 0 differ |

TPC-DI and the Kettle samples are unchanged. The corpus scoreboard shows no regression, and translated
components rise in six Pentaho projects. The code is in ekos-lakehouse `2b2d50b` (devlog_45).

---

## RFC 0289

### Problem / motivation

A key repeated in one load made the snapshot version every repeat, and the gold model's join to the stage
multiplied the rows: 146 rows where Kettle wrote 3. SQL has no arrival order, so "the last repeat" needs a
rule before it can be translated.

### What was built

| Component | Where (ekos-lakehouse) |
|---|---|
| The arrival order: a Sort rows step or a source `ORDER BY`, through order-keeping steps; otherwise the reason there is none | `pentaho-dbt/src/arrival.rs` |
| One row per key in the snapshot and the gold join; null keys kept apart; the unknown member only with a first row; `ModelReport.arrival` | `pentaho-dbt/src/lib.rs` |
| `order_dependent`: undecided keys masked on both sides when they hold one of their repeats' values | `etl-verify/src/compare.rs`, `lakehouse-ext/src/verify_run.rs` |
| The pack: «migrated, not proven» with the keys and columns | `lakehouse-ext/src/evidence.rs` |

### Decisions

- **Order-dependent, not equal.** Accepting a fixed pick as equal would claim a proof the transformation does
  not support. Leaving the columns out would hide wrong values. Masking only the candidates keeps every other
  check.
- **A type 2 field that changes between repeats in one load** gets one version here, against one per change
  in Kettle. It stays a difference and a follow-up.

---

## Knowledge Captured

- **Kettle's dimension lookup never matches a null key** (`=`), so each null-key row becomes its own row. A key
  encoding for those rows must keep the other key columns, or SICONV's two-column keys collide.
- **Kettle adds the unknown member with the first row** (PDI's `checkDimZero`), so an empty load leaves the
  dimension empty.
- **Check a regenerated pack against the published one.** A stale binary counted 15 order-dependent jobs as
  proven, and the verdict diff caught it.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0289-repeated-keys-in-a-kettle-dimension.md` | new RFC, accepted, with the result |
| `TODO.md`, `CLAUDE.md`, `docs/generated/ekos-self-documentation.html` | RFC 0289 |
| `devlogs/devlog_388.md` | this file |
