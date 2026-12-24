# Devlog 439 — policies enforced: the compiler, the SQL endpoint, Superset (RFC 0318 P6.17/P6.18, RFC 0320 P7.15)

**Date:** 2026-12-24
**PRs:** none (pushed to main): b9a13ba7, 33530560, f99721bd; ekos-lakehouse c6fccf4; ekos-superset 8f24f36
**Branch:** main

---

## Summary

Approved policies now take effect. EKOS compiles them with the catalog's labels, deny by default; the lakehouse's
SQL endpoint filters rows and masks columns per role inside the scan; Superset reads the endpoint as the person's
role and keeps its `ekos:` roles from the grants. On a scratch copy of the native Dolibarr estate, the same email
column was a hash for an analyst and clear for a steward, at the endpoint and in Superset, with a row filter giving
the analyst 161 of 277 rows: RFC 0320's exit for P7.15 and RFC 0318 §9's query-shape tests for step two.

---

## The EKOS part

### What was built
| Part | Does |
| --- | --- |
| `govern/src/compile.rs` | `compile` (grants per group over the tables a target reaches; labelled columns from applied or confirmed labels; what is not compiled and why), `resolve` (the one rule: rows any grant admits, the kindest mask a grant names, `null` otherwise) |
| `ekos govern policy compile [--as-of] [--json]` (class read) | the document |
| `govern/tests/compile.rs` | deny by default; the kindest mask and OR-ed rows; only approved, unexpired grants to groups |
| `enforced_by`, notes, console banner | say where policies apply now, and what is not enforced yet |

### Decisions
- One enforcement point: the endpoint. Superset reads it as the person's role rather than mirroring row-level
  security and masks into Superset, so SQL clients, Superset and later tools get the same answer.
- The rule lives once, in `resolve`; the endpoint and Superset's sync read the compiled document, never the policies
  themselves.

---

## Knowledge Captured

- `scripts/sonar-local.sh | tail -1 && git commit` committed despite findings (b9a13ba7, fixed in 33530560): gate on
  the verdict line, and check a commit with `scripts/sonar-local.sh HEAD~1`.
- Policies on an estate are the owner's act; the live run used a scratch copy with test persons (`test-ann` writes,
  `test-lee` approves) and its own domain owner.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/{compile,lib,policies}.rs`, `tests/compile.rs` | compiler; note |
| `ekos/crates/cli/src/{app.rs,commands/govern_access.rs,commands/catalogue.rs}`, `tests/govern_e2e.rs` | command; messages |
| `ekos/crates/read/src/govern.rs` | `enforced_by` |
| `web/ui/src/pages/{CatalogAccess.tsx,CatalogAccess.test.tsx,access-shared.ts}` | banner |
| RFC 0318 §10, RFC 0320 §9.3, `TODO.md`, `docs/REFERENCE.md`, `docs/deployment.md`, self-documentation, `CLAUDE.md` | records |
