# RFC 0320: EKOS Studio — one shell, one sign-in, one install

**Status:** accepted (2026-12-23, by the owner), with decisions S3, S4, S5, S6 and S9 as proposed in §3.
**Program:** RFC 0299 (Data Platform), Phase 7. The Phase 7 plan of 2026-12-23 calls this "RFC 0291". That number
was taken (Pentaho repositories), and RFC 0299 had reserved 0320 for it. Plan subtasks P7.13–P7.24.
**With:** RFC 0319 (Superset integration and fork policy).
**Evidence:** `docs/plans/ekos-studio-spikes.md`, P7.4 (framing, run in Chromium).

**Builds on:**
- RFC 0127 and 0198 (the console, extension pages);
- RFC 0180–0185 (roles, read scopes, the MCP gateway, operations, settings, the installer);
- RFC 0232 (clouds, Helm, Terraform), RFC 0251 (sign-in by a platform), RFC 0261 (the EKOS.DEV desktop app);
- RFC 0308–0311 (the native engine), RFC 0312–0314 (ekos-flow), RFC 0315–0318 (ekos-govern);
- RFC 0300–0307 (ekos-cdc).

## 1. Problem

The earlier phases built the modules: capture, lakehouse, flow, govern, and BI through Superset. Each has its own
address, its own sign-in and its own install steps. The plan's exit criteria 1–3 and 7 ask for one window, one
sign-in, one menu, and one install and upgrade for a set of versions tested together. A person must be able to go
from a source database to an answered question without knowing which component did what.

## 2. What the framing spike established (P7.4)

- **Superset 6.1.0 refuses to be framed by another origin.** It sends `X-Frame-Options: SAMEORIGIN` and a content
  security policy without `frame-ancestors`, and its session cookie is `SameSite=Lax`. Chromium refused the frame.
- **Superset serves under a path** (`SUPERSET_APP_ROOT`). Behind a same-origin proxy at `/bi/`, a console page framed
  a dashboard. The charts and the extension's banner rendered, nothing was refused, and Superset's security headers
  were left as they are.
- **Found while writing this RFC:** the console's session cookie is Starlette's default, named `session`, and
  Superset's is also `session`. On one origin, the two would overwrite each other. Superset's cookie must be renamed
  and scoped to `/bi` (§4.2).
- **Not tested:** the desktop app's webviews, WebView2, WKWebView and WebKitGTK (RFC 0261 §2.9). The design below
  needs nothing a browser engine does differently, since everything is one origin. That is to be shown in P7.21, not
  assumed.

## 3. Decisions for the owner

| # | Decision | Taken (as proposed), with the reason |
|---|---|---|
| S3 | The name | "EKOS Studio" names the installed set; the desktop app keeps its name, EKOS.DEV. Decide before any public mention |
| S4 | Identity for team installs | **Bring your own OIDC provider for the console**, as today (Entra ID, Keycloak, Dex, Google); none bundled. **Superset does not sign in on its own:** it trusts the console's proxy (§4.3). This replaces the plan's "the console as issuer for single-user installs". One mechanism then serves every install, and no second token format is needed |
| S5 | PostgreSQL | One instance, one database per service (Superset, flow state, catalog), one role each. Helm can still point any of them at its own server |
| S6 | Superset on a laptop | **A container where Docker or Podman is present, else not offered** in the first set. A bundled Python environment for Superset (about 1 GB, three operating systems) is its own project. P7.21 measures both and the owner decides again with numbers |
| S9 | When the phase starts | The spikes are done. Lanes B and C (P7.13, P7.14, P7.18) need nothing from Superset's upgrade, so they can start now. P7.15 waits for ekos-govern's policy compiler (P6.17–P6.18) |

## 4. Design

### 4.1 The shell and its modules (P7.13)

The shell is the console that exists: `web/ui`, in a browser or in the EKOS.DEV app. Studio adds no second front end.

- **Menu.** Sources, Capture, Lakehouse, Flow, Govern, BI. A module shows only when the installed set has it and it
  answers its health check.
- **Module discovery.** Two sources:
  - the set's manifest (§4.4) says what is installed;
  - each module's health route says whether it runs.

  EKOS extensions' pages keep coming from `ekos extensions --json` (RFC 0198). A module is a menu group, and an
  extension page sits inside one.
- **Capture** gets a status page: each source's mode, lag, position, preflight result and DBA script, all from
  ekos-cdc's ledger facts. Start and stop go through ekos-flow, never directly.
- **Flow and Govern** mount the pages their phases built. **BI** is §4.2.
- **Search across modules** (P7.17): the command palette of RFC 0261 searches ekos-govern's index (RFC 0315), which
  already holds Superset's charts and dashboards as assets once RFC 0319's P7.10 lands.

