# EKOS Studio, Phase 7: spike notes (P7.1–P7.4)

Input for RFC 0319 (Superset integration and fork policy) and RFC 0320 (shell, identity, install, upgrade), both
written 2026-12-23 (`ekos/docs/rfcs/0319-*.md`, `0320-*.md`). The plan
calls them 0290–0291, but those numbers are taken (RFC 0290 is the Talend generated-data sandbox, RFC 0291 Pentaho
repositories). 0319 and 0320 are the last two numbers of the Data Platform program's reserved range (0299–0320).

Plan: `~/Pictures/EKOS Studio Phase 7 plan.md` (23 December 2026). Read from the fork `alexeyban/ekos-superset`
(branch `ekos-4.1.1`, head `63a734da01`), Superset's own tags `4.1.1` and `6.1.0` in that clone, and upstream
`apache/superset` through the GitHub API. Nothing below was run yet unless it says so.

## Upstream, as of 23 December 2026

| Line | State |
|---|---|
| 6.1.0 | latest stable (13 May 2026) |
| 7.0.0 | release candidates rc1–rc3 (13 Oct – 19 Nov 2026), not released |
| `master` | the Extensions framework's dashboard, explore and list-view slots (from 1 Dec 2026), not in any release |

## P7.1 Fork audit (done)

`git diff 4.1.1 ekos-4.1.1`: 77 files.

| Kind | Files | Bin |
|---|---|---|
| EKOS package `superset/ekos_ai/` | 14 files: `api.py`, `service.py`, `knowledge.py`, `ekos_mcp.py`, `planner.py`, `guard.py`, `llm.py`, `quota.py`, `deadline.py`, `live.py`, `bundle.py`, `remote_user.py`, `public_role.py`, `templates/ekos_ai/ask.html`; 2,474 lines of Python | extension |
| Tests `tests/unit_tests/ekos_ai/` | 13 files | extension |
| `Dockerfile.ekos`, `requirements/ekos-image.txt`, `EKOS_AI.md`, `.github/workflows/image.yml` | the image is the official `apache/superset:4.1.1` with the package copied in and three drivers added (psycopg2, Trino, DuckDB 1.5.6 + duckdb-engine 0.17.0) | configuration |
| 44 upstream `.github/workflows/*` | deleted, so the fork runs no upstream CI | not a difference in Superset |
| `superset/initialization/__init__.py` | **the only upstream file changed**: seven lines that, when `EKOS_AI_ENABLED`, register `EkosAIRestApi` and the "Ask (AI)" view | patch, removable (below) |

- **The patch can go now, on 4.1.1.** Both 4.1.1 and 6.1.0 have `FLASK_APP_MUTATOR` in `config.py`, a function given
  the app after it is built. It can call `appbuilder.add_api(EkosAIRestApi)` and `add_view(EkosAIView, …)` from
  `superset_config.py`, so the fork would have zero changed upstream files.
- **Superset internals the package imports:**
  - `superset.commands.{chart,dashboard,dataset}.{create,update}` (`Create*Command`, `UpdateDashboardCommand`);
  - `superset.daos.database.DatabaseDAO`;
  - `superset.connectors.sqla.models.{SqlaTable,TableColumn}`;
  - `superset.models.core.Database`;
  - `superset.views.base_api.{BaseSupersetApi,statsd_metrics}`;
  - `superset.extensions.{db,security_manager}`, `superset.app.create_app`.

  Every one exists under the same path and name in 6.1.0. Their signatures are to be checked by running the tests.
- **Sign-in:** `remote_user.py` (an FAB `AUTH_REMOTE_USER` security manager, `PlatformUser`) and `public_role.py` (a
  role script) are configuration through `CUSTOM_SECURITY_MANAGER`. No patch.
- The branches `rfc0259-duckdb` and `work-0258` are fully merged into `ekos-4.1.1`. The working tree has an
  uncommitted `ask.html` edit and an untracked `test_templates.py`; I don't know whose they are, so they were left
  alone.

## P7.2 Extension spike: what the framework offers

