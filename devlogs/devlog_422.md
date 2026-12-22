# Devlog 422 — ekos-govern P6.9 (first slice): data products, drafted from approved mart specifications (RFC 0318 §4)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

A data product is now drafted from an approved mart specification, never invented. Everything in the draft is read
from facts the lakehouse already wrote:

| Part of the draft | Comes from |
| --- | --- |
| Purpose | the specification's own text |
| Contents | the compiled gold model's columns: grain columns are dimensions, the rest measures |
| What it reads | the requirement approval |
| Its approvals | both lakehouse approvals, checked against each other |
| Quality | its gold table's score (P6.8) |
| Freshness | the last gold run observed |

**Publishing is the owner's act:**
- it is human-only and owner-only;
- it is refused while the product lacks an owner, a purpose, how to get access, or a merged model built from the
  approved specification;
- the publication is bound to the product's digest, so an edit leaves the product `changed`.

**Dolibarr:** three products are proposed: purchases per supplier and month, receivables per customer, sales per
product and month. Each sits at 100 % quality (2 of 2 mart reconciliations). Each still needs an owner and a way to
get access before it can be published.

Their specifications were approved, and their models merged, by an unattended agent run. The product page says so
verbatim: "claude-agent (unattended run; not reviewed by a person)". Nothing was written to either estate: writing
a product and publishing it are the owner's acts.

---

## P6.9 slice 1

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/products.rs` | `Product` ↔ `GovernProduct` (id = UUID v5 of the name; the registry row already existed); see below |
| `ekos-read::govern` | `products` (written products and proposals), `product` (the page), `find_product`. The cache carries products and drafts (`INDEX_VERSION` 14) |
| `ekos govern product list\|show` (read), `add` (write), `publish` (review, human-only, `review_guard::HUMAN_ONLY`) | — |

What `products.rs` holds:

- **`Product`:** purpose, owner, domain, tables, contents with roles, reads, terms, access, `Spec`, `Publication`.
- **`digest`:** what a publication is bound to. It covers everything a consumer relies on, including the spec's
  digest, but not who wrote the version.
- **`status`:** draft, published or changed.
- **`missing_for_publication`.**
- **`proposals`:** one draft per mart that has a requirement approval.
- **`latest`, `history`.**

### Where each part of a draft comes from

| Part | Source | When it is absent |
| --- | --- | --- |
| purpose | the specification `Document`'s text (`excerpt`): the document whose front matter names the mart (RFC 0221) | empty, and publication is refused |
| contents | the gold asset `lakehouse/gold/gold__<mart>`'s columns; the front matter's `grain` marks dimensions, the rest are measures | none listed |
| reads | the requirement approval's `needs`, resolved to silver assets: `dolibarr__x`, `dolibarr.x` or a bare `x` with exactly one `<schema>__x` model | kept as written |
| approvals | the requirement approval (`by`, `at`, the specification's SHA-256) and the merge approval (`by`, `at`, `requirement_digest`) | **no requirement approval means no product** |
| model built from the spec | merge `requirement_digest` == requirement `digest` | false, and publication is refused |
| quality | the P6.8 score over the product's tables | "no rules" |
| freshness | the latest gold `LakehouseRun` of each table, labelled observed | `freshness_stated` stays null: the schedule is in the Dagster code and its settings, not the ledger |
| owner, domain, terms, access | a person (`product add`) | the draft never fills them |

### Checked on Dolibarr

- **The specifications match:** the three requirement digests equal the SHA-256 of the current
  `pipeline/marts/*.md` files.
- **The models match:** each merge records the same digest, so `model_matches_spec` is true for all three.

### Decisions

- **No product without an approved specification.** A mart that was drafted but never approved is not offered as a
  product. RFC 0318 §4 drafts from the approved specification only.
- **Contents from the compiled model, not the specification's `measures`.** Front matter keeps scalars and lists
  only (RFC 0221, tested), so `measures:` and `dimensions:` maps never reach the ledger. Taking them would mean
  widening the documents connector, which needs an observer version bump and a re-observation of every workspace.
  The model's columns are what consumers query anyway; definitions are slice 2.
- **The agent's approval is shown, not judged.** The page prints `approved_by` verbatim. The human gate is on
  publication: an agent cannot publish, through MCP or an API token.
- **Publication binds the spec digest too.** A product published over specification A reads `changed` when it is
  rewritten over specification B.

### Tests

**Pure (`tests/products.rs`, 5 tests):**
- a draft from spec and model;
- no approval, no product;
- a merge from another spec blocks publication. Mutation-checked: forcing `model_matches_spec` makes it fail;
- publication bound to purpose, contents, access, owner and spec digest, but not `changed_by`. Mutation-checked:
  dropping the owner from the digest makes it fail;
- a round trip through the ledger, where the newest version wins.

**End to end (`govern_e2e.rs`, 2 tests):** the lakehouse's mart facts are planted in a compiled TPC-DS ledger, then
the binary is driven:
- a proposal cannot be published;
- a draft without access cannot be published, and the error names what is missing;
- another person cannot publish it;
- the owner can, and the history holds 3 versions;
- an edit makes it `changed`;
- a model merged from an earlier specification is refused.

### Not in this slice

- **Exports:** DCAT through the RDF writer, and Open Data Contract Standard YAML per product.
- **Dashboards** as product contents.
- **Measure definitions** from the specification.
- **A stated freshness** from the plan's schedule. That needs the lakehouse to record the schedule as a fact.
- **The product's place in domain roll-ups** and estate health.
- **MCP:** like labels and quality, products are reachable through the CLI and the asset page. The tools stay
  `ekos_govern_search` / `ekos_govern_asset` until P6.10's search covers products.

---

## Knowledge Captured

- **Two `LakehouseApproval` subjects** concern marts:
  - `mart requirement`: `by`, `at`, `digest` (SHA-256 of `marts/<mart>.md`), and `needs` (silver tables, often
    bare source names);
  - `gold mart`: the merge, with `requirement_digest` (the specification it was built from).

  The extraction plan's approval is a third subject.
- **`LakehouseMart.status`** is the draft's state (`proposed` / `questions`), not an approval.
- **Dolibarr's mart approvals** carry `by: "claude-agent (unattended run; not reviewed by a person)"`. Any page
  showing approvals must show `by`, never just "approved".
- **The Dagster schedule** (`SETTINGS["bronze-schedule"]`) is only in `pipeline/dagster/definitions.py` and its
  settings, not in the ledger.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/products.rs`, `lib.rs` | products |
| `ekos/crates/govern/tests/products.rs` | tests |
| `ekos/crates/read/src/govern.rs` | products in the cache; `products`, `product`, `find_product`; `INDEX_VERSION` 14 |
| `ekos/crates/cli/src/commands/govern.rs`, `app.rs`, `catalogue.rs`, `review_guard.rs` | `ekos govern product …` |
| `ekos/crates/cli/tests/govern_e2e.rs` | the product lifecycle |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | products |
