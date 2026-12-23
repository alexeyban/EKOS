# Devlog 430 — Documentation by the development and documentation plan: native engine, CDC, support matrix

**Date:** 2026-12-23
**PRs:** none (ekos.dev site repository committed locally; ekos-lakehouse README pushed)
**Branch:** main

---

## Summary

The documentation part of the 23 December plan, written for ekos.dev from the repositories' own docs and checked
against code and release tags:

- a Lakehouse section with seven pages;
- a Change Data Capture section with three pages;
- a support matrix;
- five guides.

Release claims that had gone stale were corrected: the site still said "on `main`" for EKOS Lakehouse features that
shipped in 0.2.0. The site is committed locally (`e36fec9`, `02969e3`) and **not deployed**; deploying is the owner's
decision. Of the plan's development tasks only task 8 is done: the ekos-lakehouse README's command (lakehouse
`023d87b`). The rest are in TODO.md.

---

## Documentation (ekos.dev)

### What was built

| Page | Built from |
|---|---|
| `lakehouse/compatibility` | `lake-sql`'s whitelist (`walk.rs`: every `no(…)`, the function list, types, units), the README's limits, devlog_68's two upstream faults, devlog_69's corpus figure |
| `lakehouse/native-engine`, `migrating-to-native`, `sql-endpoint`, `runbook`, `troubleshooting` | ekos-lakehouse `docs/*.md`, measured figures from devlog_75 with their conditions |
| `lakehouse/equivalence` | `tools/equivalence` README and accepted list, devlog_74's results |
| `cdc/configuration`, `operations`, `migrating-from-debezium` | ekos-cdc `docs/*.md`, README status, COMPATIBILITY.md |
| `reference/support-matrix` | the release tags of all three repositories |
| `guides/indexing-php-applications`, `indexing-mysql-databases`, `data-project-documentation`, `using-the-web-console`, `using-the-desktop-app` | REFERENCE.md, the desktop README; the PHP guide's queries run on the Dolibarr estate |

### Implementation details worth remembering

- **Each support-matrix cell has a source.** A status is the first release tag containing the commit that added the
  feature (`git log --diff-filter=A … | tail -1`, then `git tag --contains`), never a reading of a devlog. That is
  how SQL Server's live catalog came out as v1.5.0 and MySQL's as `main`, and how every lakehouse source beyond
  PostgreSQL came out as 0.2.0.
- **"Compared" and "not compared" are different statuses.** SQL Server and MariaDB plans are made the same way with
  and without Trino, but no estate on them was built on both profiles. The matrix says so, rather than "supported".
- **The corpus figure is coverage, not correctness.** 8,077 of 11,772 Pentaho and Talend queries have a rewrite rule;
  the package verification has not run on the native engine. The page says exactly that.
- **Measured figures carry their conditions.** They are single runs on one desktop machine. Most of the build gap is
  the trino profile's one Dagster process per table: 10.8 CPU-hours for 900 steps on iDempiere. Trino is faster at a
  distinct count, a join and grouping on 5,000,000 rows.

### Decisions

- **Nothing is called released that is not in a tag.** The governance catalog, ekos-cdc and EKOS's MySQL, T-SQL and
  PHP readers say `main`.
- **No upstream issue was filed.** Reporting the two faults is an outward act left to the owner (plan task 4). The
  compatibility page says they are not reported yet.
- **The accepted differences keep an empty reviewer.** Plan task 9 is the owner's, and the page says those entries
  are waiting for one.

---

## ekos-lakehouse README (plan task 8)

`ekos-lake catalog move --copy-files --apply` was wrong twice: `ekos-lake` has `move`, not `catalog move`, and every
form needs `--to`. The README now has `ekos-lakehouse lakehouse catalog move --to <lake.toml> --copy-files --apply`.
Checked: the new form parses with the release binary, and the old one fails with `unrecognized subcommand 'catalog'`.

---

## Knowledge Captured

- **Two release lines move separately.** EKOS v1.8.3 (2 December) lacks MySQL, T-SQL and PHP reading. EKOS Lakehouse
  0.2.0 (21 December) ships MySQL and SQL Server sources, because it builds EKOS core at a pinned commit. A support
  table needs one column per product.
- **Trino's cold start has two figures.** 13.0 s is to `SELECT 1` and 18.5 s to a first table scan (devlog_75).
  ekos-lakehouse's docs give the first and TODO.md the second; both are right.
- **The site's `ns/` vocabulary lags each registry row.** It is synced by hand (`tools/sync_vocabulary.py`) and
  deployed with the site.

---

## Files Changed

| File | Change summary |
|---|---|
| `TODO.md` | the plan: documentation done (not deployed), development tasks 1–9 with status |
| `devlogs/devlog_430.md` | this devlog |
| site `docs-src/09-lakehouse.md`, `10-cdc.md` (new), `04-guides.md`, `07-integrations-plugins-rfc.md`, `08-operations-reference.md`, `tools/build_docs.py`, generated `docs/`, `ns/` | the pages (site repository, local) |
| ekos-lakehouse `README.md` | the catalog move command |
