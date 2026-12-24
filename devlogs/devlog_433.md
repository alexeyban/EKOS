# Devlog 433 — EKOS Studio P7.9: where a dashboard number comes from

**Date:** 2026-12-24
**PRs:** none (pushed to main); the lakehouse code is ekos-lakehouse 9a1948f
**Branch:** main

---

## Summary

A Superset chart now leads to its trace. ekos-lakehouse traces every measure a chart shows, from the gold mart
through silver and bronze to the source column and the code that writes it. It shows the trace on a console page,
"Where a number comes from", and `publish-health` puts a link to that page into each chart's description. The one
EKOS change is in the console: an extension page takes its selections from the URL, so the link opens the page
already on the chart. On the Dolibarr estate all three demo charts reach their source columns and PHP writers,
which is RFC 0319's exit for P7.9.

---

## P7.9 — the console side

### Problem / motivation
RFC 0319 §4.3: until Superset has the extension slots, the "where does this number come from" panel is a console
page reached from a link on the chart. A link can only carry its selection in the URL.

### What was built
| Part | Change |
| --- | --- |
| `web/ui/src/pages/ExtensionPage.tsx` | selections start from the URL's search parameters; choosing one writes them back (`replace`) |
| `ExtensionPage.v3.test.tsx` | a page opened with `?package=etl` asks for the panel with that selection at once, and for nothing else |
| `docs/REFERENCE.md`, self-documentation page | extension pages and the trace page |
| RFC 0319 §9.4, TODO | the log and what is open |

### Decisions
- An extension page, not a new console route: the page's checks (read class, value options, ≤512 characters)
  already apply, and the same JSON can feed a stage 2 `explore.panel`.
- Selections from the URL are not filtered when read: each panel sends only the params it declares, and the server
  checks them as for a click.

---

## Knowledge Captured

- This machine's Node is 18. The console's tests (jsdom) need Node 22, as CI uses. Run them in `node:22`
  (`docker run --rm --network none -u $(id -u):$(id -g) -v $PWD:/w -w /w node:22 node_modules/.bin/vitest run`).
- `web/api/.env` sets its own console token. A scratch console overrides it with `EKOS_CONSOLE_CONSOLE_TOKEN` in
  the environment, and gets its own `EKOS_HOME`, so the person's console database is never touched.
- A panel command has 20 s. Test extension pages with a release binary: the debug build traced in 77 s.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `web/ui/src/pages/ExtensionPage.tsx`, `ExtensionPage.v3.test.tsx` | selections from the URL |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | extension pages, the trace page |
| `ekos/docs/rfcs/0319-studio-superset-integration.md` | §9.4 |
| `TODO.md`, `CLAUDE.md` | P7.9; latest devlog |
