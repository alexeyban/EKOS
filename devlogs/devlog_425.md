# Devlog 425 — ekos-govern P6.12 (first slice): the console's Glossary — list, proposals, term page, decisions

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

The console's Catalog has a **Glossary**:

| View | Shows |
| --- | --- |
| List | every term with its status, filtered by domain, status and text, plus a form for a new draft |
| Proposals | drafts recovered from business meanings (RFC 0170), loaded on request; each is added as a draft with its meaning |
| Term page | definition and source, what changed since approval, who may decide, what a change reaches, linked assets, versions |

Editing writes a new version through `ekos govern term add` (role `operate`). Approve and Deprecate run the
human-only `ekos govern term approve|deprecate` (role `review`), recorded under the signed-in person.

Search results of type term and the asset page's terms now link to the term page. The home's "glossary terms" tile
opens the glossary.

The same push fixes CI. CI had been red since P6.7 (92f655cb) on **Format check** alone: a test added to
`common/src/pii.rs` was committed unformatted. Because fmt runs first, CI's build, test and clippy were skipped on
six commits. Only SonarCloud was being watched, and its gate was green on all of them. `cargo test --workspace`
and `clippy --workspace` were run locally before this push to cover the gap.

---

## P6.12 slice 1 — glossary pages

### Problem / motivation

RFC 0316 §2 and plan item 2: "a term change shows its impact before approval". The CLI had everything (P6.6), but a
domain owner deciding a term needs to see in one place what changed, what it reaches and whether they are the
person who may decide.

### What was built

| Component | What |
| --- | --- |
| `govern/src/glossary.rs` | `since_approval(history, current)` (fields bound by the approval that differ from the approved version); `deciders(term, domain_owners)`; a proposal's `existing` matches a term's `source` first |
| `read/src/govern.rs` | `term()` adds `since_approval`, `deciders`, `domain_known`; history read oldest first |
| `web/api/app/routes/glossary.py` | `GET /glossary`, `/glossary/term?key=`, `/glossary/proposals` (300 s), `/glossary/domains`; `POST /glossary/term` (`operate`), `/glossary/term/approve`, `/glossary/term/deprecate` (`review`) |
| `web/api/app/glossary_write.py` | argv for `term add` / `approve` / `deprecate`: every value on its flag with `=`, the term after `--` |
| `web/api/app/readproc.py` | allowlist: `govern term list --json [--domain|--status v]`, `term show --json -- <key>`, `term propose --json`, `domain list --json` |
| `web/ui/src/pages/Glossary.tsx`, `GlossaryTerm.tsx`, `GlossaryForm.tsx`, `glossary-shared.ts` | the pages, the form (new or edit), the pure helpers |

### Implementation details worth remembering

- **Since approval:** the approval stores only a digest, so the approved content is found by recomputing
  `digest()` over the history and taking the newest match. When no version matches, the page says the changes
  cannot be shown rather than guessing. The draft before approval has the same digest as the approved version,
  which is correct: it is the same content.
- **Token and local mode:** a decision is recorded as `token:<name>` or `local:<name>`. The CLI's owner check is
  exact, so an owner named `ann` cannot be satisfied from a token console. This is deliberate: an unauthenticated
  name never stands in for a person. The page now says so above the buttons, and the CLI's refusal names who may
  decide.
- **The form sends only what changed:** a blank or unchanged definition or owner is sent as null, so an edit never
  writes a version that changes nothing. With nothing to change, the API answers 400 before running anything.
- **Proposals read every object.** On iDempiere (release build) that is 218 proposals in 48.7 s at 3.5 GB peak,
  so they load on request and the route allows 300 s.

### Decisions

- **Text filter on the page, not through the CLI.** `term list --q` takes free text as a flag value, which the
  allowlist's flag/value check would have to accept; glossaries are small, so the page filters.
- **Edits are `operate`, decisions `review`,** matching the catalogue classes `write` / `review` of
  `govern term add` / `approve`.
- **No term was written to the user's estates.** The live check used a scratch TPC-DS workspace in the scratchpad:
  a domain owned by `ann` (and, for the approve path, `token:ann`), and one term drafted from the
  `PreferredCustomers` meaning.

---

## Knowledge Captured

- **Watch CI too, not only Sonar.** Sonar does not check formatting, and CI's Format check runs before build/test,
  so a format slip hides every later CI result. Run `cargo fmt --check` last before `git commit`.
- **The browser check found the proposal duplication:** after drafting `PreferredCustomers` as "Preferred customer",
  the meaning was still offered, because `existing` compared names only. It now compares the recorded source first.
- The development static write token has `review` (as the conflicts route already relies on). API tokens are the
  ones denied `review`, inside `authz.authorize`.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/glossary.rs` | `FieldChange`, `since_approval`, `deciders`; proposal `existing` by source first |
| `ekos/crates/govern/tests/glossary.rs` | two tests |
| `ekos/crates/read/src/govern.rs` | term page: `since_approval`, `deciders`, `domain_known` |
| `ekos/crates/cli/tests/govern_e2e.rs` | since-approval, deciders and proposal-by-source assertions |
| `ekos/crates/common/src/pii.rs` | `cargo fmt` (the CI failure) |
| `web/api/app/routes/glossary.py`, `glossary_write.py`, `readproc.py`, `main.py` | routes, argv, allowlist |
| `web/api/tests/test_glossary.py` | 5 tests |
| `web/ui/src/pages/Glossary*.tsx`, `glossary-shared.ts`, `Glossary.test.tsx` | pages and 7 tests |
| `web/ui/src/pages/Catalog.tsx`, `CatalogAsset.tsx`, `catalog-shared.ts`, `Catalog.test.tsx`, `main.tsx`, `styles/explore.css` | links to term pages, routes, styles |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | docs |
