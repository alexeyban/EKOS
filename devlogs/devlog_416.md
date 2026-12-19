# Devlog 416 — Phase 4 starts: can Rust replace Trino? Three spikes and four RFCs (RFC 0308–0311)

**Date:** 2026-12-19
**PRs:** — (direct to `main`)
**Branch:** main — EKOS (RFCs), ekos-lakehouse (`spikes/native-engine`, devlog_63)

---

## Summary

Phase 4 of the Data Platform program replaces Trino, Polaris and SeaweedFS with Rust parts behind an engine
profile. The three spikes ran against real iDempiere data and the plan holds: iceberg-rust writes everything we
need without a fork, DataFusion builds the same 849 silver tables, and our own small runner is the only silver
option that worked. Two things in the plan were wrong, and the endpoint has a security hole to close first.
RFCs 0308–0311 are written and **wait for acceptance**; there is no product code.

---

## The spikes

| Spike | Result |
|---|---|
| P4.1 write path | copy-on-write, position deletes, replace, compaction, widening, expiry: equal in iceberg-rust, Trino 483 and Spark 4.0.1; the same on Lakekeeper + RustFS |
| P4.2 SQL | silver 849 of 849, gold 4 of 4, load expressions 849 of 849, row checksums 849 of 849; **27 of 53 direct probes differ** |
| P4.3 runner | own runner; dbt v2 needs a fork for DataFusion, and with DuckDB it fails on every rebuild |
| Endpoint (extra) | `psql` works; any client could write a file on the host; Superset cannot browse it yet |

### Decisions

- Numbers 0308–0311, as RFC 0299 reserved. The plan's 0279–0282 were taken.
- **Equality deletes are never written:** 0.05 s to write, 34 s to read back, against about 1 s for the others.
- Own silver runner; gold stays on DuckDB; a separate `ekos-lake` binary.

### What the plan had wrong

- "Silver upserts by key with a `MERGE`": every generated silver and gold model is a `table`. Merge exists only in
  translated Pentaho / Talend models and opt-in history.
- "The loader reuses ekos-cdc's snapshot readers": they are private to each connector and emit JSON events.

---

## Knowledge Captured

- **iceberg-rust's transaction cannot be extended from outside, but its parts can be assembled.** Manifest
  writers, the list writer, `TableUpdate` and `TableRequirement` are public; post them to the REST commit
  endpoint, or compare-and-swap an `iceberg_tables` row.
- **iceberg-rust scans with the current snapshot's schema, not the table's.** A column just added is missing
  until the next write.
- **`expire_snapshots` in iceberg-rust deletes no file**, and `FileIO` cannot list a prefix.
- **A create request without a partition `spec-id` is a bare 400 from Polaris.**
- **Trino 483 writes pages that Iceberg 1.10's vectorised Spark reader refuses** (`DELTA_LENGTH_BYTE_ARRAY`). This
  is the stack of today, not the new one: Spark users need `spark.sql.iceberg.vectorization.enabled=false`.
- **Equal tables do not prove equal engines.** iDempiere passes 849 of 849 while DataFusion truncates 2.5 to 2,
  wraps `bigint` overflow, and returns the format string from `to_char`. Probe the expressions, not only the estate.
- **DataFusion's `timestamp with time zone` is a plain timestamp** unless `execution.time_zone` is set.
- **A "read-only" DataFusion endpoint is not:** `COPY (SELECT 1) TO '/path'` writes a file. A probe that fails on
  syntax proves nothing about safety; the first version of this one did.
- **PyPI `dbt` 2.x is proprietary; `dbt-oss` is the Apache one.**
- PostgreSQL started with `LANG: C` creates SQL_ASCII databases; Lakekeeper refuses them.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0308`–`0311` | New, proposed |
| `TODO.md`, `CLAUDE.md` | Phase 4 tasks; RFC status |
