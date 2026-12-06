# Devlog 374 — Why MySQL gained less from the data conventions

**Date:** 2026-12-06
**PRs:** none (pushed to main after local gates)
**Branch:** main

---

## Summary

On BIRD tune, the conventions gained +5.6 points on PostgreSQL and +1.5 on MySQL (devlog_373).
Reading the reports question by question, with no model call:
- **The notes help about equally on both engines:** net +5 questions on PostgreSQL, +2 to +3 on
  MySQL.
- **The gap is in flips no note explains:** +6 on PostgreSQL, 0 on MySQL. That is about one
  standard deviation of Haiku's run-to-run noise.
- **Correction:** the broken `CAST(x AS INTEGER)` note did not cause MySQL's first −1.5.
  devlog_373 implied it did.

---

## RFC 0277 §6.1 — the analysis

### What was done

The five tune reports were compared question by question. A flip counts as "from the notes" when
the new answer uses something only a note states and the K2 answer lacked it: a cast of text,
`TRIM`, a grain filter, a placeholder test, or a ties shape.

| | PostgreSQL | MySQL |
|---|---|---|
| Gains / losses using a note | 7 / 2 | 5 / 2–3 |
| Other flips, right / wrong | 13 / 7 | 10 / 10 |

### Findings

- **Noise.** The two MySQL runs with conventions differ in one prompt word (`INTEGER`/`SIGNED`).
  They disagree on 18 of the 109 questions whose SQL changed. At that rate a paired comparison of
  identical cells moves by about ±3 points, so the engines' 4-point gap cannot be told from it.
- **Headroom.** 11 of PostgreSQL's 20 gains were already right on MySQL's K2. MySQL compares text
  with numbers numerically on its own, so its K2 uses fewer casts: 39 answers against
  PostgreSQL's 59.
- **The cast.** No final answer of the first MySQL run kept `AS INTEGER`. The repair round
  rewrote it, and the fix only saves repair rounds (260 → 249).
- **Two note faults, on both engines:**
  - A format's exceptions (`High Grade` also holds `'K'`) are taken as covered by the cast. On
    MySQL a failed cast is silently 0.
  - A twin note moved question 29 to the twin table, whose values differ.

  Both are in `TODO.md`.

---

## Knowledge Captured

- **One Haiku run per arm cannot resolve a difference under ~3 points on 198 questions.** About
  16% of answers flip between two runs of nearly the same prompt. Compare engines or cells with
  repeated runs, or a larger split.
- **Check causation before writing it.** A wrong form in the prompt is repaired when the engine
  rejects it. Look at the final SQL before blaming the note for wrong answers.
- **MySQL's lenient comparisons hide what the notes fix.** `'10' > 9` is numeric, and
  `CAST('K' AS SIGNED)` is 0 with a warning. A note can therefore matter less on MySQL, and an
  exception can go unnoticed.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0277-sql-knowledge-follow-ups.md` | §6.1, the analysis |
| `TODO.md` | analysis ticked; note-wording and repeat-run follow-ups |
| `docs/REFERENCE.md` | the measured numbers read correctly |
| `CLAUDE.md` | latest devlog |
