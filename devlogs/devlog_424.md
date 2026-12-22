# Devlog 424 — ekos-govern P6.11 (first slice): the console's Catalog — home, search and asset pages

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

The web console has a **Catalog** tab under Explore. It has three views:

| View | Shows |
| --- | --- |
| Home | what the catalog holds, domains, quality, data products and sensitivity labels |
| Search | assets, glossary terms and products ranked together, with filters; the search lives in the address bar, so it can be linked to |
| Asset page | every facet the catalog has built, each saying how it is known |

Nothing on these pages decides anything. Each reads an `ekos govern … --json` command through the console's read
allowlist.

Checking the pages against Dolibarr in a browser found three things, all fixed:

- **A silver table's page showed the gold project's source declaration** instead of the model, with no columns. This
  was a P6.8 placement bug that depended on read order.
- **A wide table (101 columns) buried** its owner, labels, lineage and sign-offs under the column list.
- **The labels' basis read as a code word.**

**Release build on Dolibarr:** the home route answers in 0.8 s.

---

## P6.11 slice 1

### What was built

| Part | Does |
| --- | --- |
| `ekos govern home --json` (`ekos-read::govern::home`, class read) | the catalog home in **one** ledger read: assets by type and layer, domains with coverage, quality per domain and the 10 lowest-scored tables, products, terms by status, labels by class. Four separate commands would have opened the ledger four times: about 2 s and over 1 GB each on iDempiere |
| `web/api/app/routes/catalog.py` | `GET /workspaces/{id}/catalog` (home), `/catalog/search` (filters checked against fixed lists or a character pattern; the text after `--`), `/catalog/asset?name=` (a qualified name or an asset id, after `--`). Class read, not `scoped` |
| `readproc._check_govern` | the allowlist for `govern home\|search\|asset --json` (see below) |
| `pages/Catalog.tsx` | the home and search page |
| `pages/CatalogAsset.tsx` | the asset page |
| `pages/catalog-shared.ts` | types and pure helpers: `pct`, `qualityChip`, `scoreWords`, `assetHref`, `resultHref`, `labelsByColumn`, `searchQuery`, `trendShares` |
| `nav.ts`, `main.tsx`, `Icon.tsx`, `styles/explore.css` | the tab (Explore → Catalog), routes `catalog` and `catalog/asset`, the `catalog` icon, the layout |

**The allowlist (`readproc._check_govern`):** search filters are checked flag by flag, and the search text or asset
name must be the single value after `--`. So `-- --workspace` is search text, never a flag. Control characters are
refused. Writes (`domain confirm`, `label downgrade`, …) are not on the list.

**The home page:**

- **Tiles:** assets, tables, columns, rules, products, terms.
- **Cards:**
  - domains (or how to propose them);
  - quality per domain, with the lowest-scored tables linked;
  - products with what publication still needs;
  - labels by class, each linking to a filtered search.
- **Search:** text, type, layer, quality, label, domain.

**The asset page:**

- **What it is:** each description with its source, plus the stated facts.
- **Quality:** the score or "unverified", the thresholds, a trend of the last runs, and each rule with its result,
  failing count and basis.
- **Owner, terms and labels:** each label with its level, state and how it is known, including the propagation path.
- **Lineage:** upstream, downstream and references, linked by asset id, and the same table elsewhere.
- **Review and sign-off:** each subject's state and decided count.
- **Columns:** the first 30, then "show all".
- **Evidence:** the existing object panel, which follows a related object in place.
- **Facets not built** (policies) are named.

### Found in the browser, fixed

| What | Cause | Fix |
| --- | --- | --- |
| `lakehouse/silver/dolibarr__llx_ecm_files` said `dbt project: pipeline:gold-duckdb` and had no columns | P6.8 placed gold-duckdb's re-declaration of a silver model on the model's asset; when the source was read first, it became the asset's object | re-declarations are placed after every other object, so the model is always the object and the source only `also`. The test now builds both read orders. `INDEX_VERSION` 16 |
| `llx_societe`'s owner, labels, lineage and sign-offs sat below 101 column rows | section order | columns last; the first 30 with "show all". Tested: a 45-column page keeps quality, governance, lineage and review above the list |
| labels' "how" read `column_name` | raw basis | shown as words |

### Tests

| Suite | Result | What the new tests hold |
| --- | --- | --- |
| API, `tests/test_catalog.py` | full suite 666 passed, 47 skipped | the allowlist (search text that looks like a flag stays text; writes, extra values, control characters and a name not after `--` are refused); a reader's three calls reach `ekos` with exactly the expected argv; six bad filters are refused before anything runs; an anonymous caller gets 401. `test_authz_routes` covers the new routes |
| UI, `pages/Catalog.test.tsx` (8 tests) | full suite 285 passed | helpers: no score is never 0 %, unverified is never a grade, links, label grouping, search query, trend shares; the home says what is missing; the search goes through the address bar with the chosen filters; the asset page shows facets with their basis and links upstream by id; an unverified asset is not graded; the wide-table order and "show all". The navigation test lists the new tab |
| Rust | — | `a_source_that_names_a_model_is_that_model` in both read orders |

**In the browser** (a private console instance on port 8791, its own database, Dolibarr registered read-only,
stopped afterwards): home, two searches and two asset pages, with no console errors.

### Not in this slice

- **Term and product pages** (P6.12, P6.14). Search lists terms and products without a link.
- **The lineage page** (P6.13).
- **Recently changed assets and the reader's own queue** on the home (RFC 0315 §6).
- **Holding the catalog open** between requests: each call opens the ledger (2.3 s on iDempiere).

---

## Knowledge Captured

- **Node version:** the system Node here is v18, and the UI's jsdom needs Node 20 or newer (`ERR_REQUIRE_ESM` from
  `html-encoding-sniffer`). CI uses 22. Locally, `~/.sonar/js/node-runtime/node` (v24, left by the SonarScanner) runs
  `vitest` and `tsc`.
- **Playwright:** the newest Playwright wants a Chromium build not downloaded here. Pass `executable_path` to the
  installed `~/.cache/ms-playwright/chromium_headless_shell-1259/…` rather than downloading.
- **The console's content area scrolls inside the window,** so `full_page=True` stops at the viewport. Use a tall
  viewport to capture a whole page.
- **Registering a workspace on a console instance starts its own MCP server** with that instance's `ekos` binary. To
  replace the binary while it runs, rename over it (`cp` fails with "Text file busy").
- **Static-token sign-in for a browser** is `POST /api/auth/token-login {"token": …}`, which sets the session cookie.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/read/src/govern.rs` | `home`; `INDEX_VERSION` 16 |
| `ekos/crates/govern/src/assets.rs`, `tests/assets.rs` | re-declared sources placed last |
| `ekos/crates/cli/src/app.rs`, `commands/govern.rs`, `commands/catalogue.rs` | `ekos govern home` |
| `web/api/app/routes/catalog.py`, `main.py`, `readproc.py` | routes; allowlist |
| `web/api/tests/test_catalog.py` | route tests |
| `web/ui/src/pages/Catalog.tsx`, `CatalogAsset.tsx`, `catalog-shared.ts`, `Catalog.test.tsx` | the pages |
| `web/ui/src/nav.ts`, `nav.test.ts`, `main.tsx`, `Icon.tsx`, `styles/explore.css` | tab, routes, icon, layout |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | the Catalog tab |