### 4.2 Superset under the console's origin (P7.16)

The console's API reverse-proxies Superset at `/bi/`:

- **The route.** `web/api/app/routes/bi.py` streams requests and responses through `httpx` to Superset's internal
  address. It forwards no `Authorization` header and no console cookie, and it adds the identity header of §4.3.
  Before it does anything else, it strips that header from the incoming request.
- **Superset's configuration**, written by `ekos studio init`:
  - `SUPERSET_APP_ROOT = "/bi"`;
  - `SESSION_COOKIE_NAME = "ekos_bi_session"` and `SESSION_COOKIE_PATH = "/bi"`, so the console's `session` cookie
    and Superset's never collide (§2);
  - Talisman left on: `SAMEORIGIN` now allows the console's frame;
  - the extension built with `publicPath: "auto"` (RFC 0319 §2).
- **Superset listens only where the proxy can reach it**: loopback on a laptop, the compose network on a server, a
  ClusterIP Service in Kubernetes. It is never published. `ekos studio doctor` checks that Superset is not reachable
  from outside, because §4.3's trust depends on it.
- **The BI page** frames `/bi/superset/welcome/`. Deep links go both ways:
  - an EKOS page links to `/bi/superset/dashboard/<id>/` or `/bi/explore/?slice_id=<id>`;
  - the extension's panels link back to `/govern/…`.

  Both are plain same-origin links.
- **Embedded dashboards on EKOS pages** (a product page, a mart page) are the same framed URL with
  `?standalone=1`. Being one origin, they need no guest token and no embedded SDK.

**Why the console proxies rather than a separate front proxy:**
- The console is already the one process every install has, on all three targets.
- The desktop app loads only the console's loopback origin (RFC 0261), and `/bi/` is on it.

A server install may still put its own TLS proxy in front of the console, as today.

### 4.3 One sign-in (P7.14)

- **The console signs the person in**, as today: OIDC, platform sign-in (RFC 0251), or local mode's one-time code on
  a laptop.
- **Superset trusts the console's proxy.** For each request, the proxy sets `X-EKOS-User: <subject>` and
  `X-EKOS-Groups`. The header goes only to requests of a signed-in console principal of kind `user` or `local`; an API
  token never gets a Superset session. Superset runs the security manager that `remote_user.py` already is
  (Flask-AppBuilder `AUTH_REMOTE_USER`), changed to read these headers. A user unknown to Superset is created with
  the roles their groups map to.
- **The result:** one sign-in. P7.4's stand-in needed a second sign-in at `/bi/login/`; with this, there is none.
  The person who signs out of the console has no Superset session either, since every Superset request comes through
  the proxy.
- **Roles from one place** (P7.15). ekos-govern's policies (RFC 0318) compile to:
  - console role bindings;
  - Superset roles, dataset permissions and row-level-security rules;
  - SQL endpoint roles (RFC 0311).

  P6.18 builds the Superset part, and this RFC only schedules it into the set. One direction only, govern to
  Superset. A change made in Superset's screens is drift (RFC 0319 §4.5).
- **Agents** reach Superset only through the console's MCP gateway (RFC 0319 §4.6), never through `/bi/`.

### 4.4 The set and its manifest (P7.18)

A Studio set is a manifest, `studio-set.toml`, published with each release. It pins:
- every component's version and image digest or binary checksum (EKOS with its extensions, ekos-cdc, the engine
  profile, Superset's image with the EKOS package, PostgreSQL);
- the order of migrations (§4.6);
- the two earlier sets it can be upgraded from.

Only a set that passed the end-to-end run of the plan's section 7 is published.

`ekos studio init` writes the install's own `studio.toml`: the set it follows, the modules chosen, the engine
profile (native, or Trino), and the target (laptop, server, Kubernetes, Azure). `init` is written over RFC 0185's
`setup`: same answers file, same pure plan and `Effects` apply, so tests start no services.

#### 4.4.1 Amendment, 2026-12-25: a checksum per target, and where a published set lives

Found when EKOS 1.9.0 was released and the set's binaries were to be pinned:

- **One checksum cannot pin a component built for six targets.** A binary component may carry `sha256_targets`, a
  table from release target to checksum, beside the single `sha256`. `ekos studio doctor` compares the running
  program with its own target's entry and falls back to `sha256`. A target the table does not list is not pinned.
- **The checksum is the program's, not its archive's.** `doctor` hashes the running program, so `SHA256SUMS`
  (archives) is not the source. `scripts/studio-set-checksums.sh <repository> <tag> <program>` checks each plain
  archive against `SHA256SUMS`, opens it and prints the table.