| Plan point | Needs | 6.1.0 | 7.0.0rc3 | `master` |
|---|---|---|---|---|
| Backend routes calling EKOS over MCP as the signed-in person | `superset_core.rest_api` `@api`, under `/extensions/<publisher>/<name>/` | yes | yes | yes |
| MCP tools of Superset's own service | `superset_core.mcp` `@tool` | yes | yes | yes |
| A page or panel | view locations | SQL Lab only (`sqllab.leftSidebar`, `rightSidebar`, `panels`, `editor`, `statusBar`, `results`, `queryHistory`) | the same | adds `dashboard.header`, `dashboard.headerActions`, `dashboard.panel`, `dashboard.sidebar`, `dashboard.chartActions`, `explore.header`, `explore.panel`, `listView.{chart,dashboard,dataset}.*` |
| Dashboard state banner (point 4) | `dashboard.header` | **no** | **no** | yes (#46176, 1 Dec 2026) |
| "Where does this number come from" (point 5) | `explore.panel` or `dashboard.chartActions` | **no** | **no** | yes |
| Status in the dashboard list | `listView.dashboard.statusCell` | no | no | yes |
| Ask as a chatbot | the chatbot contribution type (#40968, June 2026) | not in the tag | not an ancestor of the tag (cherry-pick to be checked) | yes |

- **The older override registry is not the way.** 6.1.0 also has `getExtensionsRegistry()` (the `ui-overrides`
  registry) with keys `dashboard.nav.right`, `dashboard.slice.header`, `explore.chart.header` and `navbar.right`. It
  is filled only by code built into the frontend bundle, so using it means a frontend fork.
- **The consequence for the plan:** on a released Superset, points 4 and 5 cannot be extensions yet. The plan's own
  fallback applies: the banner and the lineage panel live on the EKOS side (a console page opened from the chart's
  description, and the health header as today) until a release carries the dashboard slots. At that point they move
  into the extension. The phase does not wait for upstream.

### P7.2, run on upstream `master` (23 December 2026)

**Set-up.**

- **Superset:** the official image `apache/superset:master`, built that day from `52aab02`, with
  `FEATURE_FLAGS["ENABLE_EXTENSIONS"]` and `EXTENSIONS_PATH`.
- **Metadata:** a copy of the P7.3 subject, migrated on by `superset db upgrade`.
- **The extension:** `spikes/studio-extension/`, scaffolded by `apache-superset-extensions-cli` 0.1.0 (PyPI) and built
  in `node:22`. A banner in `dashboard.panel`, a panel in `explore.panel`, and a backend route calling EKOS's MCP
  server.
- **EKOS:** `ekos mcp serve --http` over the Dolibarr estate, read-only.

| Question of the plan | Answer on `master` |
|---|---|
| Can an extension add a banner to the dashboard view? | **yes:** `dashboard.panel` renders full width between the header and the charts, on the real certified EKOS dashboard |
| A panel to the chart view? | **yes:** `explore.panel`, beside the chart |
| Its own backend route, calling out to an MCP server as the signed-in person? | **yes:** `/extensions/ekos/studio-spike/state` reads `g.user` (`analyst`), calls `ekos_status`, and gets EKOS's answer (83,200 objects, fresh) |
| Is it loaded without a fork? | **yes:** "Loaded 1 extension(s) at startup; 0 failed to initialize", on the unmodified image |
| EKOS's existing package on `master` | the fork's tests pass, 182 passed and 1 skipped, as on 4.1.1 and 6.1.0 |

Found on the way:

- The route lives at `/extensions/<publisher>/<name>/…`, **not** under `/api/v1/` as the scaffold's `publicPath`
  suggests.
- **An upstream gap:** the CLI's template (0.1.0, and `master`'s
  `superset-extensions-cli/…/webpack.config.js.j2`) hard-codes `publicPath: /api/v1/extensions/<publisher>/<name>/`.
  Under `SUPERSET_APP_ROOT` the host loads the remote entry with the prefix, but its chunks are then fetched without
  it (404), so the extension silently does not render. `publicPath: "auto"` fixes it. This is worth an upstream
  issue.
- The host firewall here drops container-to-host traffic on the Docker bridge, so the spike ran Superset with
  `--network host` on loopback. That is a fact of this machine, not of Superset.
- **The chat contribution** (one per extension, `contributions.chat`) is in `master`'s `superset-core`, so Ask can
  become a chat contribution. Not built in the spike.

**The verdict for RFC 0319.** On `master` every integration point of the plan fits the framework without a patch.

- **Target:** the first release that carries the dashboard and explore slots, which no published version does yet.
- **Until then, on 6.1.0:** Ask and the backend as an extension (SQL Lab slots, backend routes), the fork reduced to
  configuration (`FLASK_APP_MUTATOR`), and the banner and the panel on the EKOS side.

## P7.3 Upgrade spike (run, 23 December 2026)

**Subject.** A copy of the Dolibarr BI demo's metadata, taken read-only from the volume `ekos-doli-bi_superset-home`; the
original was never written. It is SQLite on alembic `48cbb571fa3a`, with:

- 3 virtual `ai_` datasets and their 3 metrics;
- 3 charts (line, bar, pie);
- 2 dashboards. One is certified "EKOS (pipeline health)" and has the health header in its layout. The other has no
  charts and no layout.

The secret key is the demo's, passed from its container's environment through a 0600 file deleted after the run.

| Check | Result |
|---|---|
| `superset db upgrade` with the official `apache/superset:6.1.0` | exit 0; 18 revisions, `48cbb571fa3a` → `4b2a8c9d3e1f` |
| Rows | datasets 3 → 3, columns 6 → 6, metrics 3 → 3, charts 3 → 3, dashboards 2 → 2, chart links 3 → 3, users 1 → 1 |
| Content | dataset SQL, metric expressions, chart parameters, dashboard layouts, `certified_by` and `json_metadata` byte for byte unchanged **by the migration**. Corrected in P7.6: opening a dashboard in 6.1 then rewrites its `json_metadata` label colours (`shared_label_colors` to a list, `map_label_colors` added); this comparison had been made before the dashboard was opened |
| The UI (6.1.0, with the image's DuckDB pins over the marts, read-only) | the certified dashboard renders: the health header ("Data pipeline: trusted · data as of 2026-12-18 12:52 UTC"), the certification badge and three charts with data. The other dashboard is empty, as it already was in 4.1.1 |
| EKOS's package registered by `FLASK_APP_MUTATOR` only, no patched file | 4 routes. `/api/v1/ekos_ai/sources` 401 without sign-in, the POST routes 405 to a GET, `/ekos-ai/` 302 to the login |
| The fork's committed unit tests (`git archive ekos-4.1.1`) in the official image | 6.1.0: 182 passed, 1 skipped. 4.1.1: 182 passed, 1 skipped. The skip needs DuckDB, which neither official image has |
| Dependencies that move | Flask-AppBuilder 4.5.0 → 5.0.2, pyarrow 14 → 16, Python 3.10 in both images (3.11 is the build default). SQLAlchemy stays 1.4, so the DuckDB pins (`duckdb==1.5.6`, `duckdb-engine==0.17.0`) still fit |

**Conclusion:** on this subject, the 4.1.1 → 6.1.0 upgrade keeps everything EKOS created, and EKOS's code runs
unchanged on 6.1.0 without the patch. Not covered:

- the Azure demo's PostgreSQL metadata;
- Ask end to end against a live EKOS and a model;
- `remote_user.py` under Flask-AppBuilder 5 with real proxy headers (only its unit tests ran).

## P7.4 Framing spike (run in Chromium)

- Superset 6.1.0 sends a content security policy through Talisman by default (`TALISMAN_ENABLED`): `default-src
  'self'` and no `frame-ancestors`.
- Its session cookie is `SameSite=Lax`, which a cross-site frame does not receive.
- **Measured on the running 6.1.0:** `X-Frame-Options: SAMEORIGIN`, the CSP above, and `session=…; HttpOnly; SameSite=Lax`.
  Chromium framing it from another origin (`127.0.0.1:58811`) logs "Refused to display … because it set
  'X-Frame-Options' to 'sameorigin'".
- **6.1.0 serves under a path:** `SUPERSET_APP_ROOT`, or `superset_app_root` in `superset_config.py`, through
  `AppRootMiddleware`. So the console can proxy Superset under its own origin (`/bi/`): one site, one cookie, and no
  loosening of Superset's frame or cookie rules.
- **Proposed:** the console reverse-proxies Superset at `/bi/`, with `SUPERSET_APP_ROOT=/bi`. Superset's
  `X-Frame-Options: SAMEORIGIN` then allows the console's frame.
- **Run (Chromium, 23 December 2026):** Superset `master` with `SUPERSET_APP_ROOT=/bi` behind nginx at
  `127.0.0.1:58840/bi/`, and a stand-in console page at `/` on the same origin framing `/bi/superset/dashboard/2/`. The
  person signs in once, at `/bi/login/`. The framed dashboard renders with its charts and the extension's banner,
  and nothing is refused. The only thing that failed was the extension's chunk path, fixed as above.
- **Not run:** the Windows (WebView2) and macOS (WKWebView) desktop webviews, and Linux's WebKitGTK through the
  desktop app. These need those systems.
