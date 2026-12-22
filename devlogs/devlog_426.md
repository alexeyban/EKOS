# Devlog 426 — ekos-govern P6.13 (first slice): lineage for readers — CLI, MCP tool and console page

**Date:** 2026-12-23
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

`ekos govern lineage <asset>` shows where an asset's data comes from and what uses it. The same answer is the MCP
tool `ekos_govern_lineage` and a console page, opened from an asset page's "Follow its lineage" (RFC 0317 §2):

| Level | Follows |
| --- | --- |
| table | compiled relationships: code that writes a table, tables read by code, routines and views, views and models built from a table, bronze loads of a source table |
| column | bronze copies and dbt `column_lineage` |

- **Data-flow orientation:** every edge points the way data moves and says how it is known.
- **Overlays:** each node shows its sensitivity labels and its own quality band.
- **Honesty:**
  - matches made by name are marked unconfirmed;
  - steps to objects the catalog has no asset for are counted by kind, never drawn;
  - measures and charts are named as not built yet, because they live in ekos-lakehouse.

The same day, the pending checks from P6.12 were closed:

- CI passed on `ee3863c5`, the first green run since P6.7.
- The **Audit** workflow had been red since ekos-govern was added: `tests/integration/Cargo.lock` was stale under
  `--locked`. `165b1457` refreshed it, and Audit and SonarCloud passed.

---

## P6.13 slice 1 — the reader's lineage

### What was built

| Component | What |
| --- | --- |
| `govern/src/lineage.rs` | `tables` and `columns` (pure), `Graph` / `Node` / `Edge`, `Direction`, `Level`, `Overlays`, `MAX_DEPTH` 8, `MAX_NODES` 400, `NOT_YET` |
| `govern/tests/lineage.rs` | 4 tests: writer→source→bronze→silver→gold with overlays and orientation; column level forward and back; the node cap; a routine's statement |
| `read/src/govern.rs` | `lineage(c, ledger, args)`; `Catalog::column_edges` kept; `outside_kinds` |
| `cli` | `ekos govern lineage` (catalogue `read`), MCP `ekos_govern_lineage` (`SCOPE_REFUSED_TOOLS`), e2e on TPC-DS |
| `web/api` | `GET /catalog/lineage`; readproc allows `govern lineage --json [--direction|--depth|--level v] -- <name>` |
| `web/ui` | `CatalogLineage.tsx` (SVG, one column per signed step, boxes outlined by quality band, dashed by-name edges, an edge list, re-root on click), `lineage-shared.ts`; link from the asset page |

### Implementation details worth remembering

- **`flow(r)`** turns each relationship kind into (upstream, downstream):
  - `DependsOn a→b` is b→a;
  - `ReadsFrom code→t` is t→code;
  - `FeedsInto a→b` is a→b;
  - `WritesTo code→t` is code→t.

  The asset page's lists use the same kinds, but sort them into up and down per side instead.
- **Source and script twins are one table.** On Dolibarr, PHP writes resolve to `script/mysql/llx_societe`, not to
  the live `dolibarr_db/dolibarr.llx_societe`, so the live table showed nothing upstream. `objects_of` adds the
  same-named table of the other layer to the walk.
- **A routine's statement counts as its routine:** `container` follows a `Contains` edge into the statement. On
  iDempiere `c_invoice` this cut the uncatalogued statement steps from 30 to 11.
- **Trigger attachments are skipped.** A trigger `DependsOn` the table it fires on; that is not data moving, but
  it made the trigger look like a consumer downstream of bronze. What a trigger writes stays. A mutation run showed
  the test catches this.
- **Origin `name`:** `same_table` (table level) and `copied` (column level) come from matching names, not from
  code. The asset page already called them "by name, unconfirmed", and the lineage page now says the same.
- **Quality is looked up by node name.** A column first showed its table's "good" in the browser, which reads as
  if the column was checked. Now a column has a band only when rules cover it.
- **Complexity:** the first `tables` / `columns` scored 67 / 52 against the limit of 30. They were split into
  `reached`, `table_step`, `walk_tables`, `column_starts`, `column_edge` and `walk_columns`.

### Measured (release build, read-only on the real estates)

| Estate, asset | Query | Result |
| --- | --- | --- |
| Dolibarr `dolibarr_db/dolibarr.llx_societe` | both ways, 2 steps | 298 nodes, 622 edges, 1.48 s, 168 MB |
| Dolibarr `llx_societe` | column level, down, 3 steps | 306 nodes, 0.80 s |
| iDempiere `c_invoice` | 3 steps | 101 nodes, 248 edges, 8.4 s, 370 MB; outside: 98 `TransformNode`, 11 `ProcedureStatement` |

iDempiere has nothing upstream of `c_invoice`, and that is correct. Its writes go through the Java `PO` layer, which
the compiler records as `WriteBehaviour`, not `WritesTo` edges.

### Decisions

- **Layout by signed step, not by layer.** The RFC says "left to right by layer", but code reads from gold too, so
  laying out by layer would draw some edges backwards. Laid out by step, every edge runs left to right, and each box
  shows its layer.
- **SVG rather than the force-graph component.** A layered, deterministic drawing is what a reader follows; a force
  layout moves every time.
- **`SCOPE_REFUSED_TOOLS`, not `SCOPED_TOOLS` as the RFC says.** Labels come from the review state file, which no
  read scope covers. This is the same reason as for the other govern tools.

---

## Knowledge Captured

- **A trigger is over-linked at compile.** Dolibarr's `update_customer_modtime` is a `DependsOn` of three
  same-named tables: the bronze dbt source, an iceberg-qualified script name and the script table. This is the
  compiler's name resolution, not ekos-govern; it is recorded in TODO.
- **`outside_kinds` explains what is missing.** Without it, "128 steps outside" on iDempiere looked like a bug.
  Naming the kinds showed they are transformation-IR query steps and statements.
- **A green SonarCloud gate is not CI.** Check every workflow of a commit (`gh run list --commit <sha>`), including
  Audit: a new workspace crate needs `tests/integration/Cargo.lock` refreshed.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/lineage.rs`, `lib.rs` | the lineage core |
| `ekos/crates/govern/tests/lineage.rs` | 4 tests |
| `ekos/crates/read/src/govern.rs` | `lineage`, `Catalog::column_edges`, `outside_kinds` |
| `ekos/crates/cli/src/app.rs`, `commands/govern.rs`, `commands/catalogue.rs`, `commands/mcp.rs` | CLI, catalogue row, MCP tool |
| `ekos/crates/cli/tests/govern_e2e.rs` | lineage e2e |
| `web/api/app/routes/catalog.py`, `readproc.py`, `tests/test_catalog.py` | route, allowlist, 2 tests |
| `web/ui/src/pages/CatalogLineage.tsx`, `lineage-shared.ts`, `CatalogLineage.test.tsx`, `CatalogAsset.tsx`, `main.tsx`, `styles/explore.css` | page, layout, 4 tests, link, route, styles |
| `tests/integration/Cargo.lock` | refreshed (separate commit `165b1457`) |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | docs |