- **The built-in set never pins its own `ekos` component.** A program cannot hold its own checksum, and the console
  image holds that program, so it cannot hold its own digest either. A stale digest under a new version would make
  compose pull the old image under the new tag, so both stay empty in `crates/cli/studio/studio-set.toml`.
- **A published set is therefore a file of the release**, read with `ekos studio init --set` and
  `ekos studio upgrade --set`. The built-in set stays a candidate.
- **A set with `sha256_targets` is not read by EKOS 1.9.0** (unknown keys are refused), so the first published set
  needs the release after it.

### 4.5 Commands

| Command | What it does | Built on |
|---|---|---|
| `ekos studio init` | choose the set, modules, profile and target; write `studio.toml`, the compose file or Helm values, Superset's configuration | RFC 0185 `setup` |
| `ekos studio up` | start, wait for each module's health, print the address | RFC 0185 `console` |
| `ekos studio status` | per module: version, health, last run; `--json` | new |
| `ekos studio doctor` | ports, memory, disk, identity, Superset not exposed (§4.2), cookie names, set integrity | `ekos doctor` |
| `ekos studio upgrade --to <set>` | §4.6 | new |
| `ekos studio backup \| restore` | RFC 0183's home backup plus a dump of each PostgreSQL database and Superset's metadata | RFC 0183 |

Every command gets a row in `commands/catalogue.rs::CLASSES`: `status` is read; `init`, `up`, `upgrade`, `backup`
and `restore` are admin.

### 4.6 Upgrade (P7.20)

`upgrade` is what earns the word "product". It runs in a fixed order and stops at the first failure:

1. Check the target set lists the current one as an upgrade source.
2. Back up (§4.5). Without a complete backup, there is no upgrade.
3. Stop writers: ekos-flow's schedules and ekos-cdc's streams, each at a known position.
4. Migrate each store in the manifest's order:
   - the console database (`models.MIGRATIONS`);
   - ekos-flow's state;
   - the catalog;
   - Superset's `superset db upgrade`, measured on 4.1.1 → 6.1.0 in P7.3.

   The ledger is append-only and has no migration; a search index of another `CONTENT_VERSION` is rebuilt.
5. Start the new set, then run the smoke test: the P7.3 checks on Superset, one EKOS read per module, one framed
   dashboard.
6. On any failure, restore the backup and start the old set. Rollback is exercised once on purpose in every set's
   end-to-end run.

### 4.7 Targets (P7.19, P7.21, P7.22)

