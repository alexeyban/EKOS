# Devlog 427 — ekos-govern P6.14 slice 1: estate health, and the console's quality and product pages

**Date:** 2026-12-23
**PRs:** none (pushed to main)
**Branch:** main

---

## Summary

RFC 0318 §7's estate health is built as a pure module (`ekos_govern::health`), read by `ekos govern health`, and
shown in the console with the quality and data-product pages that P6.8 and P6.9 had only on the command line. Each
count links to its list, and each item carries the action that clears it. The console can do two of those actions
itself: confirm or take off a label (review, a person's) and name a domain's owner or add an asset to a domain
(admin). The others open the term or table page. On Dolibarr the counts equal the existing reads they must match
(scenario 3): 4,467 unowned assets against `govern domain list`'s unassigned count, and 289 labels to confirm
against `govern label list --state applied --origin own`.

---

## Estate health

### What was built

| Component | What |
| --- | --- |
| `crates/govern/src/health.rs` | `List` (unowned, undescribed, no_rules, failing, unverified, draft_terms, unconfirmed_labels), `Item` with `Action{kind, words, domain}`, `DomainHealth` (coverage plus counts), `compute(&Inputs)` |
| `crates/govern/tests/health.rs` | every count equals its list per domain; a confirmed label leaves its list; a domain with an owner owns its assets. Mutation-checked: an unfiltered label list and an ignored owner both fail it |
| `ekos-read::govern::health` | scores per lakehouse table, stale sign-offs from the review state, `HEALTH_NOT_YET`; `list`/`domain`/`limit` |
| CLI `ekos govern health` | catalogue row `read`; open conflicts from `<state>/conflicts/current.json`'s `open` |
| `govern_e2e.rs` | counts against `domain list` and `label list`; each list's total equals its count; a label confirm, a domain with an owner and a term draft change the counts |

### Implementation details worth remembering

- **Ownership comes from the domain.** An asset counts as owned when its domain names an owner; RFC 0315 has no
  per-asset owner. The two actions differ: an asset in no domain gets `assign_domain` (a rule taking it), one in an
  ownerless domain gets `assign_owner`.
- **A term's domain counts only when it is a catalog domain.** Otherwise the term is counted under
  `(unassigned)`, like the assets.
- **Only own labels wait for a person.** A propagated label follows its source, so the list holds labels applied
  from evidence on their own table.
- **Conflicts and sign-offs are estate-wide in this slice.** A conflict reaches a domain only through its
  `Disputes` links, which would be a ledger walk per conflict; it is in `not_yet`.

## Console

| Page | Reads | Writes |
| --- | --- | --- |
| Catalog → Quality (`CatalogQuality.tsx`) | `govern quality --json` with state, band, layer, domain | none; the rule editor is named as not built (needs steward rules) |
| Data products (`CatalogProduct.tsx`) | `govern product list|show --json` | `product add` (`operate`, only changed values; terms are additive in the CLI, so the form adds terms), `product publish` (`review`, owner only, shut while something is missing) |
| Estate health (`CatalogHealth.tsx`) | `govern health --json [--list --domain]` | `label confirm|downgrade` (`review`, downgrade needs a reason), `domain add` (`admin`, rule prefilled `qualified:<asset>`) |

The writes are `web/api/app/catalog_write.py`: values on their flags with `=`, names after `--`, who acts from
`semantics_write.reviewer_for`. `readproc` allows `quality`, `health` (flags checked one by one), `product list` and
`product show -- <name>`. Search results for a product now link to its page.

### Decisions

- **The recorded message sits above the list.** A decided item leaves its list when the read refreshes, which
  unmounted the message the first browser run looked for. The list now says what was recorded.
- **`list` as a query parameter is read through an alias** (`which`, `alias="list"`), not a parameter shadowing
  Python's `list`.
- **Form labels stack above their inputs** (`.gl-form > label`), which also tidies the glossary form.

## Checks

- Browser, Dolibarr (read-only): health, the labels list, quality (silver), products, the catalog home; no console
  error.
- Browser, scratch TPC-DS workspace (writes): a label confirmed as `token:ann`; domain `Sales` created with owner
  `token:ann` and a `qualified:` rule, unowned 5 → 4.
- `ekos govern health` on Dolibarr, debug build: 5.5 s, mostly opening the ledger and the catalog.

---

## Knowledge Captured

- **Dolibarr `account_number` reads as a bank account.** The PII name rule labels `llx_accounting_account.account_number`
  `bank_account`, but these are ledger account codes. It is in TODO under P6.7.
- **Undescribed columns are counted per layer.** On Dolibarr 17,110 of 17,122 columns have no description, because
  bronze and silver copies have none of their own. Counting once per meaning is slice 2.
- **The terms on Dolibarr are 0.** The 322 drafts from business meanings are proposals; writing them is the owner's
  act, so `terms` is 0 and coverage says "none to cover".

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/health.rs`, `lib.rs`, `tests/health.rs` | estate health, pure, with tests |
| `ekos/crates/read/src/govern.rs` | `health`, `HEALTH_NOT_YET` |
| `ekos/crates/cli/src/app.rs`, `commands/govern.rs`, `commands/catalogue.rs` | `ekos govern health` |
| `ekos/crates/cli/tests/govern_e2e.rs` | estate health end to end |
| `web/api/app/catalog_write.py`, `routes/catalog.py`, `readproc.py` | reads and writes for quality, health, products, labels, domains |
| `web/api/tests/test_catalog_quality_products_health.py` | allowlist, argv shapes, roles |
| `web/ui/src/pages/govern-shared.ts`, `CatalogQuality.tsx`, `CatalogProduct.tsx`, `CatalogHealth.tsx`, `CatalogGovern.test.tsx` | the pages and their tests |
| `web/ui/src/pages/Catalog.tsx`, `catalog-shared.ts`, `Catalog.test.tsx`, `main.tsx`, `styles/explore.css` | links, routes, product search links, form layout |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | docs |
