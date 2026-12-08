# Devlog 381 — Talend coverage: generic JDBC, custom routines, multi-statement SQL (RFC 0283, S7)

**Date:** 2026-12-08
**PRs:** none (direct to `main`); `bcbe5166` (catalogue); translator code in ekos-lakehouse (devlog_38)
**Branch:** `main`

---

## Summary

Slice S7 of RFC 0278 covers plan items C3–C5. RFC 0283 was accepted with three owner decisions:
- a measured routine bar replaces the plan's "one return expression", which matched 3 of 53 corpus methods;
- a JDK image is pulled for a Java-vs-Trino differential test;
- a JDBC URL's engine is read from its context default, marked `rewritten`.

EKOS classifies generic `tJDBC*` components as database components and reads the engine from a literal URL or
driver class. The lakehouse folds context URLs, inlines custom routines from their source, and splits
multi-statement `tDBRow`s. oVirt DWH: **81 → 339 of 390 components (87 %, bar 70 %)**. Talend corpus:
**2 048 → 2 368**. No regression; `dbt parse` unchanged. All 58 values of the differential suite are equal.

---

## RFC 0283 — Talend coverage

### Problem / motivation

The S6 scoreboard named three causes behind 593 Talend gaps:
- 251 generic JDBC components that nothing classified;
- 182 routine calls "not in the catalogue";
- 55 components holding several statements.

oVirt, the plan's Phase 2 target project, translated 21 %.

### What was built

| Piece | Repo |
|---|---|
| `JDBC` engine family in the catalogue; `jdbc_engine(url, driver)` / `jdbc_url_engine` (sub-protocols, driver classes, leading literal only) | EKOS `crates/talend` |
| Context-default engine with its note; a URL naming no engine is a gap naming it | lakehouse `talend-rel` |
| A query with no table name carries its connection | lakehouse |
| Routine inliner with `Calendar`, `FastDateParser` and `Date` millisecond recognisers | lakehouse |
| `CHANGE`/`EREPLACE` as regex-aware replace; named gaps for `parseFloat`, `COUNT`, `getDate` | lakehouse |
| Multi-statement `tDBRow` split | lakehouse |
| `routines_live.rs`: the routine's own Java (JDK 17 container, no network, UTC) vs the SQL in Trino | lakehouse |

### Implementation details worth remembering

- EKOS reads only the **leading string literal** of a URL. `"jdbc:mysql://" + context.host` names MySQL.
  `context.url` names nothing here: the lakehouse folds the default, and EKOS never guesses a run-time value.
- The `tJDBC*` category change does not move the census: the Talend census counts no categories. Fixtures B–E and
  the corpus census tests pass unchanged.

### Decisions

See RFC 0283 §Decisions. One deviation from the accepted text: oVirt's history-database queries were not run
live, because the engine views live in another repository and a check on empty tables proves little. oVirt end
to end is proposed for S8.

---

## Knowledge Captured

- **Measure the bar before writing it.** The plan's C4 criterion read well but matched 3 of 53 methods. A
  20-line scan of the corpus bodies showed what the gaps actually were: Calendar code, overloads, a rethrowing
  `try`.
- **Talend's `StringHandling.CHANGE` is `replaceAll`** (a regular expression). The lowering had mapped it to a
  plain `replace` since RFC 0267; no corpus use was affected.
- **A component with a query and no table name had no connection**, so MySQL queries were rewritten as
  PostgreSQL. A scoreboard cannot see that; reading one changed component's notes did.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/talend/src/catalogue.rs`, `job.rs`, `lib.rs` | JDBC family, `jdbc_engine`, `jdbc_url_engine`, tests |
| `ekos/docs/rfcs/0283-talend-coverage.md` | new: accepted, result |
| `TODO.md` | S7 done, follow-ups |
| `CLAUDE.md` | highest RFC 0283 |
| `docs/generated/ekos-self-documentation.html` | Talend: JDBC, routines, statements |
