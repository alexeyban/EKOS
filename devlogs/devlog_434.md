# Devlog 434 — EKOS Studio P7.10: every Superset chart and dashboard in the catalog

**Date:** 2026-12-24
**PRs:** none (pushed to main): f849c567; the lakehouse side is ekos-lakehouse 99e339c
**Branch:** main

---

## Summary

The governance catalog now has BI assets. `lakehouse dashboards sync` records every Superset dashboard and chart,
whoever made them, with edges from each chart to the tables it reads and to its dashboards. ekos-govern makes them
assets of type `dashboard` and `chart` in a new `bi` layer, so they appear in catalog search, on asset pages and
downstream in lineage. On the Dolibarr estate, a dashboard made by hand appeared in the catalog and downstream of
the gold model and the bronze table, and left the catalog when it was deleted in Superset. That is RFC 0319's exit
for P7.10.

---

## P7.10 — the catalog side

### What was built
| Part | Change |
| --- | --- |
| `kir/src/custom_kinds.rs` | registry rows `LakehouseDashboard`, `LakehouseChart` (structurally keyed by the tool's id) |
| `govern/src/assets.rs` | `AssetType::Dashboard`, `AssetType::Chart`, `Layer::Bi`; `classify` makes `bi/<tool>/dashboard|chart/<id>` from `tool` + `bi_id`; `removed` → no asset |
| `govern/src/lineage.rs` | `NOT_YET` updated: charts are drawn; one measure's path stays `lakehouse trace` |
| `govern/tests/lineage.rs` | a chart and its dashboard downstream of a gold table, outside the current compile; a removed chart counted as outside, never drawn |
| `read/src/govern.rs` | `INDEX_VERSION` 19 |
| `rdf-gen/ekos.ttl` | regenerated for the two rows |
| console | `TYPES`/`LAYERS` in `catalog-shared.ts` and `routes/catalog.py`; a test that `type=dashboard|chart` with `layer=bi` reaches `govern search` |

### Decisions
- One new layer, `bi`, rather than placing BI under `application`. Domain coverage and health still count BI
  assets; only `external` is excluded from them.
- The asset's qualified name uses the tool's id, not the title, because titles repeat and change.

---

## Knowledge Captured

- Write the kinds the catalog reads before the extension that writes them: ekos-lakehouse builds against EKOS
  `main`, so the catalog change was pushed first (f849c567) and the lakehouse pin moved after.
- `gh run list --commit` needs the full SHA. With a short one it lists nothing, which looks like "no runs yet".

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/kir/src/custom_kinds.rs`, `ekos/crates/rdf-gen/ekos.ttl` | two kinds |
| `ekos/crates/govern/src/{assets,lineage}.rs`, `tests/lineage.rs` | BI assets |
| `ekos/crates/read/src/govern.rs` | index version |
| `web/ui/src/pages/catalog-shared.ts`, `web/api/app/routes/catalog.py`, `web/api/tests/test_catalog.py` | filters |
| `ekos/docs/rfcs/0319-studio-superset-integration.md`, `TODO.md`, `docs/REFERENCE.md`, self-documentation, `CLAUDE.md` | records |
