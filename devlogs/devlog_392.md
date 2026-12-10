# Devlog 392 — Data models at three levels and the data dictionary (RFC 0293)

**Date:** 2026-12-10
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

RFC 0293 is built.
- **Source (EKOS):** the estate gains a conceptual model, a logical model per functional area, a physical model and
  a data dictionary.
- **Target (ekos-lakehouse devlog_49):** lakehouse-docs gains the same three levels, a dimensional model, the history
  strategy, naming conventions and an extended dictionary.

On iDempiere composed with the Pagila fixture:
- all eleven artifacts are *generated*, and the coverage headline goes from 2 to 8 of 20 Must artifacts;
- all 61 new diagrams render with `mmdc`, no link is broken among 39,606, and a rerun writes nothing.

The composer also learned to keep an artifact's detail pages when the generator did not write the artifact's own
page.

---

## RFC 0293 — source side (`docs-gen/src/estate/models.rs`)

### What was built

| Page | Content |
|---|---|
| `conceptual-model.md` | Entities = in-scope tables minus classes translation/log/config/transient; `<H>LINE` / `<H>_LINE` with an FK to `<H>` folds into it; one relationship per entity pair, labelled with the key column's business name; >40 entities → area overview (`flowchart`, relationship counts) + one `erDiagram` per area |
| `logical-model.md` + `logical-model/<area>.md` | Logical types (identifier, flag, code, timestamp, date, amount, quantity, number, text) with the rules on the page; PK/FK markers; cardinality parent→child from the FK column's nullability and uniqueness; convention columns stated once; coded columns link to the table page's `#codes` |
| `physical-model.md` | Per area: tables, columns, PKs, FKs, check constraints; engine types in use; the RFC 0255 declared-keys limit; indexes/partitions/tablespaces stated as not recorded |
| `data-dictionary.md` + `data-dictionary/<area>[-n].md` | One row per column: type, nullable, logical type, business name, description, allowed values (code list `V = meaning` ×8 then a link, `Y`/`N` for model booleans, checks naming the column, `→ table`) |

`passport::coded_values` gives a table's code lists through the licence gate. `ESTATE_VERSION` is now 4, and the
estate home links the four pages and counts business entities. In the profile, DM-SRC-CON/LOG/PHY/DICT are
`generator: estate`.

### iDempiere

- 546 entities after leaving out 210 config and 74 translation tables and folding 42 line tables.
- 1,464 relationships.
- 29 areas. The dictionary has 40 pages, the largest 185 KB.

### Decisions

- **Convention columns are measured**: at least half of the in-scope tables, and at least 5 of them. A
  product-specific list was rejected because it would not transfer to another estate.
- **Entities are named after tables.** The application model has column business names but no table or window
  name.
- **Dictionary pages are split at about 1,000 columns, never inside a table.** Unsplit, the `AD` area was 850 KB.

---

## Composer: detail without its page

The composer test exposed this. If lakehouse-docs writes `target/**` but not `target/physical-model.md` (an
older version), DM-TGT-PHY was *missing*, so every silver and gold page it covers was dropped from the tree. A
generator artifact whose page is absent but whose covered pages exist is now *partial*, with a covered page
standing in, like a pending artifact.

---

## Knowledge Captured

- **A cached Mermaid CLI exists on this machine**: `~/.npm/_npx/668c188756b835f3/node_modules/.bin/mmdc`. With
  `-i page.md -o out.md` it renders every block of a Markdown file in one browser session: 32 pages in a few
  minutes. lakehouse-docs' own render test is skipped without `mmdc` on `PATH`.
- `ModelTable` objects are keyed by the `table_name` property, not their name. A test fixture without it silently
  has no business names.
- **Gold columns have no `data_type` in dbt YAML.** Their source column's type, through lineage, is the only
  honest type, and only when there is exactly one source type.
- lakehouse-docs already had 48 ruff findings before this change. Compare the count with the committed tree before
  fixing anything.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/src/estate/models.rs` | New: the four source pages (+ tests) |
| `ekos/crates/docs-gen/src/estate/passport.rs` | `coded_values` |
| `ekos/crates/docs-gen/src/estate.rs` | Module, home links and count, `ESTATE_VERSION` 4, model-pages test |
| `ekos/crates/docs-gen/src/compose.rs` | Detail without its page stays as a stand-in; fixtures and expectations |
| `ekos/crates/docs-gen/profiles/data-project.yaml` | DM-SRC-* `estate`; DM-TGT-*, REF-NAMING `lakehouse-docs` |
| `ekos/docs/rfcs/0293-*.md` | Status and implementation notes |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | RFC 0293 |
