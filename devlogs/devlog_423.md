# Devlog 423 — ekos-govern P6.10 (first slice): one search over assets, glossary terms and data products (RFC 0315 §6)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

`ekos govern search` and the MCP tool `ekos_govern_search` now rank assets, glossary terms and data products
together. Two signals are fused by reciprocal rank (RRF, k = 60, as RFC 0119):

- the name match the search already had;
- BM25 over each entry's search text: name, qualified name, description, glossary terms and synonyms, and sensitivity
  labels.

An exact name always leads. Filters are applied before ranking, so a filtered search is ranked among what it can
return:

| Filter | Values |
| --- | --- |
| type | an asset type, `term`, `product` |
| system, layer, domain | as before |
| label | new |
| owner | new |
| quality | `good`, `warning`, `failing`, `unverified` (new) |
| approval state | new |

**On iDempiere** (52,000 entries), with a release build:

| Measure | p50 | p95 |
| --- | --- | --- |
| The search step | 120 ms | 150 ms |
| A whole CLI call | 2.33 s | 2.41 s |

Most of the CLI call is opening the ledger (1.3 s) and the catalog (0.5 s), which a server that holds the catalog
pays once.

---

## P6.10 slice 1

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/search.rs` | see below |
| `ekos-read::govern` | `entries` (assets in index order, then terms, then products, each with text and facets); `search` rewritten over it; each asset's description in the cached index (`descriptions`, `INDEX_VERSION` 15): a table's, view's or routine's `description` / `comment`, a column's from its table's column list, cut to 400 characters |
| CLI | `ekos govern search` gains `--label`, `--owner`, `--quality`, `--state`; `--type term\|product`; results show state, quality and labels |
| MCP | `ekos_govern_search`'s schema and description cover the new kinds and filters; `ekos_govern_asset`'s description now names the facets built since P6.4 |

What `search.rs` holds:

- **`tokens`:** lower-cased runs of letters and digits, with a plain plural folded.
- **`Bm25`:** an inverted index over entries.
- **`by_name`:** the name ranking: exact name, then prefix, then the name contains the query, then the key does.
  Within one class the kind decides (term/product, table/view/mart, routine/code, column, system), then the shorter
  key.
- **`search`:** fuses the two by RRF. An exact name leads; ties go by kind, then key. An empty query lists every
  admitted entry in key order.

### What an entry's facets are

| Facet | Asset | Term | Product |
| --- | --- | --- | --- |
| domain | the domain that takes it (P6.5) | its domain | its domain |
| owners | its domain's owners | its owner and its domain's owners | its owner |
| labels | its own; a table's are its columns' (P6.7) | — | — |
| quality | the band of its own rules, a table's including its columns' (P6.8); `unverified` overrides | — | its tables' band |
| state | — | draft / approved / changed / deprecated | proposal / draft / published / changed |

### Found while testing, and decided

- **An exact name leads.** Plain RRF weighs both signals equally. The product `receivables_by_customer` named
  "customer" in its name and its text, and outranked the glossary term named exactly `customer`. A person who types
  a name wants that thing, so an exact name is sorted first, then the fused score.
- **Plurals fold.** "customer" did not find a table described as "customers and suppliers". Both the query and the
  text now drop a plain trailing `s` (words longer than 3, not `ss`): `addresses` and `address` meet as `addresse`.
  No other stemming.
- **A kind tie-break.** When names match equally, a table outranks its columns. On equal fused scores, a BM25 tie
  can give two entries mirror-image ranks and exactly equal sums. The kind then decides before the key does.

### What the estates show

**Dolibarr:**

- **Filters:**
  - `--type product` lists the three proposals (quality good);
  - `--quality warning --layer silver` lists the six warning tables, one of them labelled `phone, postal_address`;
  - `--label email --type table` finds 133 tables.
- **"invoice" leads with columns** such as `invoice_id`, then `llx_categorie_invoice`. The main invoice table is
  `llx_facture` and its name is French, so "invoice" reaches it only through a description or a glossary synonym.
  Dolibarr has neither, and a glossary term `invoice` with synonym `facture` would bridge it. Search does not
  translate names, and it should not invent synonyms.

**iDempiere:** `C_BPartner`, `C_Invoice`, `AD_User` lead with their live tables. `email` leads with
`ad_user.email`.

### Tests

**Pure (`tests/search.rs`, 6 tests):**
- tokens and the plural fold;
- the exact name first, and a term found by a synonym;
- filters applied before ranking;
- an empty query lists in key order;
- the same order every time, and in reversed build order;
- a table before its columns on equal name matches.

**End to end:** `search_reads_descriptions_and_filters_by_label`. On TPC-DS:
- a column is found through its comment;
- `--label email` returns exactly the labelled column and its table;
- the exact name leads;
- an unknown type is refused.

### Not in this slice

- **A vector signal.** Entries have no embeddings. The ledger's vector index is over objects, and neither estate has
  embeddings.
- **Browse by product and by system** as console views (P6.11).
- **Holding the catalog open** in the MCP server and the console, so a search pays 120 ms rather than 2 s.

---

## Knowledge Captured

- **On iDempiere with a release build,** opening the ledger takes 1.3 s per CLI call. The review state refresh takes
  0.2 s, the cache key (ledger counts) 0.2 s, reading the 14 MB cached index 0.05 s, and building the catalog
  0.05 s.
- **The BM25 index** over 52,000 entries takes about 100 ms to build. Caching it beside the catalog in a long-running
  server is the next saving.
- **A debug build is about 8× slower here** (15 s a call, 10.6 s of it opening the ledger). Measure latency on a
  release build.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/search.rs`, `lib.rs` | search |
| `ekos/crates/govern/tests/search.rs` | tests |
| `ekos/crates/read/src/govern.rs` | descriptions in the cache; `entries`; `search`; `INDEX_VERSION` 15 |
| `ekos/crates/cli/src/app.rs`, `commands/govern.rs`, `commands/mcp.rs` | filters; result lines; tool schema |
| `ekos/crates/cli/tests/govern_e2e.rs` | search over descriptions and labels |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | search |
