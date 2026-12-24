# Devlog 437 — EKOS Studio P7.13: modules in the console's menu, and Capture

**Date:** 2026-12-24
**PRs:** none (pushed to main): d81c9c86; the lakehouse side is ekos-lakehouse 10f68d5
**Branch:** main

---

## Summary

The console's menu now has modules. An extension page says which module it belongs to and how to check that what
it shows is installed and running, and the sidebar groups the pages by module and leaves out the ones whose check
says no. EKOS Lakehouse's new Capture page (ekos-cdc) therefore appears on Dolibarr, with its lag, and not on a
project without ekos-cdc. That is RFC 0320's exit for P7.13. The same commit records the owner's decision to run
Superset 6.1.0's MCP tools as one service user (RFC 0319 §9.7).

---

## P7.13

### What was built
| Part | Change |
| --- | --- |
| `cli/src/extension.rs` | `ConsolePage.module`, `ConsolePage.health`, `MODULES` |
| `commands/extension_pages.rs` | a module must be one of `MODULES`; the health check passes a panel's check (read class, own flags) |
| `web/api/app/extensions.py`, `routes/extensions.py` | `MODULES`, `health_argv`; `GET /api/workspaces/<id>/modules` (read): each page with its module and `shown`, checks run in the workspace, cached 60 s per workspace and argv |
| `web/ui/src/nav.ts`, `Layout.tsx` | `moduleGroups`; the sidebar groups by module in menu order; pages with a check hidden until it answers |
| tests | Rust (module and health checks), API (shown/hidden, cache, a non-read check runs nothing), UI (grouping and order) |

### Decisions
- A health check is a page's, not a module's. A module is shown while any of its pages is. That keeps the
  extension API to two fields, with no separate module registry before the manifest (P7.18) exists.
- A failing check hides the page rather than greying it out. RFC 0320 §4.1 says a module shows only when it is
  installed and answers.

---

## Knowledge Captured

- The health check runs on every menu load of a workspace (cached a minute). It must be cheap: the lakehouse's
  reads only settings and the lock file, while its overview, which reads the ledger, is the page's panel.
- Adding a field to `ConsolePage` breaks extension crates whose page literals do not end in `..Default::default()`.
  Push EKOS first, then move the extension's pin.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/cli/src/extension.rs`, `commands/extension_pages.rs` | module and health |
| `web/api/app/extensions.py`, `web/api/app/routes/extensions.py`, `web/api/tests/test_extensions.py` | the modules route |
| `web/ui/src/nav.ts`, `nav.test.ts`, `Layout.tsx` | menu |
| `ekos/docs/rfcs/0320-studio-shell-identity-install.md` | §9 log |
| `TODO.md`, `docs/REFERENCE.md`, self-documentation, `CLAUDE.md` | records |
