# Devlog 446 — the "One number" demo video on the Dolibarr estate, and what recording it found

**Date:** 2026-12-26
**PRs:** none (this devlog and TODO pushed to `main`; ekos-superset `6af273b772` local, not pushed)
**Branch:** main

---

## Summary

The end-to-end video of the plan `~/Pictures/ekos-one-number-video-plan.md` was recorded on the Dolibarr estate
(RFC 0325) with EKOS Witness and built as an animated cut of 6 min 5 s, a plain cut, a 67-second trailer and a
publishing kit. One figure on a Superset dashboard, 393,311.60, is followed to
`compta/facture/class/factureligne.class.php:554`. Nothing is published. Recording found one product bug (the Ask
page under `/bi`), fixed locally in ekos-superset at the owner's choice, and five limits of the dashboard features
that are now TODO items. No code in this repository changed.

---

## The recording

### Problem / motivation
A video for people who are not specialists, where every frame is a real run and every number is read from a
captured output (the kit's facts), with the story "can you prove this number?".

### What was built

| Part | Where |
|---|---|
| Demo folder: `record.sh`, `build.sh`, browser flows, 12 animated scenes, run log | `~/PycharmProjects/ekos-one-number` |
| Videos, subtitles, thumbnail, descriptions with chapters, stills, evidence bundle | `…/ekos-one-number/video/` |
| Scratch console home (local mode, workspace `dolibarr`) | `/mnt/discd/ekos-build/one-number/` |
| Estate snapshots `before-one-number`, `one-number-ready` | `/mnt/discd/ekos-build/dolibarr-state/snapshots/` |

### What the run measured (all in the evidence bundle)
- A full read of Dolibarr 24.0.4 from nothing (PHP code, scripts, live MySQL catalog, profile `p1`, no `[llm]`):
  42 min 48 s; 32,931 objects, 46,794 relationships, 45,886 evidence records.
- Pipeline run `4ec9d708`: 1,751 s; 441 steps succeeded; `silver` failed on one dbt test of 2,765 (the known orphan,
  job position → establishment 9); 440 models built, 2,751 tests passed, 13 warned.
- `lakehouse reconcile`: 440 of 440 green, the planted control fired on 249.
- `gold publish`: sales mart total equal to silver; the dashboard's figure, Ask's answer and the mart total are equal
  to the cent.
- Ask on `qwen2.5-coder:3b`: "What are our total sales?" answered; "How many employees does each warehouse have?"
  returned `impossible`.
- `dashboards change` through the console page: plain words failed three times ("unknown field `chart`"), nothing
  changed; "Change the viz of chart Sales Per Month to bar" published version 2.

### Decisions
- The owner chose: fix the Ask bug locally only (no push, no image published); show the extraction plan waiting
  for a person rather than have anyone sign for the video.
- Step 02 is a read in a scratch project, so its time and counts are those of a read from nothing; the later steps
  use the estate's own ledger.
- The "Total Sales" figure is an ordinary Superset big-number chart added as setup, over a SQL dataset on the gold
  mart: Ask's "Build a dashboard" could not make it with either local model.
- Act 4 shows a presentation change (line → bars). A change to what a chart counts is refused on this estate.
- The failed data test and the discarded draft stay in the video and are named in the recap.

---

## Knowledge Captured

- **Ask under `SUPERSET_APP_ROOT` was broken since P7.14.** `templates/ekos_ai/ask.html` called
  `/api/v1/security/csrf_token/` and `/api/v1/ekos_ai/*` from the site root; behind the console's `/bi` proxy the
  console answered 404 / 405 and every question ended in "Request failed". Fix: build the three requests from
  `request.script_root`; a template test refuses a `fetch("/…")`. P7.14's checks opened pages but never asked a
  question through the proxy.
- **`dashboards sync` drops a dashboard that has one chart on a dataset Ask did not publish** (the default
  `select = "ekos"` needs every dataset to be `ai_<hex>_<n>`); its message is "no longer in Superset", which is not
  what happened. `ids = [..]` keeps it.
- **A chart on a physical dataset has no trace**: the sync records columns only from a virtual dataset's SQL, so
  `trace --superset-chart` says "its columns were not recorded: run `lakehouse dashboards sync`", which does not help.
- **Adopting a dashboard can remove its charts' traces.** The bundle names a measure by the chart's alias
  (`total_sales`), the trace matches the mart's measure names (`sales`): after `adopt`, charts 1 and 3 answered
  "names none of the mart's measures". Trace first, adopt after, until this is fixed.
- **A change to what a chart counts is refused on DuckDB gold** ("Schema 'gold_doli' does not exist" from Trino):
  the same open point as terms on DuckDB gold (P7.7).
- **Local models.** `qwen2.5-coder:3b` answers Ask's SQL questions but not the dashboard builder (a `big_number`
  without `metric`, a date filter EKOS's L014 rightly refused). Arctic-Text2SQL-R1 7B does not answer in Ask's JSON
  at all, and for `dashboards change --text` it needs the request said in the delta's own words. The LLM cache makes
  a repeated request fail identically at once: rewording is the only retry.
- **The Dagster container keeps the binary it was created with.** After a rebuild, `lakehouse sync` in the run
  failed on `console-trace-url` ("unknown field"): recreate `lh-dagster` with `--no-deps`.
- **After `restore.sh` the ledger reads as stale** ("2656 file(s) changed"): step 1 shows `stale` in the console
  and Ask's log carries the note, until a recompile.
- **Console pages need their width.** The Extraction page's plan panel runs off the right edge in a 1280-pixel
  window.
- **EKOS Witness on this machine:** the kit's environments had to be rebuilt on Python 3.12 (system Python is
  3.14); Kokoro needs torch 2.14.1 (2.16 has no `torch.jit.script` and `narrate.sh` hides the error);
  `witness anim timing` uses a broken system Whisper unless `WHISPER` is exported.

---

## Files Changed

| File | Change summary |
|---|---|
| `devlogs/devlog_446.md` | this devlog |
| `TODO.md` | the video's state and the open points it found |
| `CLAUDE.md` | latest devlog |
