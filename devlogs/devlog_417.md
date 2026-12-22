# Devlog 417 — ekos-govern P6.4: the asset index, stable ids, asset pages (RFC 0315)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

The owner accepted RFC 0315–0318 and decided that everything in Phase 6 is open source (G9). P6.4 adds the
catalog's first layer, built from the ledger with no new analysis:

- every data asset EKOS compiles gets a qualified name and a stable id;
- a page per asset;
- the CLI commands `ekos govern search` / `asset` and the MCP tools `ekos_govern_search` / `ekos_govern_asset`.

The catalog's size on the two estates:

| Estate | Assets | Tables | Columns | Code units | Systems | Other |
| --- | --- | --- | --- | --- | --- | --- |
| iDempiere | 13,836 | 1,229 | 48,307 | 1,662 | 8 | 494 views, 234 routines |
| Dolibarr | 22,036 | 2,222 | 17,122 | 2,542 | 6 | 140 routines, 3 marts |

Building the index cold takes 27.6 s on iDempiere. After that a search takes 1.7 s and a page 2.1 s, from a
cached index.

Running the index on real data found three naming defects in my first version. Each is fixed and tested.

---

## RFC 0315–0318 accepted; P6.4

### What was built

| Part | Does |
| --- | --- |
| `crates/govern` (new, pure: `kir`, `serde`, `uuid`) | `assets::build`: objects and relationships → `Index` of assets with types, qualified names, layers and ids (UUID v5 of type and qualified name). `facets::page`: one asset's page |
| `ekos-read::govern` | the catalog over a store: `compiled_ids` (the latest compile's ids, read for ids only), `cache_key`, `build_index`, `dialect_for` (`[recover.sql]`'s rules), `search`, `asset` (point reads: the asset's objects and their relationships by id) |
| `ekos govern search [q] [--type] [--system] [--layer] [--limit] [--json]`, `ekos govern asset <qualified name\|id> [--json]` | `commands/govern.rs`; class read in the catalogue. The index is cached in `<state>/govern/assets.json` under its key, written by this layer (ekos-read writes nothing) |
| MCP `ekos_govern_search`, `ekos_govern_asset` | read-only, in `SCOPE_REFUSED_TOOLS` (see Decisions) |
| `custom_kinds::REGISTRY` | `GovernDomain`, `GovernTerm`, `GovernLabel`, `GovernRule`, `GovernProduct`, `GovernPolicy`, `GovernRequest`, all structurally keyed; a test holds them equal to `ekos_govern::KINDS` |
| `crates/cli/tests/govern_e2e.rs` | through the binary on the TPC-DS fixture: search, a table page (a column's comment, foreign keys, the view that reads it), a column page by id, the cached answer byte-identical, and a table removed from the scripts leaving the catalog while the ledger keeps its object |

### Asset names

| Asset | Qualified name |
| --- | --- |
| Live catalog table or view | `<database entry>/<schema>.<name>` (`dolibarr_db/dolibarr.llx_societe`) |
| Script table | `script/<dialect>/<name>`. A view or routine without a dialect takes its file's from `[recover.sql]` |
| dbt source | `lakehouse/bronze/<source>.<table>` |
| dbt model | `lakehouse/{silver,gold}/<name>` |
| Trigger | `…/<table>.<trigger>` |
| Mart | `mart/<name>` |
| Code that reads or writes data | `code/<language>/<Class>::<method>` |
| Column | the table's name `.<column>` |
| System | its name |

**Shared names:** objects that claim one qualified name stay on one asset (`also`), counted per kind in
`shared_names`. Examples are a view every migration script redefines, or one PostgreSQL function in ten
`functions-*.sql` files.

### Found on real data and fixed

1. **Triggers named alone:** 1,192 Dolibarr objects were "duplicates", because one trigger name
   (`update_customer_modtime`) is reused on dozens of tables. A trigger is now named with its table, and a
   duplicate is kept in `also`, never dropped. Routines went from 9 to 140.
2. **PHP methods named alone:** `__construct` alone names 1,255 Dolibarr methods. A code symbol is now
   `<owner>::<name>` (or its own `qualified_name`). Code assets went from 1,498 merged to 2,542.
3. **Tables from documents:** the document connector emits a `Table` per table inside a PDF
   ("Compiere_with_JasperReports.pdf: table 1", with `page` and `rows`). Those are document content and are
   skipped.

A fourth case is the same table in several layers. Code links its reads and writes to the table its **scripts**
declare, not to the live copy (`NameIndex` prefers a file definition), so the live table's page showed no lineage.
On Dolibarr the script copy of `llx_societe` has 14 writers and 521 readers. Each page now carries **`elsewhere`**:
the same table in its other layers, matched by name and marked unconfirmed (RFC 0315 §3.1), plus the silver model
built on its bronze copy.

### Measurements (release build)

| Estate | Cold build | Search, cached | Page | Cache file |
| --- | --- | --- | --- | --- |
| iDempiere (`--project idempiere`) | 27.6 s, 3.2 GB | 1.7 s, 370 MB | 2.1 s (`c_order`: 92 columns, 98 downstream, 47 references) | 14 MB |
| Dolibarr | 11.0 s, 1.55 GB | 0.9 s, 248 MB | 1.0 s | 5.4 MB |

The cold build reads the whole ledger, and peak memory follows. The 3.2 GB includes reading the 408 MB compiled
model for its ids. The build runs again only when the ledger or the compile changes.

### Decisions

- **The MCP tools are refused to a restricted reader for now.** A page carries review items and sign-off counts
  read from `<state>/review/state.json`, which a read scope does not narrow. Refusing meets RFC 0315 §7 ("sees
  nothing outside its scope") until a scope-aware page exists. The objects themselves come through the store, so
  the step to scoped is the review part only.
- **Only the current compile counts.** The latest compile's ids are read from `ckm/model.json` for ids only (serde
  skips the rest); `Lakehouse*` and `Govern*` objects, which no compile writes, are always current.
- **No silent merges.** Identity across layers is shown as `elsewhere`, unconfirmed, never as one asset. Merging is
  the identity review's (RFC 0029).
- **Facets not built yet are named** in `not_yet`: owner and domain (P6.5), terms (P6.6), labels (P6.7), quality
  (P6.8), policies (P6.17). They are never shown as empty lists.

---

## Knowledge Captured

- `ReadsFrom`, `WritesTo` and `FeedsInto` are **custom** relationship kinds, and `View`, `Procedure` and `Trigger`
  custom object kinds. Compare kinds by name (`ekos_govern::assets::is`). `KirId` has no `Ord`: use hash maps.
- Script `Table` objects carry `dialect` but no `source_path`. `View` objects carry `source_path` but no dialect,
  and `File` objects `Contains` only the view, not the tables. The dialect of a file is therefore `[recover.sql]`'s
  rule for its path, as `resolve_dialect_name` applies it.
- In a project with `[[sources]]`, dbt objects carry `dbt_project: "<source>:dbt"`; with `observe paths = ["."]`,
  `"pipeline/dbt"`. ekos-lakehouse's `lakehouse graph check` matched only the second (fixed there, f0158f9).
- **EKOS findings, not fixed here:**
  - Dolibarr's `install/pgsql/functions/*.sql` routines are labelled `language: mysql`;
  - a Dolibarr trigger's `DependsOn` resolves to the dbt source object named like its table, not the script table.

  Both are name-resolution questions for the RFC 0323 analyzer and `procedure_lineage`.
- The review cache key pattern (ledger entry, object and relationship counts) is reused for the asset index; any
  append moves it.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/*` | new crate: assets, facets, tests |
| `ekos/crates/read/src/govern.rs`, `lib.rs`, `Cargo.toml` | catalog loading, cache key, search, asset |
| `ekos/crates/cli/src/commands/govern.rs`, `mod.rs`, `app.rs`, `catalogue.rs`, `mcp.rs` | `ekos govern`, two MCP tools |
| `ekos/crates/cli/tests/govern_e2e.rs` | end to end on the TPC-DS fixture |
| `ekos/crates/kir/src/custom_kinds.rs` | seven `Govern*` rows |
| `ekos/Cargo.toml` | workspace member and dependency |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | the governance catalog section |
| `TODO.md` | P6.4 |
