# Devlog 399 — PostgreSQL enum labels in the estate (RFC 0298 follow-up)

**Date:** 2026-12-12
**PRs:** direct to main
**Branch:** main

---

## Summary
RFC 0298's rule R2 wants a coded column's values on its page. For a PostgreSQL enum column
(Pagila's `film.rating`, type `mpaa_rating`) the estate showed only the type name: pg-live listed
the enum type but never read its labels. The labels now travel from `pg_enum` to the column row and
the table's codes section.

---

## Enum labels from the live catalog to the page

### Problem / motivation
After RFC 0298 the merged source page for `film` said `mpaa_rating` and "5 distinct when profiled";
the five values appeared only on the lakehouse's silver page, which read them from a dbt test.

### What was built
| Component | Change |
|---|---|
| `pg-live/src/catalog.rs` | the user-type query reads each enum's labels (`json_agg(enumlabel ORDER BY enumsortorder)`) into the type's detail `labels`, each redacted like other catalog text |
| `plugins/postgres/src/lib.rs` | `normalize` puts an enum's labels on every column whose `format_type` names it (bare, or `schema.type`, quoted or not) as `values`; an array of the enum is not the enum |
| `recovery/src/oracle_catalog_analyzer.rs` | the column's `values` become `enum_values` on the `Table`; `LOGIC_VERSION` `oracle-catalog/7` |
| `docs-gen` `passport::coded_values` | `enum_values` are the column's allowed values when no `EnumMeaning` or application model covers it (label `None`) |
| `docs-gen` `estate::column_values` | a list with no label at all is written `one of `G`, `PG`, …` (up to six) instead of repeating "label unknown" |

### Decisions
- Labels are part of the type's definition, read from the catalog — not a value read from a row, so
  the "no data value leaves the database" rule holds.
- The labels stay on the column, not on a separate `Enum` object: the estate's readers look at the
  column, and identity has nothing new to merge.

---

## Knowledge Captured
- `format_type` writes a type bare when its schema is on the session's `search_path` and
  `schema.type` otherwise; match both, and skip `type[]`.
- A list in which no value has a label says more as one "one of …" phrase than as one "(label
  unknown)" per value; the codes section still lists them row by row.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/pg-live/src/catalog.rs` | enum labels in the user-type query, `type_detail` |
| `ekos/plugins/postgres/src/lib.rs` | `enum_labels`, `enum_of`, column `values`; test |
| `ekos/crates/recovery/src/oracle_catalog_analyzer.rs` | `values` → `enum_values`, version 7 |
| `ekos/crates/docs-gen/src/estate/passport.rs` | enum values in `coded_values`, codes-section lead |
| `ekos/crates/docs-gen/src/estate.rs` | unlabelled lists in `column_values`; test |
| `TODO.md` | follow-up ticked |
