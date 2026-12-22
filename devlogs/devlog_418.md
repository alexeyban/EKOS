# Devlog 418 — ekos-govern P6.5: governance domains, owners, membership confirmed by the owner (RFC 0315 §4)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

Governance domains now exist as ledger objects:

- **What a domain is:** a name, owners, stewards, and membership rules (`name:<glob>`, `qualified:<glob>`,
  `system:<name>`, `layer:<layer>`).
- **Who does what:** an admin creates and edits a domain; the domain's owner confirms its membership. The
  confirmation is bound to a digest of the rules and owners, so a later change makes it stale.
- **Membership:** every asset is in exactly one domain (the most specific rule wins, overlaps reported) or in
  `unassigned`.
- **Proposals from structure:** code modules that model tables, and table-name prefixes, read only from the ledger.

| Estate | Proposals | Tables covered |
| --- | --- | --- |
| Dolibarr | 86 | 419 |
| iDempiere | 29 | 1,086 |

No domain was created on either estate: that is the owner's act.

---

## P6.5 — domains, owners, membership

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/domains.rs` | `Domain` (name, description, owners, stewards, rules, confirmation, changed_by) ↔ a `GovernDomain` object (id: UUID v5 of the name; every change a new version); `Rule::parse`/`matches`/`specificity`; `glob`; `digest`, `state` (`proposed`, `confirmed`, `stale`); `assign` (columns follow their table; the most specific rule, then the domain's name, decide; other matches listed); `coverage`; `suggest`; `facet` |
| Page facet `domain` | name, state, owners, stewards, the rule that placed the asset, other domains that also matched. "owner, domain" left `not_yet` |
| `ekos govern search --domain <name\|unassigned>` | the filter, also in MCP `ekos_govern_search`; each result names its domain |
| `ekos govern domain list\|suggest` (read), `add\|remove` (admin), `confirm` (review) | `commands/govern.rs`. `confirm` is **human-only** (`review_guard::HUMAN_ONLY`), and only a listed owner may confirm |
| Cache | domains read in the index's full pass (`Cached.domains`); any domain change is an append, which moves the cache key |
| Tests | `crates/govern/tests/domains.rs`: globs, assignment and overlaps, confirmation bound to rules and owners (rule order does not matter, the description is not confirmed), the ledger round trip with the newest version winning, suggestions. `govern_e2e.rs`: the lifecycle through the binary, with a non-owner refused, a new rule going stale and removing it going back to confirmed |

### Suggestions, tuned on real data

The first run on Dolibarr proposed `product` twice (a module and a prefix). It also proposed
`dolibarr"."llx` from a quoted script name, let `llx_facture*` take `llx_facturedet`, and counted every table twice
(a live copy and a script copy). Now:

- names are bare: no schema, no quotes, lower case;
- counts are distinct table names;
- a prefix rule takes exactly its segment (`llx_facture`, `llx_facture_*`);
- a prefix proposal with a module's name folds into the module's, without repeating a rule;
- a "module" that models more than half of the tables is a code bundle, not an area (iDempiere's
  `org.adempiere.base`), and is not proposed.

**On the estates:**

| Estate | Proposals | Tables covered | Examples |
| --- | --- | --- | --- |
| Dolibarr | 86 (40 module, 46 prefix) | 419 | `c` (dictionaries, 64), `product` (34), `categorie` (25), `societe` (14), `hrm` (12) |
| iDempiere | 29 | 1,086 | AD (dictionary, 273), C (core, 231), M (materials, 148), RV (views, 70), A, CM, PP (manufacturing), PA, R, T, I, HR |

### Decisions

- **Domain names come from people; proposals only help.** `suggest` writes nothing. An admin creates a domain with
  the rules they choose.
- **What the owner confirms is the rules and the owners.** It is not the description, and not the stewards, who
  change often and widen no one's access.
- **Specificity is the count of literal characters in the rule.** It is deterministic and explainable: the page
  shows the rule that won and the domains that also matched.
- **Owners are identities as typed** (an OIDC subject or group name, G5). No contact details are stored.
- **Not built:** importing `[[owners]]` from `lakehouse-docs.toml`. Both estates have none configured; it follows
  when the RACI pages read domains (G11).

---

## Knowledge Captured

- `ModelTable` carries `table_name`, `model_class` and `source_path`. Dolibarr's first path segment is its module;
  iDempiere's is the OSGi bundle, the same for every model class.
- Script DDL can name tables with their schema and quotes (`"dolibarr"."llx_x"`). Compare bare names.
- Clap derive: adding a field to a subcommand needs it in every destructuring of that variant in `app.rs`. There
  are two: the JSON-quiet match and the dispatch.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/domains.rs`, `facets.rs`, `lib.rs` | domains; page facet |
| `ekos/crates/govern/tests/domains.rs`, `assets.rs` | tests |
| `ekos/crates/read/src/govern.rs` | domains in the cache, assignment, search filter, list, suggest |
| `ekos/crates/cli/src/commands/govern.rs`, `app.rs`, `catalogue.rs`, `review_guard.rs`, `mcp.rs`, `Cargo.toml` | `ekos govern domain …`, `--domain`, human-only confirm |
| `ekos/crates/cli/tests/govern_e2e.rs` | the domain lifecycle |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | domains |