| Target | Form | Notes |
|---|---|---|
| Laptop | the EKOS.DEV app starts the console; Superset in a local container (S6) | a laptop without a container runtime gets Studio without BI, a valid install |
| One server | the compose file from `init`; secrets as files (RFC 0232's `EKOS_SECRETS_DIR`) | extends `deploy/docker-compose.yml` |
| Kubernetes | the Helm chart from the same manifest | extends `deploy/helm/ekos`; one replica stays (RFC 0232's lease) |
| Azure | the customer-managed offer, updated to the set | through RFC 0232's Terraform modules |

### 4.8 Footprint

Studio publishes, per set, measured on a reference machine:
- memory at idle and during a pipeline run;
- cold start;
- disk.

Each is measured for the native and the Trino profile, with Superset and PostgreSQL shown on their own lines (plan
§"Footprint").

## 5. Phases

| Phase | Work | Exit |
|---|---|---|
| P7.13 | Modules in the menu; discovery; Capture page; Flow and Govern mounted | a set without ekos-cdc shows no Capture; with it, lag is shown |
| P7.14 | The `/bi/` proxy and remote-user sign-in | one sign-in reaches a framed dashboard; a request to Superset carrying a forged `X-EKOS-User` is refused or stripped; signing out of the console ends access to `/bi/` |
| P7.15 | Policy sync to Superset (with P6.18) | a classified column is masked for a restricted reader in Superset and at the SQL endpoint |
| P7.16 | Framing, embedded dashboards, deep links | from a mart page to its dashboard and back |
| P7.17 | Command palette search across modules | a table name finds its source page, its asset, its catalog page and its charts |
| P7.18 | Manifest; `init`, `up`, `status`, `doctor` | a fresh server from `init` to every module healthy |
| P7.19 | Compose and Helm from the manifest; one PostgreSQL | `helm template` and the compose file both validate in CI |
| P7.20 | `upgrade`, `backup`, `restore` | upgrade from each of the previous two sets; one rollback on purpose |
| P7.21 | The desktop app with Studio; Superset on a laptop | the framed dashboard in WebView2, WKWebView and WebKitGTK |
| P7.22 | The Azure offer on the set | the offer deploys the set |
| P7.23–24 | The plan's end-to-end run on three targets; measurements; the final demo | the plan's section 7 |

## 6. Tests

- **Proxy:** in `web/api/tests`:
  - the identity header is stripped from incoming requests and set only for user and local principals;
  - cookies of the other side are never forwarded;
  - the `/bi/` route declares its `authz` action (`test_authz_routes.py`).
- **The two cookies:** an end-to-end check that signing in to both leaves both sessions valid. It would fail today
  with the default cookie names, so it is written first.
- **`init`:** pure plans from answers, as RFC 0185 tests `setup`. `doctor` reports a Superset reachable from outside.
- **`upgrade`:** from the previous two sets on SQLite and PostgreSQL metadata, plus a planted failure in step 4 that
  must end in a restored, running old set.
- **`deploy/e2e/run.sh`** gains the BI module: Dex sign-in, then a framed dashboard, with no second sign-in.

## 7. Risks and open questions

1. **Trust by header.** Everything depends on Superset being reachable only through the proxy. `doctor` checks it,
   the compose and Helm files never publish Superset's port, and Superset's security manager also refuses requests
   that do not come from the proxy's address. A shared secret header from the proxy is a second line; whether it is
   needed is to be decided in P7.14's review.
2. **Superset's websockets.** If async queries with websockets are turned on, the proxy must pass upgrades. The first
   set keeps Superset's default (polling), and `doctor` warns if the setting is on.
3. **Webviews.** Untested on all three engines (§2). The fallback stays the plan's: Superset in a second window of
   the same app, same origin, same session.
4. **One set, many repositories.** The set pins versions from five repositories. Publishing a set is a release step
   of its own, with the end-to-end run as its gate.

## 8. Not in this RFC

What runs inside Superset (Ask, the extension, dataset sync, the MCP service) is RFC 0319. ekos-govern's policy model
and compiler are RFC 0318 and P6.17–P6.18.

## 9. Log

### 9.1 P7.13, 2026-12-24 (modules in the menu; EKOS d81c9c86, ekos-lakehouse 10f68d5, its devlog_85)

- **Discovery without a manifest yet.** §4.1 names two sources, the set's manifest and each module's health check.
  The manifest is P7.18, so this slice builds the health half:
  - an extension page now declares `module` (one of `sources`, `capture`, `lakehouse`, `flow`, `govern`, `bi`)
    and `health`, a read command printing `{"ok", "reason"}`, held to a panel's rule on both sides;
  - `GET /api/workspaces/<id>/modules` runs each page's check in the workspace and keeps the answer a minute;
  - the sidebar groups extension pages by module in menu order, and leaves out a page whose check said no;
  - until the checks answer, a page with a check stays hidden, so a module that is not installed never appears
    and disappears.
- **Capture.** ekos-lakehouse's page shows each source's latest progress (lag, stored position, events), the
  tables streamed, the last preflight and its DBA script. `lakehouse cdc preflight` now keeps that result. Its
  check `lakehouse cdc health` is ok only when ekos-cdc is configured, installed and has a table to stream. Start
  and stop are not on the page: they belong to ekos-flow (§4.1), which has no such control yet.
- **Live:**
  - on Dolibarr, the menu had a Capture group, and its page showed `dolibarr_db` 6 ms behind the source at its
    last progress (2026-12-18; the stack was not running) and its 431 streamed tables;
  - on `idemsales`, which has a lakehouse and no ekos-cdc, there was no Capture group;
  - the lakehouse pages moved from "Extensions" to Lakehouse and BI.
  The exit (a set without ekos-cdc shows no Capture; with it, lag is shown) is met.
- **Not yet:**
  - **Flow** has no console page to mount: Phase 5 built the graph and its checks, not a page.
  - **Govern's** pages are the console's own (Catalog) and stay under Explore.
  - **Discovery from the manifest** comes with P7.18.

### 9.2 P7.14, 2026-12-24 (the /bi/ proxy and one sign-in; ekos-superset aa07c8d)

- **The console's route** `web/api/app/routes/bi.py`, mounted at `/bi` outside `/api`, for a signed-in person
  only (`user` or `local`; any token gets 403):
  - it strips every incoming `X-EKOS-*` header and sets `X-EKOS-User` (the console subject), `X-EKOS-Groups` (the
    role-claim values, plus `ekos:owner` for a platform owner) and `X-EKOS-Proxy`;
  - it forwards no `Authorization` header and no console cookie;
  - it passes back only `ekos_bi_*` cookies, so Superset can never overwrite the console's `session`;
  - it rewrites redirects to Superset's internal address into paths on the console's origin;
  - settings `bi_url` and `bi_proxy_secret`, a keychain secret.
- **§7's question 1, decided: the shared secret is used.** Superset's `ekos_superset.remote_user.EkosProxyUser`
  trusts the identity headers only with `X-EKOS-Proxy` equal to `EKOS_BI_PROXY_SECRET`. Without a configured
  secret it trusts nothing. Network isolation stays the first line.
- **A Superset session follows its person.** `ekos_bi_owner` is an HMAC of the subject under the console's
  session secret. When another person signs in to the console in the same browser, the previous Superset
  session is neither forwarded nor kept, so Superset signs the new person in.
- **Superset's side** (`ekos_superset.security.EkosSecurityManager`, set as `CUSTOM_SECURITY_MANAGER`):
  - it maps groups to roles through Flask-AppBuilder's own `AUTH_ROLES_MAPPING` at sign-in;
  - it turns off Superset's own login and registration pages. Superset registers its login page in place of
    Flask-AppBuilder's, and that page never reads `REMOTE_USER`: a person was sent to it and never signed in.
- **Found live: Superset 6.1 needs `RECAPTCHA_PUBLIC_KEY`** in config as soon as `AUTH_USER_REGISTRATION` is on.
  Without it, every page answers 500 (`KeyError`). The documented configuration sets it to `""`.
- **Live (Dolibarr, Superset 6.1.0 under `SUPERSET_APP_ROOT=/bi`, a console in local mode):**
  - one sign-in, with a one-time code, reached the dashboard framed in a console page: its health header and
    three charts, and no Superset sign-in;
  - the console's owner was mapped to Admin through `ekos:owner`;
  - the browser held `session` (path `/`) beside `ekos_bi_session` and `ekos_bi_owner` (path `/bi`);
  - after signing out of the console, `/bi/` and `/bi/api/…` answered 401;
  - a request straight to Superset with `X-EKOS-User` and no secret was sent back to `/bi/` without a session;
  - the lakehouse's REST automations (`dashboards sync`, `dashboards datasets`) still worked through
    `superset-url = …/bi`.
  The exit is met.
- **Upstream (Superset 6.1), seen, not changed:** under an app root the logo is requested at `/bi/bi/static/…`
  (`APP_ICON` prefixed twice). Filing it is the owner's call.
- **Not yet:** the BI page in the shell and deep links (P7.16); `ekos studio doctor`'s check that Superset is
  unreachable from outside (P7.18); the end-to-end run with Dex (§6).

### 9.3 P7.15, 2026-12-24 (policies to Superset; with RFC 0318's P6.17/P6.18 slice, §10.1 there)

- **One enforcement point.** Superset does not filter rows or mask columns itself. It reads the SQL endpoint as
  the signed-in person's role (`ekos_superset.endpoint.endpoint_user` as `DB_CONNECTION_MUTATOR`: the first mapped
  Superset role the person holds picks the endpoint user, else the configured default), and the endpoint applies the
  compiled policies for every client alike.
- **Roles.** `lakehouse dashboards access` keeps `ekos:<group>` roles: `database_access` on the endpoint connection
  and `datasource_access` on the datasets the group's grants reach. A permission changed in Superset's screens is
  drift, put back at the next run. An `ekos:` role no grant names is emptied.
- **Live (a scratch copy of the native Dolibarr estate; Lakekeeper and RustFS; the Dolibarr Superset in proxy mode;
  test persons only):**
  - at the endpoint, `doli_dolibarr.llx_societe`: no grant gave email and phone `null` over 277 rows; the
    analysts' grant gave 161 customers with email hashed and phone partial; the stewards' gave email in clear;
  - in Superset, `/api/v1/chart/data` on a dataset of the endpoint connection gave `test-analyst` the hash and 161
    rows, and `test-steward` the clear address and 277 rows;
  - drift: a dataset permission removed by hand was put back.
  The exit (a classified column is masked for a restricted reader in Superset and at the SQL endpoint) is met. The
  test objects were removed.
- **Mapping console groups to these roles** is the deployment's `AUTH_ROLES_MAPPING` (`"analysts": ["Gamma",
  "ekos:analysts"]`), so the console's group claim reaches the role.

### 9.4 P7.16, 2026-12-24 (framing, embedded dashboards, deep links; EKOS a0765ddb, 7774b482; ekos-lakehouse e1a037b, 2ac3e7a)

- **The BI page** (`/w/<id>/bi`, menu item "Superset" at the head of the BI group, shown when `/api/bi/status` says this
  caller may open BI) frames `?path=`. Only a plain path under `/bi/` is framed: no other origin, `..`, `//` or
  whitespace.
