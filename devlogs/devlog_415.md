# Devlog 415 — The Dolibarr demo recorded: a dropped value, a red test and a wrong answer left in (RFC 0325 P3.C14)

**Date:** 2026-12-18
**PRs:** — (direct to `main`)
**Branch:** main — EKOS (docs); ekos-lakehouse `7b28f5c` (docs); ekos-lakehouse-dolibarr (local)

---

## Summary

The Dolibarr estate was run end to end once more and recorded: 16 steps, 13:11, narrated, with subtitles, thumbnail
and descriptions, plus an article and the page `docs/dolibarr.md`. The run reproduced the results (440 of 440 tables
green, 6 of 6 mart measures equal) and found four new gaps. The important one: the first values of a new column are
dropped by the stream until bronze has the column. No product code was changed. The review (P3.C4) still waits for
a person.

---

## P3.C14 — the recording

| Output | Where |
|---|---|
| Video, SRT, thumbnail, descriptions | `~/PycharmProjects/ekos-dolibarr-demo/video/` (local) |
| Run log, per-step commands and output | `ekos-dolibarr-demo/{RUNLOG.md,steps/}`; a copy of the evidence in ekos-lakehouse-dolibarr `docs/results/c14/` |
| Article and teaser | `~/PycharmProjects/ekos-article-dolibarr-php-to-iceberg{,-teaser}.md` (local) |
| Docs page | `docs/dolibarr.md`, linked from `docs/REFERENCE.md` |

### What the run found

| Finding | Evidence | State |
|---|---|---|
| A new column's first values are lost | after `lakehouse sync`, bronze gets the column only at the next `cdc run` or Dagster asset run; until then ekos-cdc logs `source columns bronze does not hold are left out` and does not send the values again | `reconcile` reports `diverged`; order and repair documented in ekos-lakehouse `docs/cdc.md`; product fix open |
| `lakehouse reload` accepts a `cdc` table | "its next load empties bronze": a `cdc` table has no load | open |
| `reconcile` prints `control n/a (no rows)` for a diverged table with rows | `llx_facture_extrafields`, `llx_societe` | open |
| Ask answered "this year" with two years | `DATE_TRUNC('YEAR', CURRENT_DATE - INTERVAL '1' YEAR)`: valid SQL, so every check passed (4,005.82 instead of 3,161.20 for one customer) | open; shown in the video |
| The Dagster container planned all 440 tables as `full` | no ekos-cdc binary inside it, so no preflight; the lock file was right (431 `cdc`) | fixed in the demo's `stack/dagster.override.yaml` |
| Snapshot's catalog registration raced the object store | `aws s3 ls` failed right after the restart, every table orphaned | fixed: `state.sh` retries |

### Decisions

- **Product code was not changed for the recording.** The dropped value is in the video, with who notices and how to
  repair it.
- **The wrong answer stays in.** The same question was refused once (`L002`, a join that multiplies rows) and answered
  wrongly once. A demo with only the good take would claim something the checks do not do.
- **Nothing was signed off.** The video shows "0 of 6 subjects signed" and says later steps run on an unattended run's
  approvals.

---

## Knowledge Captured

- **Schema change and stream: the order matters.** Sync, restart `cdc run` ("1 created or brought to the plan"), then
  use the column.
- **MySQL writes no binlog event for an update that changes nothing.** Saving the same value does not heal a diverged
  row; any real change does, because the event carries the full row.
- **An independent number is worth finding.** The receivables mart's 158 open invoices equals "Unpaid 158" on
  Dolibarr's own home page.
- **`_ekos_source_lsn` is text for MySQL** (`mysql-bin.000006:575` sorts after `…:2603`): order by `_ekos_loaded_at`, as
  the generated `current.sql` does, never by the position.
- **A distribution upgrade breaks every venv built on the system Python** (3.10 → 3.12 here). Kokoro's venv was rebuilt
  as `/mnt/discd/ekos-duckdemo/kokoro-venv312` with torch 2.14.1; newer torch removed `torch.jit.script`, which
  `curated_transformers` needs. Set `KOKORO_PYTHON` to it.
- **A Dagster job of 440 tables takes 34 minutes** on this laptop and ends `FAILURE` for one orphan in the demo data;
  Dagster then skips gold, which is published with `lakehouse gold publish`.

---

## Files Changed

| Repository / file | Change |
|---|---|
| EKOS `docs/dolibarr.md`, `docs/REFERENCE.md` | the docs page and its link |
| EKOS `ekos/docs/rfcs/0325-…`, `TODO.md`, `CLAUDE.md` | results, fixed and open items, latest devlog |
| ekos-lakehouse `docs/cdc.md` | "A new column in the source" |
| ekos-lakehouse-dolibarr `scripts/state.sh`, `stack/dagster.override.yaml`, `docs/results/c14/` | the two fixes, the evidence |
