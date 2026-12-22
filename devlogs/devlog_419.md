# Devlog 419 — ekos-govern P6.6 (first slice): the business glossary, terms drafted from business meanings (RFC 0316 §2)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

The glossary's core is in place:

- **Terms:** a `GovernTerm` per domain and name, with a definition, synonyms, a parent, an owner and links to
  assets, each link saying how it was made.
- **Versions:** every edit is a new version, and the history is the ledger's.
- **Approval:** bound to a digest of what was approved (definition, synonyms, parent and links), so an edit leaves
  the term `changed`. Only the term's owner or its domain's owner may approve or deprecate it, and never an agent.
- **Drafts** are proposed from business meanings (RFC 0170), linked to the columns their rule reads.
- **A term's impact** follows lineage downstream from its links: what would change if its definition did.
- **Each asset page** shows its terms.

Built and tested on the TPC-DS fixture. Turning business meanings on for the iDempiere and Dolibarr estates, which
writes their ledgers, waits for the owner's word.

---

## P6.6, slice 1

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/glossary.rs` | `Term` ↔ `GovernTerm` (id = UUID v5 of domain + name), `digest`, `status` (`draft`, `approved`, `changed`, `deprecated`), `latest`, `history`, `terms_of` (a column carries its table's terms), `proposals` (from `BusinessConcept`: name, definition or recovered rule, links to the `table.column` pairs its predicates read, else its tables), `impact` (breadth-first downstream: `DependsOn` and `ReadsFrom` into, `FeedsInto` out of; grouped by asset type), `facets` |
| `assets::downstream` | the one rule for "what is downstream of this object", shared with lineage |
| Page facet `terms` | term, status, definition, how linked. "terms" left `not_yet` |
| `ekos-read::govern` | `terms` (filter by domain, status, text), `term` (with versions from `object_history` and impact), `term_proposals` (business meanings of the latest commit, `<state>/semantics/current.json`). Terms ride the cached index like domains |
| `ekos govern term list\|show\|propose` (read), `add` (write: a steward drafts), `approve\|deprecate` (review, human-only) | `commands/govern.rs`. `add --from-concept <id>` fills the definition, links and source from the proposal; a domain must exist; a link must name an asset |
| Tests | `crates/govern/tests/glossary.rs`: the approval holds for what it approved (not for owner or source changes), versions are history, a business meaning's draft (an `a.b` inside quotes is no column), a column inherits its table's terms, impact follows lineage and stops at the depth. `govern_e2e.rs`: through the binary on TPC-DS, `PreferredCustomers` is proposed with its column, drafted under a domain, shown on the column's page, refused to a steward, approved by the owner, affects the view `preferred_customers`, becomes `changed` on edit with three versions kept, and is deprecated |

### Decisions

- **A business meaning is a draft, not a term.** RFC 0170 recovers it from code (here, a view's filter
  `c_preferred_cust_flag IN ('Y')`). A person names the term, writes or accepts the definition and links it.
  `--from-concept` copies the evidence; the name is the person's.
- **Links come from resolution, never from name similarity.** A draft links the columns its rule reads. A person
  can add links to any asset, and each link records how it was made.
- **What an approval covers:** the definition, synonyms, parent and links. Not the owner or the source: a new owner
  does not change what the term means.
- **Approving a deprecated term un-deprecates it.** A deprecation is reversible by the same people.

### Not in this slice

- **Drafts from requirement terms (RFC 0215) and application labels** (iDempiere's `AD_Element`). Requirement
  terms are kept in lakehouse state files, not the ledger; `AD_Element` is not compiled into the ledger today.
- **The review's `glossary` subject moving from `BusinessConcept` to terms, with sign-off per domain** (RFC 0316
  §2.3, §5).
- **SKOS export and import** (P6.19).
- **Running on the estates.** Both have `[semantics]` off; switching it on writes their ledgers.

---

## Knowledge Captured

- `BusinessConcept` objects are written at **commit**, not compile: they are not in `ckm/model.json`. Their current
  set is `<state>/semantics/current.json` (`ids`), which the review and now the glossary proposals filter by.
- A concept's columns are in its `predicates` text (`customer.c_flag IN ('Y')`), with `tables` as the fallback.
  There is no structured column list.
- clippy's `cloned_ref_to_slice_refs`: `&[x.clone()]` → `std::slice::from_ref(&x)`.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/glossary.rs`, `assets.rs`, `facets.rs`, `lib.rs` | terms, downstream, terms facet |
| `ekos/crates/govern/tests/glossary.rs`, `assets.rs` | tests |
| `ekos/crates/read/src/govern.rs` | terms in the cache; list, show, proposals |
| `ekos/crates/cli/src/commands/govern.rs`, `app.rs`, `catalogue.rs`, `review_guard.rs` | `ekos govern term …`, human-only approve and deprecate |
| `ekos/crates/cli/tests/govern_e2e.rs` | the glossary lifecycle |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | glossary |
