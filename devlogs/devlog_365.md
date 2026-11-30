# Devlog 365 — v1.8.0: RDF and SPARQL released; the console and the site catch up

**Date:** 2026-11-30
**PRs:** none (pushed to `main`; tag `v1.8.0`; site repository `alexeyban/ekos-webpage`)
**Branch:** main

---

## Summary

EKOS 1.8.0 is the release of RFC 0270: the ledger as an RDF 1.1 dataset, SPARQL over it, the MCP
tools `ekos_sparql` and `ekos_rdf_export`, `Knowledge.rdf()` and SKOS vocabularies as input.
Before the tag the console got the last pieces a person needs around a query — a link that
carries it, a way in from an object, the export as a file in any format — and the site got a
page of examples that run on a sample anyone can download.

---

## The console

| Addition | Where |
|---|---|
| A query in the page's address (`?query=…&claims=1`) and **Copy link** | `pages/Sparql.tsx`, `sparql-shared.ts::sparqlPageHref` |
| **Query this object in SPARQL** in the object panel | `pages/ObjectPanel.tsx`, `describeObjectQuery` |
| **The whole ledger as RDF**: N-Quads, TriG, JSON-LD, Turtle | `RdfDownload` on the SPARQL page; hidden from a reader who sees part of a workspace, whom the file route refuses |

### Implementation details worth remembering

- **The object query names `urn:uuid:<id>`.** The page cannot know a project's `[rdf] base-iri`,
  so the query carries a comment saying what the IRI is then. It asks both directions with
  `VALUES` and two `BIND`s; on EKOS's own ledger it returned the object's statements and the
  edges into it.
- **`Copy link` falls back to the address bar** when the clipboard is not available (a console
  served over plain HTTP on a LAN).
- The export block is a plain link per format, like the graph page's: the browser streams the
  file to disk.

---

## The site

- **`/rdf/` — examples to run** (`tools/build_rdf_examples.py` + `rdf_examples.template.html`).
  The sample is the TPC-DS fixture's export in four formats (688 quads; the same byte sizes as
  the files CI's Jena job validates), the eleven queries of `docs/sparql/`, and each query's
  answer read from the CSV that `ekos sparql` wrote. The page is generated from those files, so
  it cannot show an answer the files do not hold. Three console screenshots were taken on the
  same sample.
- **`/demo/`**: feature blocks for RDF and SPARQL (1.8.0), EKOS for Python (1.6.1–1.8.0) and
  DuckDB with the 1.6.0 SQL checks; the last two were still under "Coming next" or missing.
- **Docs**: the version table has rows for 1.7.0 and 1.8.0; the CLI and MCP reference list
  `export rdf`, `sparql`, `ekos_sparql`, `ekos_rdf_export`; `usage/rdf` is `docs/rdf.md`.

---

## The release

Version 1.8.0 in the workspace, the desktop app and the four lock files; the changelog's section;
`docs/REFERENCE.md`'s download snippet. The tag runs `release.yml` (binaries, installers,
packages) and `wheels.yml` (PyPI).

### What happened after the tag

The tag `v1.8.0` is on 73d3d9d1, pushed after CI and SonarCloud were green on that commit.

| | Outcome |
|---|---|
| `release.yml`, first run | Failed without a failing job: the three macOS builds were never given a runner ("The job was not acquired by Runner of type hosted even after multiple attempts"; GitHub's notice names macOS arm64 capacity). Publishing was skipped |
| `release.yml`, re-run of the failed jobs (twice) | The second re-run got its runners. **Published 14:55 UTC: 17 assets** — six targets, full packages, `.msi`, `.pkg`, `.deb`, `.rpm`, `SHA256SUMS` |
| `wheels.yml` on the tag | Failed in the Windows wheel's test step: one test compared a home-relative path without `abspath` (see below). Nothing was published |
| `wheels.yml` by hand from `main`, `publish` ticked (5d4e5ba9: the tag's tree plus the test fix) | All six `ekos` wheels built and tested; **`ekos` 1.8.0 is on PyPI**. `ekos-bin` was not published: one of its macOS builds had no runner, and it has never been on PyPI |

The released Linux binary was downloaded, its checksum verified, and run on the sample:
`ekos 1.8.0`, the impact query's row, and a JSON-LD export.

---

## Knowledge Captured

- **The Jena job's artifact holds logs, not the exports.** For the site's sample the fixture was
  compiled locally; the four files came out with the byte sizes the job's summary prints
  (106,120 / 36,343 / 69,000 / 22,452), which is the cheapest check that they are the same
  files.
- **A test that only Windows fails is found by the release, not by CI.** The package makes a
  path argument absolute with `abspath(expanduser(…))`; the test (added after 1.7.0) expected
  `expanduser(…)` alone, which on Windows keeps the `/` that `abspath` turns into `\`. CI's
  Python job is Linux only, so the wheel workflow's Windows smoke on the tag was the first to
  run it. Fixed on `main`; PyPI got its wheels from there (`gh workflow run wheels.yml --ref
  main -f publish=true`), which is the documented way to redo a failed upload.
- **A red run with no failed job means a runner was never assigned.** The job list shows
  `cancelled`; the reason is only in the check run's annotations. `gh run rerun <id> --failed`
  retries exactly those jobs on the same tag — it took two tries here.
- **The local `target/release/ekos` goes stale at a version bump.** `scripts/python-package-test.sh`
  prefers it and failed on "the binary and the package are one version" until it was pointed at
  the freshly built debug binary (`EKOS_BIN=`).
- **`ekos-bin` is not on PyPI** (404 on 2026-11-30), although the 1.7.0 notes mention it. The
  site's Python block says `pip install ekos` and that the command comes from an installer.
- **A page generated from result files** is the way to keep "the answer shown" honest: the
  generator fails on a missing CSV instead of leaving an old table.
- **The site's `/demo/` page is hand-written and goes stale between releases** — it still said
  1.5.5 and listed DuckDB as coming. It needs a pass with every release.
- A scratch console started twice on one port leaves the first one serving and the second one's
  task failed; check which process answers before reading a failure as the console's.

---

## Files Changed

| File | Change summary |
|---|---|
| `web/ui/src/pages/Sparql.tsx`, `sparql-shared.ts`, `ObjectPanel.tsx`, tests, `styles/decide.css` | Query links, the object query, the export block |
| `docs/rdf.md`, `docs/REFERENCE.md`, `docs/python.md`, `python/README.md`, `docs/generated/ekos-self-documentation.html` | The console additions; "from 1.8.0" |
| `ekos/Cargo.toml`, `desktop/src-tauri/*`, four `Cargo.lock` | 1.8.0 |
| `CHANGELOG.md`, `TODO.md`, `CLAUDE.md` | The release section; the devlog pointer |
| Site repository | `rdf/` (page, sample, queries, results, screenshots), `demo/index.html`, docs bundles, `tools/build_rdf_examples.py`, `deploy.sh` |
