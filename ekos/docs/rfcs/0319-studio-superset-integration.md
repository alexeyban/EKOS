# RFC 0319: EKOS Studio — Superset integration and fork policy

**Status:** accepted (2026-12-23, by the owner), with decisions S1, S2, S7 and S8 as proposed in §3.
**Program:** RFC 0299 (Data Platform), Phase 7. The Phase 7 plan of 2026-12-23 calls this "RFC 0290". That number
was taken (the Talend generated-data sandbox), and RFC 0299 had reserved 0319 for it. Plan subtasks P7.6–P7.12.
**With:** RFC 0320 (shell, identity, install, upgrade).
**Evidence:** `docs/plans/ekos-studio-spikes.md`, which has the P7.1–P7.4 spikes and their measurements. The spike
extension is in `spikes/studio-extension/`.

**Builds on:**
- RFC 0056 and 0250 (generated SQL, its limits and its spend);
- RFC 0181 and 0182 (read scopes, the console's MCP gateway);
- RFC 0245 and 0246 (Ossie, the schema Ask is grounded on);
- RFC 0248, 0258 and 0259 (dashboards from questions, dashboard changes and health, gold marts on DuckDB);
- RFC 0315–0318 (ekos-govern: assets, terms, lineage, policies);
- RFC 0326 (a measure traced from chart to writer).

## 1. Problem

Superset is EKOS's BI module through a fork, `alexeyban/ekos-superset`, branch `ekos-4.1.1`. Upstream is two major
versions ahead. The plan wants the EKOS code in Superset as an extension on an unmodified release (exit criterion 6),
and it wants these on every dataset, chart and dashboard EKOS knows (exit criterion 4):

- descriptions and owners;
- state: healthy, late, or change pending;
- an answer to "where does this number come from".

This RFC says what runs where, on which Superset, and what is never allowed to become a patch.

## 2. What the spikes established

| Question | Answer | Spike |
|---|---|---|
| How far is the fork from upstream? | One upstream file changed: seven lines in `superset/initialization/__init__.py` that register the Ask API and view. Everything else is EKOS's own package (`superset/ekos_ai/`, 14 files), its tests, an image file and three drivers | P7.1 |
| Can that one change go? | Yes, on 4.1.1 and 6.1.0 alike: `FLASK_APP_MUTATOR` in `superset_config.py` registers the same API and view. Measured on 6.1.0: 4 routes, no patched file | P7.1, P7.3 |
| Does 4.1.1 → 6.1.0 keep what EKOS made? | Yes. On a copy of the Dolibarr BI metadata every dataset, metric, chart, dashboard layout, certification and health header is unchanged byte for byte, and the certified dashboard renders | P7.3 |
| Does EKOS's package run on the new bases? | Yes. The fork's tests pass, 182 passed and 1 skipped (DuckDB), on 4.1.1, 6.1.0 and `master` | P7.3, P7.2 |
| Can an extension put a banner on a dashboard and a panel beside a chart? | **On upstream `master` only.** There, `dashboard.panel` and `explore.panel` rendered the spike's banner and panel. 6.1.0 and 7.0.0rc3 have extension views in SQL Lab only | P7.2 |
| Can an extension have its own backend route that calls EKOS as the signed-in person? | Yes (`superset_core.rest_api`, at `/extensions/<publisher>/<name>/…`). The route read `g.user` and called EKOS's MCP | P7.2 |
| Does the extension work under a path prefix? | Only with `publicPath: "auto"`. The CLI template's fixed path makes the chunks 404 under `SUPERSET_APP_ROOT` | P7.2, P7.4 |

So the integration has **two stages**. The order of work does not depend on upstream; only where two features live does.

## 3. Decisions for the owner

| # | Decision | Taken (as proposed), with the reason |
|---|---|---|
| S1 | Target Superset version | **6.1.0 now** (the latest stable; the upgrade is measured lossless). Then **the first release that carries `master`'s dashboard and explore slots**: stage 2, one deliberate upgrade. No release candidate and no `master` build in a published Studio set |
| S2 | Extension or fork | **No fork.** On 6.1.0 the EKOS code is a Python package installed into the upstream image and registered by configuration (bin 2 of §4.1). In stage 2 the dashboard and chart parts become a Superset extension (bin 1). The patch bin starts and stays empty |
| S7 | Superset's own MCP write tools for agents | **Off by default.** An owner turns them on per workspace; they go through the console gateway with the person's limits (§4.6) |
| S8 | Licence of the EKOS package and extension | **MIT, like EKOS.** Superset stays Apache 2.0, and nothing of Superset's is copied into the package |

## 4. Design

### 4.1 Three bins, and the rule

Every piece of EKOS code in Superset is in exactly one bin:

1. **Extension:** a Superset extension (`.supx`: backend and frontend parts) loaded from `EXTENSIONS_PATH` with
   `ENABLE_EXTENSIONS`.
2. **Configuration:** a Python package installed into the image, registered from `superset_config.py`. The hooks are
   `FLASK_APP_MUTATOR`, `CUSTOM_SECURITY_MANAGER`, the Jinja context, feature flags, the theme and `SUPERSET_APP_ROOT`.
   All of these have long been supported.
3. **Patch:** a change to an upstream file. Each one gets an entry in `PATCHES.md` with the reason and an upstream
   pull request.

**The rule:** no feature is built as a patch. A feature that cannot be bin 1 or 2 lives on the EKOS side (the
console) until upstream can take it. The spike's verdict is that bin 3 starts empty. Keeping it empty is a test (§6),
not a promise.

### 4.2 Stage 1: 6.1.0, no fork (P7.6)

- **The repository.** `alexeyban/ekos-superset` stops being a Superset fork and becomes the home of two things:
  - the `ekos_superset` package (today's `superset/ekos_ai/`, renamed, with its tests);
  - an image definition: `FROM apache/superset:<pinned>`, the package, and the drivers psycopg2,
    `trino[sqlalchemy]`, `duckdb==1.5.6` and `duckdb-engine==0.17.0`. The pins are kept while Superset stays on
    SQLAlchemy 1.4, as it does in 6.1.0.

  The branch `ekos-4.1.1` is kept as a tag. No upstream file is in the repository.
- **Registration.** `superset_config.py` sets `FLASK_APP_MUTATOR` to a function from the package. It adds the Ask API
  and the Ask view (`appbuilder.add_api`, `add_view`), exactly as the patch did. Sign-in stays configuration:
  - `remote_user.py` through `CUSTOM_SECURITY_MANAGER`, the mechanism RFC 0320 makes the default;
  - `public_role.py` as a set-up script.
- **The dependency surface.** The package imports Superset's command classes, DAOs and models (spike P7.1 lists
  them). Those are internals, not an API. The package's tests run against the pinned image and against the next
  release candidate (§6), so a moved internal is found before an upgrade, not after.
- **Unchanged.** Ask (both modes, the "From EKOS" panel, the read-only guard, timeouts, per-person limits) and the
  bundle writer. The health header and certification are still written by `lakehouse dashboards publish-health`
  through the REST API.

### 4.3 Stage 2: the extension (P7.9, when a release carries the slots)

The extension's frontend registers:
- the **state banner** in `dashboard.panel`, replacing the markdown health header;
- **"Where does this number come from"** in `explore.panel`, and as a `dashboard.chartActions` entry;
- **status** in `listView.dashboard.statusCell` and `listView.chart.*`;
- **Ask** as the `chat` contribution, at most one per extension, if its evidence panel fits there. Otherwise Ask
  stays a page view.

The backend routes stay in the package (bin 2) or move into the extension's backend; either works in both stages.
The webpack `publicPath` is `"auto"` (§2).

**Until stage 2, the same features live on the EKOS side:**
- The banner is today's health header plus certification. RFC 0258's open question 2 (anyone who can edit the
  dashboard can edit the header) stays open until stage 2.
- The lineage panel is a console page, `/govern/trace?chart=<id>`. It is reached from a link that
  `publish-health` writes into each chart's description, and it shows RFC 0326's trace and RFC 0317's lineage.

The panel's content and its data source are the same in both stages. Only its frame changes. So P7.9 is built once,
as a console page whose body can later be mounted in the extension.

### 4.4 Integration points

| # | What the person gets | Stage 1 (6.1.0) | Stage 2 | Subtask |
|---|---|---|---|---|
| 1 | Ask, grounded and checked by EKOS | the package's page view, as today | chat contribution, or the same page | P7.7 |
| 2 | Dashboards from approved terms | `terms` mode becomes the default where the mart's terms are approved | the same | P7.7 |
| 3 | Datasets that describe themselves | dataset and column descriptions, metrics from mart measures, owners and certification, written through the REST API from the ledger | the same | P7.8 |
| 4 | State on every dashboard | health header and certification (RFC 0258) | banner in `dashboard.panel` | P7.9 |
| 5 | Where a number comes from | console page linked from the chart | `explore.panel` and a chart action | P7.9 |
| 6 | Glossary in context | the approved term in dataset and column descriptions (`[term]` prefix) | a hover in the panel | P7.9 |
| 7 | Charts and dashboards as catalog assets | every chart and dashboard read into the ledger (extends `dashboards sync`) as ekos-govern assets, with lineage | the same | P7.10 |
| 8 | Access from policies | RFC 0318's policies compiled to roles, dataset permissions and RLS, synced one way, drift reported | the same | P7.15 (RFC 0320) |
| 9 | Change a dashboard by asking | RFC 0258's flow from a link on the dashboard | a header action | P7.11 |
| 10 | Superset inside the shell | RFC 0320 | RFC 0320 | P7.16 |
| 11 | Agents use Superset through EKOS's rules | Superset's MCP service behind the console gateway, read tools only | the same | P7.12 |

### 4.5 Writes to Superset

EKOS writes to Superset only through its REST API or its MCP service, never to its database. Every write names its
reason in the ledger (`LakehouseRun`, or an ekos-govern event), as `publish-health` does today. A write that a person
made in Superset's own screens is kept. Two kinds are drift:
- access rules (P7.15);
- EKOS-owned fields (description, owners, certification, the banner).

Drift is reported and overwritten at the next sync, with a notice.

### 4.6 Superset's MCP service behind the gateway (P7.12)

The console gateway (RFC 0182) gets a second upstream per workspace, Superset's MCP service, under its own tool
prefix (`superset_*`).
- `mcp_policy` classes each tool. Read tools are class `read`; write tools are class `operate`, offered only when the
  workspace's owner has turned them on (S7).
- Calls carry the person's identity (RFC 0320 §4.3).
- The per-person daily allowance of RFC 0250 applies to any tool that starts a query.
- The chat (RFC 0187) never offers a Superset write tool, as it never offers a review tool.

### 4.7 How the extension's backend calls EKOS

The spike's backend route called EKOS's MCP directly and passed the user name in a header. That is not good enough
for a product, because any caller could name anyone. In Studio:

- **From the browser,** which is what the panels do: the extension's frontend calls the console's own API on the same
  origin (RFC 0320 §4.2). The person's console session goes with it, so their roles and read scope apply unchanged.
  No delegation is needed.
- **From Superset's backend,** which is what Ask does: calls go to the gateway with a **service token of kind
  `delegated`**, a new principal kind. It names the person, and `authz` allows it only for `read` tools and only on
  behalf of a person the console signed in (the proxy's header, RFC 0320 §4.3). The token reaches Superset as a file in
  its secrets directory (RFC 0232's `EKOS_SECRETS_DIR` pattern). `authz` refuses a delegated principal `review`, `admin` and `platform`,
  as it refuses an API token.

## 5. Phases

| Phase | Work | Exit |
|---|---|---|
| P7.6 | Repository reshaped (§4.2); image on 6.1.0; `FLASK_APP_MUTATOR` registration; the Azure demo's PostgreSQL metadata upgraded on a copy first | the P7.3 checks pass on both demos' metadata; the package tests pass; `PATCHES.md` is empty |
| P7.7 | Ask on 6.1.0, live, against EKOS and Ollama: both modes, the evidence panel, limits, `terms` default | the three outcomes (answer, proposal, refusal) on the Dolibarr estate |
| P7.8 | Dataset sync from the ledger | every gold mart has its dataset, descriptions, metrics and owners; a second run writes nothing |
| P7.9 | Lineage page and links; glossary in descriptions | from every chart of the demo dashboards, the trace reaches source columns and writing code |
| P7.10 | Superset assets in the ledger | a dashboard EKOS did not publish appears in the catalog and in impact lists |
| P7.11 | Dashboard change flow from the dashboard | a change request started from the dashboard reaches RFC 0258's review |
| P7.12 | Superset MCP behind the gateway | a read tool answers through the gateway; a write tool is refused until turned on |
| Stage 2 | Extension for points 4, 5 and 6; Ask as chat if it fits | on the first release with the slots; the console page stays as the fallback for one set |

## 6. Tests

- **Zero patches:** CI compares the image's Superset with the pinned upstream image file by file, and any difference
  fails. Only the package directory, the drivers and the configuration may be added.
- **Upgrade:** the P7.3 harness (row counts, byte-for-byte content, the certified dashboard rendering) runs in
  `ekos studio upgrade`'s test from the previous two sets (RFC 0320), on SQLite and PostgreSQL metadata.
- **Next release:** the package's tests and the extension's build run against Superset's newest release candidate,
  weekly. This only reports: it does not fail the build of a set pinned to the stable release.
- **Identity:** a delegated token used for a write tool, or for a person the console did not sign in, is refused.
  The test lives beside `test_authz_routes.py`.
- **Drift:** an access rule changed in Superset's screens is reported and put back at the next sync.

## 7. Risks and open questions

1. **The slots may change before a release.** `dashboard.panel` and `explore.panel` are 3 weeks old on `master`.
   Stage 2 is planned against the release, not against `master`, and the console page fallback stays for one set.
2. **Superset internals.** The package uses internal command classes. If a release moves them, the weekly
   release-candidate run (§6) reports it; the fix goes in the package, never as a patch.
3. **Ask as chat.** Whether the evidence panel fits the chat contribution is unknown until stage 2. The page view
   stays meanwhile.
4. **Upstream issue.** The extensions CLI template's fixed `publicPath` breaks extensions under an app root. Filing
   it is the owner's decision; the EKOS extension sets `"auto"` either way.
5. **Not measured:**
   - the Azure demo's PostgreSQL metadata through the upgrade;
   - Ask end to end on 6.1.0 against a live model;
   - `remote_user.py` under Flask-AppBuilder 5 with real proxy headers (only its unit tests ran).

   P7.6 and P7.7 measure these first.

## 8. Not in this RFC

The shell, the proxy, identity, the install and the upgrade commands are RFC 0320. Policy compilation itself
(RFC 0318's model into rules) is ekos-govern's P6.17–P6.18; this RFC only consumes its output in Superset.

## 9. Implementation log

### 9.1 P7.6, 2026-12-23 (`alexeyban/ekos-superset`, branch `studio`, commits `52a88e4`, `4f943df`)

- **No fork.** The branch holds 39 files: the package `src/ekos_superset/` (renamed from `superset.ekos_ai`; the API
  path `/api/v1/ekos_ai`, permissions, the `ekos_ai_usage` table and every `EKOS_AI_*` setting keep their names),
  its tests, `Dockerfile` (`FROM apache/superset:6.1.0`, the package and the three drivers installed with `uv`),
  `PATCHES.md` (empty), MIT. The fork's last state is the tag `ekos-4.1.1-fork`.
- **Registration:** `ekos_superset.register.register` is `FLASK_APP_MUTATOR`. On the upgraded Dolibarr metadata it
  registered the same four routes as the patch: `/sources` 401 without sign-in, `/sql` and `/dashboard` 405 to a
  GET, `/ekos-ai/` 302 to the login.
- **Zero patches, measured:** `scripts/check-no-patches.sh` hashes every file of the `superset` package in the
  built and the upstream image. 2,425 were identical; an image with one line appended to
  `superset/initialization/__init__.py` fails it. CI runs it on every build.
- **Tests:** 190 passed in the built image, with nothing skipped (the DuckDB test now runs, the image having
  DuckDB). Two of them are new: the registration, and the Ask page's messages.
- **Upgrade:** a copy of the Dolibarr BI metadata (4.1.1) was migrated by the new image (18 revisions, exit 0).
  Datasets, columns, metrics, charts, dashboard links and users were unchanged. In a browser the certified
  dashboard rendered its health header and three charts, and the Ask page and its menu entry were there.
- **Found:**
  - **Opening a dashboard in 6.1 rewrites its label colours.** It converts `json_metadata.shared_label_colors` to
    6.x's form and adds `map_label_colors`. The migration alone leaves the field unchanged (checked on a copy never
    opened), and P7.3's note was corrected. RFC 0258's drift check compares layouts and charts, so it is not
    affected.
  - **The login page leaves a stale message.** Superset 6.1's login page posts an event to `/superset/log/` before
    sign-in, which leaves "Access is Denied" queued in the session. 4.1.1 does not. Superset's own React pages
    never show queued messages, so the Ask page was the first page to show it. Now the Ask page takes queued
    messages and shows none (`{% block messages %}`).
- **CI:** build, the patch check, the tests and the push pass; the image is
  `ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.25`. `latest` stays on the 4.1.1 image until deployments move.
- **The owner's acts, done the same day once the owner confirmed them:**
  - **Default branch:** `studio` is now the repository's default branch.
  - **The live Dolibarr BI stack is on 6.1.0.** The volume was backed up first
    (`<workspace>/backups/superset-home-4.1.1-*.tar`) and migrated (18 revisions). Datasets, columns, metrics,
    charts, dashboards and users were identical before anyone opened a dashboard. The stack change is
    `ekos-lakehouse-dolibarr` `d8f9577`.
  - **The Azure demo cannot be upgraded: it no longer exists.** No `ekos` resource group is in any of the three
    subscriptions, so there is no PostgreSQL metadata to upgrade.

### 9.2 P7.7, 2026-12-23 (Ask live on 6.1.0; ekos-superset `studio` up to image `6.1.0-ekos.29`)

Run live on the migrated Dolibarr stack. EKOS was `ekos-lakehouse mcp serve --http` over the estate, and the model
was the local Ollama `qwen2.5-coder:3b`, so no call was metered.

- **First run: nothing happened.** Superset 6.1's CSP (`script-src 'self' 'strict-dynamic' 'nonce-…'`) blocked the
  Ask page's inline script, so both buttons did nothing. The fix (the script takes `csp_nonce()`) and its test had
  been written beside the 4.1.1 fork, uncommitted (the image `…-nonce` the demo ran). They moved into `studio`.
- **The three outcomes, after the fix:**
  - **Answer:** "Total sales per month" got checked SQL and its rows (31 s).
  - **Dashboard:** a two-chart dashboard came with the "From EKOS" panel (ledger ids and evidence), the step log,
    and the person's allowance (98/100 left).
  - **No guess:** a question outside the marts (employee salaries) came back as a question to the person. A
    request to delete rows was drafted as `DELETE …`, and after EKOS's check the model gave up ("impossible");
    nothing ran.
- **`terms` as the default (§4.4 point 2):** `EKOS_AI_DASHBOARD_MODE` gained `auto`, the new default. It uses terms
  when EKOS offers `ekos_dashboard_compile`, the tool lists a gold mart, and Superset queries through Trino;
  otherwise it uses checked SQL. Explicit `sql` and `terms` are unchanged.
  - **Why only through Trino:** found live. The tool compiles each chart for the plan's Trino catalog, and the
    reconciliation reads silver in the same engine. On the Dolibarr estate, whose gold marts are DuckDB (RFC 0259),
    a terms dashboard failed with "Catalog iceberg does not exist".
  - **"Approved", as built:** it means "listed by the tool", that is, a mart file in the pipeline repository's
    `marts/`. Marts get there through RFC 0215's reviewed requirement and RFC 0228's merge. No ledger approval is
    read.
  - **Live, through `auto`:** the vocabulary was read once. A chart no mart serves came back as a request for
    clarification ("no gold mart serves it today").
- **Limits:** the per-person and instance allowances were counted down on every question (98 → 93 of 100). The
  read-only guard was not reached, because EKOS's check stopped the `DELETE` before it.
- **The lakehouse against 6.1:** `lakehouse dashboards publish-health` wrote the header and certification ("late":
  the pipeline last ran 127 h earlier). Its REST client already sends Superset's CSRF token, which 6.1 requires for
  bearer-token writes.
- **Test objects removed:** the dashboards, charts and datasets the test questions created were deleted. The
  stack and the MCP server were stopped, as they were found.
- **Open:** terms on DuckDB gold needs `ekos_dashboard_compile` to compile for the engine the BI reads, and silver
  reachable from it (ekos-lakehouse).

### 9.3 P7.8, 2026-12-24 (dataset sync; ekos-lakehouse 6008e48, its devlog_81)

`lakehouse dashboards datasets [--dry-run] [--json]` (class `external`; writes need `superset-datasets = true`).

- **What each gold mart's dataset gets:**
  - the specification's prose as its description;
  - each dimension's and measure's definition as its column's description;
  - one metric per measure that rolls up from the mart's rows: `sum` and `count` as `SUM(<measure>)`, `min` and
    `max` as themselves. An average or a distinct count is named as skipped, never given a wrong metric;
  - owners: the data product's owner, else its domain's owners, matched to Superset users by name or e-mail. A
    name that matches no user, or more than one, is reported and not written;
  - certification `EKOS (data product)` when the product is published as built.
- **Ownership of fields (§4.5):** the description, column descriptions, EKOS's own metrics (marked
  `extra.ekos_measure`), owners and certification are EKOS's. A change made in Superset's screens is put back. A
  metric or certification someone else made is kept.
- **Superset's dataset `PUT` replaces its column and metric lists.** So every existing row is sent back with its id,
  and only when one changed.
- **Live on the Dolibarr estate (Superset 6.1.0, DuckDB gold):**
  - the dry run planned three datasets;
  - the first run created datasets 4, 5 and 6 with their descriptions, column descriptions and two metrics each;
  - the second run was "unchanged" for all three;
  - a description edited by hand was put back by the next run, and the run after that was unchanged again;
  - `sales` and `lines` answered 393,311.60 over 1,098 lines through `/api/v1/chart/data`.
  The metadata was backed up first (`superset-home-6.1.0-before-p7.8-…tar`).
- **Not met: owners.** The estate has no data product, so the catalog names no owner, and the run says so for each
  mart. Naming one is the owner's act. The owner and certification paths are covered by the lakehouse tests.

### 9.4 P7.9, 2026-12-24 (lineage page and glossary in context; ekos-lakehouse 9a1948f, its devlog_82)

- **From a Superset chart to its trace.** `lakehouse dashboards sync` records the column names each chart's SQL
  uses. For a chart with a bundle it records the mart columns its terms are served by. `lakehouse trace
  --superset-chart <id>` takes the one mart the chart reads and the measures of it the chart names, and traces each.
  Reading no mart, several, or naming no measure is an error that says which; nothing is guessed.
- **The page is an extension page, not `/govern/trace`** (§4.3 named that path). Lakehouse's "Where a number comes
  from" page is at `…/x/lakehouse/trace`, with the chart as its selection. The one console change is generic:
  extension pages take their selections from the URL (`?superset-chart=1`) and write them back when one is chosen.
  Panels still send only their declared params, checked as before. The page's body is the same JSON a stage 2
  `explore.panel` would show.
- **The link on the chart.** With `console-trace-url` set, `publish-health` keeps one line, last, in each chart's
  description: `Where this number comes from: <url>?superset-chart=<id>`. The rest of the description is a
  person's and is kept.
- **Glossary in context (§4.4 point 6, stage 1).** An approved term linked to a gold mart's table or column leads
  that description in the dataset sync as `[Term] `. Drafts, changed and deprecated terms are not shown.
- **Live on Dolibarr (Superset 6.1.0):**
  - charts 1, 2 and 3 traced to `llx_facturedet.total_ht`, `llx_facture.total_ttc` and
    `llx_facture_fourn.total_ht`, each with the PHP methods that write the column;
  - the mart's reconciliation and bronze's green run are marked verified;
  - the links were written into all three charts, and the second run left them alone;
  - a browser on a scratch console (token mode, its own home) opened `?superset-chart=1` straight onto chart 1's
    chain, and clicking chart 3 moved the URL to `?superset-chart=3`.
  The exit (from every chart of the demo dashboards, the trace reaches source columns and writing code) is met.
- **Speed.** A trace read the whole ledger two or three times, about 5 s each on Dolibarr's 83,203 objects. It now
  reads it once: from a chart it takes 6 s in release, down from 17 s. A console panel's limit is 20 s.
- **Open:** no approved glossary term is linked to a gold column on the estate, so no `[Term]` shows there yet.
  Approving one is the owner's act.

### 9.5 P7.10, 2026-12-24 (Superset assets in the ledger; EKOS f849c567, ekos-lakehouse 99e339c, its devlog_83)

- **What is recorded.** `lakehouse dashboards sync` records every dashboard and chart Superset holds, whoever made
  them (health still covers only what `select` picks):
  - objects `LakehouseDashboard` and `LakehouseChart`, keyed by Superset's id;
  - `ReadsFrom` chart → every ledger object the chart's dataset names: the live table (schema on `owner`), a dbt
    model of that name, and for a gold mart its `gold__<mart>` model and `LakehouseMart`. Matching is by name
    only, and an unmatched read is kept as `unresolved`;
  - `FeedsInto` chart → dashboard.
  Objects are written only when changed and edges only when new. What left Superset gets one `removed` version.
- **The catalog.** ekos-govern has asset types `dashboard` and `chart` in a new layer `bi`, qualified
  `bi/<tool>/dashboard|chart/<id>`. A removed one is not an asset. Lineage draws them through those edges.
  - The catalog index is version 19, and the console's catalog filters accept the new type and layer.
  - `lineage::NOT_YET` no longer says charts are missing; it says what is still left to `lakehouse trace`.
- **Live on Dolibarr:**
  - a dashboard made by hand (chart over the P7.8 gold dataset) appeared in `govern search --type dashboard`;
  - it also appeared in the downstream lineage of `lakehouse/gold/gold__sales_by_product_month`, and of
    `lakehouse/bronze/doli_dolibarr.llx_facturedet` at depth 4;
  - the first sync wrote 7 objects and 20 edges, and the second sync nothing;
  - deleted in Superset, the test chart and dashboard were marked removed at the next sync and left the catalog.
  The exit (a dashboard EKOS did not publish appears in the catalog and in impact lists) is met.
- **Seen, not changed:** from a live source table, the downstream walk passes through the code that writes it and
  stops at the 400-node cap before BI.

### 9.6 P7.11, 2026-12-24 (a dashboard change from the dashboard; ekos-lakehouse 748f2a6, its devlog_84)

- **The way in.** The health header `publish-health` writes ends with "ask for a change"
  (`console-change-url`, `?superset-dashboard=<id>`). It opens the lakehouse console page "Change a dashboard"
  already on that dashboard. The page holds the dashboards (`lakehouse dashboards list`: each Superset dashboard
  with its bundle key or "adopt it first"), the changes asked for with their merge requests, and the versions.
  Its actions are adopt, preview, ask for the change, show the review, request the merge, and merge (class review,
  so the console sets `--as` to the signed-in person).
- **By Superset id.** `dashboards change|versions|branches --superset-dashboard <id>` look the key up from the
  bundles. A dashboard without one is refused with the adopt command to run first.
- **Found live and fixed:** a change asking for what a chart already showed was published as a copy. `change` now
  returns `unchanged` and writes nothing.
- **Live on Dolibarr (Superset 6.1.0, DuckDB gold):**
  - dashboard 2 (fork-published) was adopted;
  - a second person asked, in words, "Show sales per month as a bar chart";
  - with the change model routed to local Ollama, a 3B model gave no valid change in three attempts and nothing
    changed; a 7B model drafted line → bar plus a grouping nobody asked for, and the preview showed both;
  - asked for, the change became a copy on a branch, with the original untouched;
  - the merge request was opened, and the page showed it from the header's link.
  The exit (a change request started from the dashboard reaches RFC 0258's review) is met. The test objects were
  removed afterwards, and the pipeline repository was reset to where it was.
- **Open:** the review's row preview reads through Trino, so on DuckDB gold it shows an error in place of rows.
  This is the same point as P7.7's terms on DuckDB.

### 9.7 P7.12, 2026-12-24 (Superset's MCP behind the gateway; ekos-superset 00b2c96)

- **The image.** The official image leaves out Superset's `fastmcp` extra, so `superset mcp run` could not start.
  The EKOS image adds `fastmcp==3.4.17`, inside Superset's own range (`>=3.1.0,<4.0`). It adds only new packages
  besides `certifi` (the two images' package lists compared). CI checks that the service imports.
- **The gateway.**
  - Superset's tools are offered as `superset_<tool>`, decided by a fixed list (`app/superset_mcp.py`) and not
    by what the upstream says: 15 read tools need `read`; 9 write tools (with `execute_sql`) need `operate` and
    the workspace's switch `superset_writes`, which is off (S7; migration 6).
  - The owner flips the switch with `PUT /api/workspaces/<id>/superset-mcp` (admin).
  - A tool Superset adds later is never offered (its policy is `admin`, which no gateway call is given).
  - Query tools (chart data, previews, SQL) spend `superset_mcp_queries_per_day` per caller.
  - A restricted reader gets none, and the chat never reaches them (a test scans `app/chat`).
- **Identity: not met on 6.1.0.**
  - Each call carries a one-minute HS256 token whose `sub` is the console subject, and Superset checks it at
    its door: a wrong secret gets 401.
  - But Superset 6.1.0 never maps the token to a user. Its `get_user_from_request` reads only `g.user`, which
    it clears for each tool, and `MCP_DEV_USERNAME`; `default_user_resolver` is defined and never called. So
    every tool runs as one configured user.
  - Making the token's user reach a tool on 6.1.0 would mean replacing a Superset function at run time, which
    §4.2 rules out. Upstream `master` (2026-12-22) resolves the JWT user first, so the subject reaches Superset
    from the next release without a change here.
  - Until then the demo runs tools as `ekos_mcp` (Gamma plus read access to data). Per-person rights, audit and
    allowance are the gateway's, and writes stay off.
- **Live (Dolibarr, Superset 6.1.0):**
  - Superset listed exactly the 24 tools the gateway classes, once `MCP_TOOL_SEARCH_CONFIG = {"enabled":
    False}` replaced its search proxy;
  - through the gateway an operator token saw EKOS's 44 tools and the 15 read tools;
  - `superset_get_chart_data` returned chart 2's data;
  - `superset_generate_chart` and `superset_execute_sql` were refused while writes were off; after the owner
    turned writes on all 24 were listed, and turned off they were refused again;
  - the token could not flip the switch (403).
  The exit (a read tool answers through the gateway; a write tool is refused until turned on) is met.
- **Decided by the owner (2026-12-24):** on Superset 6.1.0, agent tools run as one service user. Per-person
  identity inside Superset follows with the release that resolves the token's user.
- **Open:** per-person identity inside Superset waits for its next release. Superset's own RBAC for the service
  user decides what the read tools see (`list_dashboards` returned none for the Gamma user).