- **Deep links, mart → dashboard:** the marts page's panel "Dashboards on this mart" (`lakehouse marts dashboards`)
  links each dashboard into the BI page. An extension column may link only to a path inside its workspace
  (`Column::link`; the console prefixes `/w/<id>` and refuses anything else).
- **Deep links, dashboard → mart:** with `console-pages-url`, the health header gives "in EKOS: <mart>, …" for each
  gold mart the dashboard's charts read.
- **Found live: framed Superset does not follow a link out of its frame.** The page shares the console's origin. Once
  the frame loads, the BI page catches a plain click on a same-origin `/w/…` link and opens that page in the console.
- **A product page** lists the dashboards that read its tables (`ekos_govern::lineage::dashboards_reading`, over
  P7.10's edges) and embeds the first with `?standalone=1`, the same way.
- **Live (Dolibarr):**
  - from the mart page to dashboard 2, framed with no second sign-in;
  - from its header's `sales_by_product_month` link back to the mart page, in the console's own window;
  - the product page embeds the dashboard.
  The exit is met.
- **Found live: the panel passed the console's 20-second limit.** `ekos_read::govern::load` rebuilds the catalog on
  every call, 13 s on 83,210 objects. The lakehouse commands now read the cached catalog (0.9 s). The first read after
  an `INDEX_VERSION` change still rebuilds it once.

### 9.5 P7.17, 2026-12-24 (search across modules; EKOS a44ac9a4)

- **The palette** adds two groups:
  - Catalog: the govern search, without columns, covering source tables, every layer, marts, products and terms,
    each to its catalog page;
  - Charts: `type=chart`, each opening in the BI page, or on its catalog page without BI.
- **A chart's search text** now holds the names it reads (P7.10's `dataset` and `reads`), so a table's name finds its
  charts. `INDEX_VERSION` is 20.
