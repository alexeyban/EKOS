# Devlog 440 — Studio: BI framed with deep links, search across modules, the set and `ekos studio` (RFC 0320 P7.16–P7.18)

**Date:** 2026-12-24
**PRs:** none (pushed to main): a0765ddb, a44ac9a4, 7774b482, 516a725d, 1bffbfc0; ekos-lakehouse e1a037b, 2ac3e7a, 760dea0
**Branch:** main

---

## Summary

The console now frames Superset in a BI page, with deep links both ways between a mart and the dashboards that
read it. Its palette searches every module through the catalog, including the charts that read a table. A Studio
install is one command: `ekos studio init` writes it from the set the binary follows, `up` starts the console and
Superset and waits for every module, and `status` and `doctor` report. On a fresh home all six modules came up
healthy. That needed a Flow page, which Phase 5 had never built.

---

## P7.16 — framing, embedded dashboards, deep links

### What was built
| Part | Does |
| --- | --- |
| `pages/Bi.tsx` | the BI page; `biPath` frames only a plain path under `/bi/`; `useConsoleLinks` |
| `GET /api/bi/status` | whether this caller may open BI (people only), for the menu |
| `Column::link` (extension pages) | a column that links to a path inside the workspace |
| `ekos_govern::lineage::dashboards_reading` | the dashboards whose charts read a set of tables |
| product page "Dashboards" | lists them, and embeds the first with `?standalone=1` |

### Implementation details worth remembering
- Framed Superset does not follow a link out of its frame. The BI page shares the console's origin, so after the
  frame loads it adds a capture listener to the frame's document and routes a plain click on a same-origin `/w/…`
  link through the console's router. It uses a ref callback: an `onLoad` prop on an iframe trips jsx-a11y.
- `ekos_read::govern::load` builds the catalog every time. Callers outside the CLI should use
  `ekos::commands::govern::catalog`, which keeps it in `<state>/govern/assets.json`.

## P7.17 — search across modules
- The palette's Catalog group is the govern search without columns. Its Charts group is a second query with
  `type=chart`.
- A chart's search text now includes its `dataset` and `reads`. `INDEX_VERSION` is 20, and the first read after the
  bump rebuilds the catalog (13 s on Dolibarr).

## P7.18 — the set and `ekos studio`
| Part | Does |
| --- | --- |
| `crates/cli/studio/studio-set.toml` | set `2026.12-rc1`, candidate; Superset pinned by repo digest |
| `crates/cli/studio/superset_config.py` | /bi root, proxy sign-in, `ekos_bi_session` on `/bi`, the endpoint mutator when configured |
| `commands/studio.rs` | `check_set`, `init_plan` → `apply_init`, `up`, `module_rows`, `doctor_checks`; `StudioEffects` for docker, the console and HTTP |
| `console.rs` | `http_ok(host, port, path)`; the launcher adds `studio::console_secrets` to the console's environment |

### Decisions
- Secrets are files, not keychain entries. `up` and the console's login service must find them without a desktop
  session, and tests must never touch a real keychain.
- `init` and `up` are class `local`. A console page that rewrites or starts the install it is served from has no
  sensible meaning.
- One container per home (its name carries a hash of the home), so two homes on one machine never share Superset.

---

## A fix found on the way
- **`ledger`: `impl Drop for SearchIndex` waits for tantivy's merge threads.** The SonarCloud coverage run of
  a44ac9a4 failed `an_index_built_under_an_older_content_version_is_rebuilt_on_a_writable_open` with
  `DirectoryNotEmpty`. A merge from the previous open was still writing into `search/` while the content-version wipe
  removed it. Two commands run back to back could hit the same thing.

---

## Knowledge Captured
- Browser cookies ignore the port. A Playwright request to Superset's own port, made from a context signed in through
  the console, carries the Superset session cookie and "succeeds". Test a forged header with a plain client.
- The ekos-superset image does not migrate its metadata database on start. `superset db upgrade` and
  `superset init` run once per new volume.
- `docker image inspect`'s repo digest (the index digest) is what a set pins. A platform manifest's digest is
  different.
- A Superset dashboard's markdown can't carry `target="_top"`, so the console handles links out of its frame itself.

---

## Files Changed
| File | Change summary |
| --- | --- |
| `web/ui/src/pages/{Bi.tsx,Bi.test.ts,CatalogProduct.tsx,ExtensionPage.tsx,extension-view.ts,govern-shared.ts}`, `main.tsx`, `nav.ts`, `nav.test.ts`, `Layout.tsx`, `Palette.tsx`, `Palette.test.ts`, `styles/explore.css` | BI page, links, palette |
| `web/api/app/routes/bi.py`, tests | `/api/bi/status` |
| `ekos/crates/cli/src/{extension.rs,commands/extension_pages.rs}` | `Column::link` |
| `ekos/crates/govern/src/lineage.rs`, `tests/lineage.rs`; `ekos/crates/read/src/govern.rs` | `dashboards_reading`, product dashboards, chart reads in search |
| `ekos/crates/cli/studio/*`, `commands/{studio,console,catalogue,mod}.rs`, `app.rs` | `ekos studio` |
| `ekos/crates/ledger/src/search.rs` | merge threads on drop |
| RFC 0320 §9.4–9.6, `TODO.md`, `docs/REFERENCE.md`, `docs/deployment.md`, self-documentation, `CLAUDE.md` | records |
