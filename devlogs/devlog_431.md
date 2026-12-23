# Devlog 431 — EKOS Studio: spikes run, RFC 0319/0320 accepted, the Superset fork gone (P7.2–P7.6)

**Date:** 2026-12-23
**PRs:** none (pushed to `main` directly).
- EKOS: `b318d221`, `5cc4fa32`, `ff3514d0`, `49c35c34` and this commit.
- `alexeyban/ekos-superset`: branch `studio`, `52a88e4`, `4f943df`; tag `ekos-4.1.1-fork`.

**Branch:** `main` (EKOS); `studio` (ekos-superset, new)

---

## Summary

Phase 7's spikes P7.2 and P7.4 were run, the two Studio RFCs were written and accepted, and P7.6 began. The
spikes found the following.

- **P7.2:** on upstream Superset `master`, an EKOS extension can put a banner on a dashboard and a panel beside a
  chart, and its backend can call EKOS as the signed-in person. No release has those slots yet.
- **P7.4:** Superset framed on the console's own origin (`/bi/`) works without loosening its headers.

RFC 0319 (no fork; two stages) and RFC 0320 (one shell, sign-in through the console's proxy, the Studio set and its
commands) were accepted as proposed.

P7.6 then turned `ekos-superset` from a Superset fork into a package on an unmodified `apache/superset:6.1.0`. CI
proves the image changes none of Superset's 2,425 files.

Along the way, the GitHub Pages deploy was fixed: both actions moved to v5.

---

## P7.2 and P7.4 — the spikes, run

### Problem / motivation
The plan's integration points 4 and 5 (a dashboard state banner, "where does this number come from") assumed the
6.x Extensions framework could take them. Reading the code said 6.1.0 has SQL Lab slots only.

### What was built
- `spikes/studio-extension/`: a minimal extension scaffolded by `apache-superset-extensions-cli` 0.1.0 and built in
  `node:22` (no npm on the host; a wrapper script ran npm in the container). It has:
  - a banner in `dashboard.panel` and a panel in `explore.panel`;
  - a backend route calling `ekos_status` over `ekos mcp serve --http`.
- Run on `apache/superset:master` (52aab02) over a copy of the Dolibarr BI metadata: the banner and the panel
  rendered with EKOS's live answer as user `analyst`.
- **Framing:** nginx served Superset with `SUPERSET_APP_ROOT=/bi` and a stand-in console page on one origin. The
  framed dashboard rendered with the extension's banner, after one sign-in.

### Implementation details worth remembering
- Extension routes live at `/extensions/<publisher>/<name>/…`, not under `/api/v1/`.
- The CLI template's `publicPath: /api/v1/extensions/<publisher>/<name>/` breaks under an app root: the remote
  entry loads, its chunks 404, and nothing renders. `publicPath: "auto"` fixes it.
- Sonar flagged the spike's fixed `http://172.17.0.1` default and the missing npm lock file. The endpoint now comes
  from `EKOS_MCP_URL` only, and the lock file is committed.

---

## RFC 0319 / 0320 — written and accepted

- **RFC 0319.** On 6.1.0 the EKOS code is a package registered by `FLASK_APP_MUTATOR` (configuration, not a
  patch), and the patch bin stays empty, checked by a test. The banner and the lineage panel are console pages until
  a release carries `master`'s slots, then they move into an extension. Superset's MCP sits behind the gateway with
  write tools off. Backend calls to EKOS use a new `delegated` principal kind.
