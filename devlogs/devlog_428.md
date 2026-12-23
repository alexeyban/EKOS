# Devlog 428 — ekos-govern P6.15 slice 1: access policies, access requests and their audit trail

**Date:** 2026-12-23
**PRs:** none (pushed to main)
**Branch:** main

---

## Summary

RFC 0318 §5–6's policies and access requests can now be written, approved, raised, decided and audited from the
command line and the console. Enforcement is not built. The SQL endpoint's roles, row filters and masks are P6.17's
compiler, so every read, every page and every success message says that nothing is enforced yet. The two-person
rules are what this slice makes hold:

- an owner of the target writes a policy, and a second person approves it (nobody who wrote a version since the
  last approval);
- a request is decided by the target's owner, never by who raised it;
- the grant an approval writes has the requester as its author and the owner as its approver.

The plan puts P6.15 after P6.17. It was done first at the owner's request ("next P6.15"), as the part that does not
need the engine.

---

## What was built

| Component | What |
| --- | --- |
| `crates/govern/src/policies.rs` | `Spec` (the RFC's YAML, `deny_unknown_fields`), `Policy` (`Target` product/asset/label/domain, `Grantee` group/role/person, row filter, masks, `min_group_size`, `expires`, `author`, `approval`/`withdrawn` acts, `from_request`), `digest`, `status(today)`, `problems(ctx, today)`, `authors_since_approval` + `may_approve`; `Request` (`new` checks purpose and 1–365 days, `state(today)`, `grant`), `may_decide`; `latest`; `policy_events`/`request_events`/`rank` for the audit; `NOT_ENFORCED` |
| `crates/govern/tests/policies.rs` | checks against the catalog; the two-person rule across an approval and an edit; expiry; withdrawal; request decisions; the grant's two people; ledger round trip, newest version wins |
| `ekos-read::govern` | `owners_of`, `target_exists`, `columns_of`, `policy_problems`, `policies`, `policy` (with `not_approver`), `requests`, `request`, `audit`; policies and requests in the cached index (`INDEX_VERSION` 17) |
| CLI `commands/govern_access.rs` | `ekos govern policy list|show|add|approve|withdraw`, `request raise|list|show|approve|refuse`, `audit`; `check_row_filter` (sqlparser: one expression, nothing after it, no subquery, identifiers among the table's columns); four human-only entries in `review_guard::HUMAN_ONLY`; catalogue rows (add and raise `write`, decisions `review`, reads `read`) |
| `govern_e2e.rs` | through the binary with a YAML file: each refusal checked for its stated reason; approve, edit, re-approve; two requests, one approved (grant checked), one refused; withdrawal; seven audit steps |
| Console | `routes/access.py` + `access_write.py` (values on flags with `=`, names and ids after `--`); `readproc` allows the reads; pages `CatalogAccess.tsx` (policies, a policy, requests, audit) + `access-shared.ts`; links on the catalog home |

## Implementation details worth remembering

- **Who owns what a policy targets:** a product's owner; an asset's or a domain's domain owners; for a label,
  every domain owner, because a label crosses domains. On the two estates today no domain has an owner, so nobody
  can write a policy there yet.
- **The two-person rule is over versions, not people.** `authors_since_approval` takes the authors of every
  version after the last one whose approval matches its own digest. An approver who edited since may not approve
  the edit, which the e2e test checks with Ann's edit after Lee's approval.
- **A request's grant needs no second approval.** The request flow already has two people. The grant is written
  approved, author the requester and approver the owner, with no masks: deny by default keeps labelled columns
  masked.
- **The audit is derived from versions.** Each policy and request is append-only, so the events are computed by
  comparing consecutive versions: written, edited (digest changed), approved, withdrawn; raised, approved, refused.
  A grant's first version is dated at the approval that wrote it, and at equal times the act sorts after what it
  acts on (`rank`).
- **Only changed fields are sent, and masks only add.** An edit sends only the fields that changed; the CLI keeps
  the rest of the current version. Masks are added or changed, never removed (slice 2).

## Decisions

- **Flags and YAML both reach the same `Policy`.** The console cannot hand the CLI a file without writing one, so
  `policy add` takes flags too; `--file` reads the RFC's YAML for people who keep policies in a repository.
- **Row filters are parsed now, not at compile time.** A filter the compiler would refuse should be refused when
  it is written. One expression, the table's own columns, no subquery: this is P6.17's input contract.
- **No MCP tool.** Policies are a person's acts; their reads can join `SCOPED_TOOLS` later with the rest of the
  catalog.

## Checks

- Browser, scratch TPC-DS workspace (writes, token mode):
  - Ann wrote a policy, and her own approval was refused for the stated reason;
  - Lee approved it;
  - Sam raised a request, and Ann approved it, writing a grant for 14 days;
  - the audit lists all six steps in order.
- The estates were not written to.

---

## Knowledge Captured

- **A mask cannot be cleared by an edit.** An edit only adds or changes masks. To drop one, withdraw the policy
  and write a new one under another name.
- **A withdrawn name is spent.** A new version of a withdrawn policy is refused, because the history must keep
  saying why it ended.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/policies.rs`, `lib.rs`, `tests/policies.rs` | policies and requests, pure, with tests |
| `ekos/crates/read/src/govern.rs` | reads, owners, checks, audit; `INDEX_VERSION` 17 |
| `ekos/crates/cli/src/commands/govern_access.rs`, `mod.rs`, `app.rs`, `catalogue.rs`, `review_guard.rs` | commands, wiring, classes, human-only entries |
| `ekos/crates/cli/tests/govern_e2e.rs` | policies and requests end to end |
| `web/api/app/access_write.py`, `routes/access.py`, `readproc.py`, `main.py` | console reads and writes |
| `web/api/tests/test_catalog_access.py` | allowlist, argv shapes, roles, bad input |
| `web/ui/src/pages/CatalogAccess.tsx`, `access-shared.ts`, `CatalogAccess.test.tsx`, `Catalog.tsx`, `main.tsx` | pages, tests, links, routes |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | docs |