- **Live (Dolibarr):** `sales_by_product_month` found:
  - in Catalog, the gold table (layer `source`), the product, the mart and the `gold__` model;
  - in Charts, "Sales Per Month" first, which opened `/bi/explore/?slice_id=1` framed.
  The exit is met. The other two charts follow on shared words (`by`, `month`): ranking, not filtering.

### 9.6 P7.18, 2026-12-24 (the set and `ekos studio init | up | status | doctor`; EKOS 516a725d; ekos-lakehouse 760dea0)

- **The set** is `crates/cli/studio/studio-set.toml`, compiled into the binary: `2026.12-rc1`, a candidate.
  - Superset is pinned by its repo digest (`ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.32@sha256:5320b8…`).
  - The binaries and PostgreSQL are not pinned yet, so the set cannot be published, and `check_set` refuses a
    published set with an unpinned component.
  - Modules: ekos provides sources and govern, ekos-lakehouse lakehouse and flow, ekos-cdc capture, superset bi.
- **The install** is `<home>/control/studio/`: `studio.toml`, a copy of the set followed, `superset_config.py` (written
  once; the person's to edit) and `secrets/`.
  - One file per variable (directory 0700, files 0600), as RFC 0232's `EKOS_SECRETS_DIR`.
  - The console's launcher reads the `EKOS_CONSOLE_*` ones at every start. Superset gets its own through the child's
    environment (`docker run -e NAME`), never on a command line.
  - Nothing goes to the keychain: `up` must work for a service account and in tests.
- **`init`** is answers → a pure plan → files, as `setup`. A laptop's console gets `mode = "local"`. A server keeps the
  sign-in `ekos setup` configured; init refuses a server that has none.
  - Targets `laptop` and `server` install on this machine: the console as a process, Superset as a loopback container.
  - `kubernetes` and `azure` are refused as not built (P7.19, P7.22). The compose file for `server` is P7.19.
- **`up`** starts what is not running. A new Superset container is migrated and initialised once (`superset db
  upgrade`, `superset init`). Then `up` waits for every module.
- **`status`** gives per module: component, version, health, and why not.
  - "Served" means the running binary has the module's pages. Whether a module is configured stays per project:
    the console's page health checks (§4.1).
- **`doctor`** checks:
  - the set's integrity, the binary checksum and image digest against the set;
  - ports, memory and disk;
  - secret permissions and the console's `bi_url`;
  - Superset not reachable on the machine's outward address: §4.2's trust rests on it. It is checked only while
    Superset answers, and "not checked" is a warning, never a pass;
  - Superset's cookie name and path.
- **Classes, a change to §4.5:**
  - `init` and `up` are `local`, not admin: a console page that rewrites or starts the install it runs in has no
    sensible meaning;
  - `status` and `doctor` are `read`.
- **The Flow module had no page** (Phase 5 built none). ekos-lakehouse adds `lakehouse graph show | runs | health` and
  a Flow page: the graph, assets by kind, ekos-flow's runs, and the pipeline's steps.
- **Live:** on a fresh home with the lakehouse binary, `studio init` → `doctor` → `up` (35 s, with Superset created,
  migrated and initialised) gave all six modules healthy:
  - bi, capture, flow, govern, lakehouse, sources;
  - `doctor` passed with warnings only (a candidate set, unpinned binaries);
  - one console sign-in reached Superset as the signed-in person;
  - a forged `X-EKOS-User` sent straight to Superset was refused (401).
  The exit, "a fresh server from init to every module healthy", is met on one machine. A separate server is P7.19's
  compose file.

### 9.7 P7.19, 2026-12-24 (compose and Helm from the set; EKOS 55bded65)

- **Generated from the set alone,** never from the home: `studio_deploy::compose` and `helm_values`.
  - `deploy/studio/` holds exactly what `init` writes for the built-in set; a test keeps them equal.
  - CI's deploy job renders the chart with `values-studio.yaml` and runs `docker compose config` on the compose file.
- **One PostgreSQL, a schema per store that can use it:** `superset` (Superset's metadata, by `search_path`) and
  `flow` (ekos-flow's state).
  - The flow URL holds the database password, so it is a secret of its own, derived at `init`.
  - **Not as §4.7 assumed:** the console's own database stays SQLite in the home, because `models.py` is SQLite only.
    Moving it is a change to the console, not to packaging.
- **Secrets are files.** Compose mounts `./secrets/*`; the chart reads one Secret (`kubectl create secret generic
  ekos-studio --from-file=…/secrets/`).
  - Superset's configuration reads a secret from the environment, else from a file.
  - The console image reads them through `EKOS_SECRETS_DIR`.
  - On Kubernetes the console gets only its two keys (`secretKeyRef`), never Superset's.
- **Nothing but the console is reachable:**
  - compose publishes only the console, on loopback;
  - the chart's Studio Services are ClusterIP;
  - Studio pods carry their own `app.kubernetes.io/name`, so the console's Service never selects them (it did in the
    first draft).
- **A server serves the modules its images do** (sources, govern, bi). The lakehouse's pages need a lakehouse image,
  which no set publishes yet. `init` refuses those modules on a server, with the reason.
- **The set:**
  - a component may be a binary and an image;
  - images are pinned by index digest: Superset, and PostgreSQL 16;
  - the console is the coming 1.9.0 (1.8.3 predates `/bi/`), unpinned until released.
- **Live:**
  - `init --target server` → `up` (`docker compose up -d --wait`) took 58 s, with the console image built from this
    checkout;
  - bi, govern and sources were healthy, and Superset's 53 tables are in schema `superset` (no SQLite file);
  - schema `flow` exists, and the console has the proxy secret from its secrets directory;
  - only the console listens on the host, and an anonymous `/bi/` is 401 at the console;
  - `doctor` passed: four private secrets, only the console published.

### 9.8 P7.20, 2026-12-24 (backup, restore, upgrade; EKOS 949ddec1)

- **A backup is `<home>/backups/studio-<time>/`, private,** with five parts:
  - RFC 0183's home backup;
  - `install/`: `console.toml` and `control/studio` with its secrets. RFC 0183's archive leaves both out of
    `control/`, and its restore moves the whole `control/` to `trash/`;
  - Superset's metadata: SQLite's online backup on a laptop, `pg_dump --clean` on a server;
  - the stores ekos-flow and the catalog keep in the home, which are inside the home backup;
  - a manifest of SHA-256s. A changed or extra file refuses the restore.
- **Restore** stops writers, restores the home, puts the install back (what was there goes to `trash/`), puts
  Superset's metadata back, then runs `up`.
- **Upgrade** follows §4.6 as written:
  1. the target set must list the current one;
  2. no backup means no change;
  3. writers stop, the console after its runs;
  4. the stores migrate in the set's order: console and flow when opened, the catalog index by its version,
     Superset recreated on the new image with `db upgrade` and `init`;
  5. start, then the smoke test: every module healthy;
  6. any failure restores and starts the old set. `--rehearse-rollback` is the rollback run on purpose.
- **Classes:** `backup`, `restore` and `upgrade` are `local`, as `init` and `up` (§9.6).
- **Live, on a laptop:** `ekos-superset:6.1.0-ekos.31` stood in as set `2026.12-rc0`, upgraded to `rc1` on `ekos.32`,
  with a person signed in so Superset's metadata held a user.
  - The upgrade took 30 s, and the user was kept.
  - `restore` of the pre-upgrade backup gave rc0 on `ekos.31` again.
  - `upgrade --rehearse-rollback` rolled back to rc0 on `ekos.31`: healthy, user kept.
  The exit's "one rollback on purpose" is met. "Each of the previous two sets" is met by the tests only:
  this is the first set, and `ekos.30` predates the proxy sign-in, so it cannot be a Studio set.
- **Found on the way:** a binary built before the `install/` copy restored a home without its install. `cargo test`
  does not rebuild `target/debug/ekos`, so a live check needs `cargo build` first.

### 9.9 P7.21, 2026-12-24 (the desktop app; EKOS 313a54d6)

- **Superset on a laptop:**
  - `ekos studio down` stops the console only when no run is in progress, then Superset;
  - `up` no longer fails when Superset cannot start: the console starts, and the bi row says Superset does not
    answer. That is §4.7's laptop without a container runtime.
- **The EKOS.DEV app** (`desktop/src-tauri/src/ekos.rs`) starts a Studio install with `ekos studio up` and stops it
  with `ekos studio down`. A home that is not a Studio install keeps `ekos console …`. **Not yet built or committed:**
  the app needs WebKitGTK's development packages, which this machine lacks, and building it in a container was not
  done.
- **The exit, WebKitGTK:** the framed dashboard in WebKitGTK 2.52.6, the engine the app embeds on Linux, driven
  offscreen through its own API. One console sign-in, then `/w/<id>/bi` framing dashboard 2 with its charts and no
  login prompt. WebView2 (Windows) and WKWebView (macOS) need those machines.

### 9.10 P7.22, 2026-12-24 (the Azure offer; EKOS 3ecb2c44)

- **The module:** `deploy/terraform/modules/azure` gains `studio`, validated as `compute = "kubernetes"` only.
  - The chart gets the `studio` part of the set's generated `values-studio.yaml`.
  - Four secrets are generated by the module (in Terraform state, as its other secrets).
  - The console image stays the module's own.
- **The chart:** `studio.secrets` creates the Studio Secret when a deployer supplies them.
- **Tests:** mocked-provider plan tests cover Studio on AKS, and Studio refused on a VM.
- **Not built:** the Studio set on Container Apps and on a VM.
- **Files only.** Nothing was deployed, and no Marketplace listing changed: both need the owner.

### 9.11 P7.23–24, 2026-12-24 (proof and release: what is done, what waits)

- **Footprint (§4.8),** measured on a laptop (native profile, idle):
  - cold start 36 s, warm start 7.8 s;
  - console 141 MiB, Superset 235 MiB;
  - Superset image 922 MiB, lakehouse binary 157 MiB.

  Recorded in `docs/studio.md`. Not measured: memory during a pipeline run, the Trino profile, macOS and Windows.
- **Documentation:** `docs/studio.md`, the operator's guide; `docs/deployment.md`; `docs/REFERENCE.md`.
- **Waiting for the owner:**
  - the plan's section-7 run from the published installer, on three targets (needs a release, and Windows and macOS
    machines);
  - publishing EKOS 1.9.0 and pinning the set's binaries;
  - the final demo video. Its files are made here when asked; posting is the owner's.
- **Also:** `ekos console start`'s messages now go through `start_reporting`, so `ekos studio up --json` prints one
  JSON document. Found while measuring.

### 9.12 After the 1.9.0 release, 2026-12-25 (pinning the set: what is done, what waits)

- **EKOS 1.9.0 is published** (GitHub release, `ekos` and `ekos-bin` on PyPI, image `ghcr.io/alexeyban/ekos:1.9.0`,
  index digest `sha256:1e40980c6a4b5df12f4207c279c6bcc9dac69a16223e5ea124ed82954b114f05`).
- **Built:** `sha256_targets` and `host_target` (§4.4.1), `scripts/studio-set-checksums.sh`. Run on 1.9.0 it gives
  six checksums for `ekos`; on ekos-lakehouse 0.2.0, one (musl — its glibc build ships only as a full package).
- **The set cannot be published yet.** Three things are missing:
  - ekos-cdc has no release, so `capture` has nothing to pin;
  - ekos-lakehouse 0.2.0 predates the Studio pages (Flow, marts ↔ dashboards); the set needs its next release;
  - the release that reads `sha256_targets` (1.9.0 does not).
- **PostgreSQL was already pinned** in §9.7; the open item named it by mistake.
- **Found on the way:** `SHA256SUMS` in 1.8.3 and 1.9.0 has CR LF on the two lines the Windows jobs wrote, so
  `sha256sum -c` cannot find those files. `release.yml` now strips the CR; the published files are unchanged.