- **RFC 0320.**
  - The console reverse-proxies Superset at `/bi/`, and Superset trusts the proxy's identity header (`remote_user`).
    So there is one sign-in, and the plan's "console as issuer" is not needed.
  - Superset's session cookie must be renamed and scoped to `/bi`, because the console's (Starlette's default) is
    also `session`.
  - The `studio-set.toml` manifest and `ekos studio init/up/status/doctor/upgrade/backup/restore`.
  - The owner's decisions S1–S9 were taken as proposed.

---

## P7.6 — the fork removed (ekos-superset `studio`)

### What was built
| Component | Change |
|---|---|
| `src/ekos_superset/` | the package, renamed from `superset/ekos_ai/`; names users see (API path, permissions, settings, usage table) unchanged |
| `register.py` | `FLASK_APP_MUTATOR`: the Ask API and page, as the patched `initialization/__init__.py` did |
| `Dockerfile` | `FROM apache/superset:6.1.0`, the package and drivers installed with `uv pip` into `/app/.venv` |
| `scripts/check-no-patches.sh` | hashes the `superset` package's files in both images; fails on any difference |
| `PATCHES.md`, `LICENSE` (MIT) | the empty patch list; S8 |
| `.github/workflows/image.yml` | build → patch check → tests in the image → push `6.1.0-ekos.<run>` (never `latest`) |
| `ask.html` | takes queued messages and shows none |

### Implementation details worth remembering
- The branch keeps 39 of the fork's 5,822 files. `git rm --pathspec-from-file` stopped at a file missing from disk
  (`.gitmodules`, in a fresh worktree), after already deleting the working-tree files. `git rm --cached` finished it.
- Importing `superset.views` needs a running app, so the registration's unit test puts a stand-in
  `ekos_superset.api` in `sys.modules`. The real registration was checked on a running Superset.
- Measured: 2,425 Superset files identical; the planted change caught; 190 tests passed (nothing skipped);
  migration of the Dolibarr copy 18 revisions, exit 0; certified dashboard and Ask page in a browser; CI green;
  image `ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.25`.

### Decisions
- **The rename.** The module is renamed (`ekos_superset`), but user-facing names stay: a deployment changes one
  configuration line, and roles and usage rows carry over.
- **A new branch.** The fork stays tagged (`ekos-4.1.1-fork`), and the new layout is on a new branch rather than
  rewriting the default branch. Switching the default branch is the owner's act.

---

## P7.6 finished and P7.7 — the owner's acts, and Ask live on 6.1.0

### What was done
- **The owner's acts.** `studio` became the default branch, and the live Dolibarr BI stack moved to 6.1.0: backup,
  `superset db upgrade` (18 revisions), content identical, stack change `ekos-lakehouse-dolibarr` `d8f9577`. The
  Azure demo could not be upgraded: it no longer exists (no `ekos` resource group in any subscription).
- **Ask, live.** Answer, dashboard and clarification all worked, and a `DELETE` was stopped, on the local Ollama
  model (RFC 0319 §9.2).

### Found and fixed
| Fault | Fix |
|---|---|
| The Ask page did nothing on 6.1: its CSP blocks an inline script without the nonce | `<script nonce="{{ csp_nonce() }}">`, already written beside the fork and uncommitted, moved in with its test |
| `terms` dashboards fail on DuckDB gold ("Catalog iceberg does not exist") | the new default `auto` uses terms only through Trino; DuckDB estates stay on checked SQL |

### Decisions
- **`auto` defaults to terms only where it can work.** Terms need a gold-mart vocabulary, the compile tool and
  Trino. Making it work on DuckDB gold is the lakehouse's (TODO).

## Pages deploy fixed

Three Deploy Pages runs on one day uploaded the artifact (listed by the API) and then failed in `deploy-pages@v4`
with "No artifacts named github-pages", fresh dispatches included. Both actions now use v5, with
`include-hidden-files: true` for `docs/.nojekyll` (v4+ drops dotfiles). The first run after the change deployed.

---

## Knowledge Captured

- **CSRF on bearer-token writes.** Superset 6.1 requires a CSRF token even with a bearer token: fetch
  `/api/v1/security/csrf_token/` with the same cookie jar and send `X-CSRFToken` and a `Referer`. The lakehouse's
  client already does.
- **The CSP nonce.** Superset 6.1's Talisman CSP is `script-src 'self' 'strict-dynamic' 'nonce-…'`, so every inline
  script in a server-rendered EKOS page needs `nonce="{{ csp_nonce() }}"` (test `test_templates.py`).
- **`scripts/mcp.sh start` can hang its caller.** Its server stays a child of the script, so a caller waiting for
  the script to exit waits forever. Run it in the background, or check the port instead.

- **Superset 6.1's login page leaves "Access is Denied" queued.** It posts a log event to `/superset/log/` before
  sign-in, and that view needs a user. React pages never show queued messages; the first server-rendered (FAB) page
  does. 4.1.1 does not do this.
- **Opening a dashboard in 6.1 rewrites its colour settings.** `json_metadata.shared_label_colors` changes to a
  list, and `map_label_colors` is added. The migration alone changes nothing, so compare metadata **before**
  opening a dashboard. RFC 0258's drift check is not affected: it compares layout and charts.
- **The console and Superset both name their session cookie `session`** (Starlette's default, Flask's default). On
  one origin they collide, which RFC 0320 addresses.
- **GitHub's macOS arm64 runners** were short all day. The console job was cancelled after 15 minutes of queueing
  ("not acquired by Runner of type hosted"), with no steps run. That is not a code failure.
- **This machine's firewall drops container → host traffic on docker0.** Use `--network host` on loopback for
  spikes, and never change the firewall.
- **The official Superset images** install packages with `uv pip install --python /app/.venv/bin/python`, not
  `pip`, and ship no `service-worker.js` (its 404s in the log are harmless).

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0319-studio-superset-integration.md` | new, accepted; §9 implementation log (P7.6) |
| `ekos/docs/rfcs/0320-studio-shell-identity-install.md` | new, accepted |
| `docs/plans/ekos-studio-spikes.md` | P7.2/P7.4 runs; P7.3 colour-settings correction |
| `spikes/studio-extension/` | the spike extension |
| `.github/workflows/pages.yml` | Pages actions v5 |
| `TODO.md`, `CLAUDE.md` | Phase 7 state |
| ekos-superset `studio` | the package on unmodified Superset 6.1.0 (see P7.6 table) |
