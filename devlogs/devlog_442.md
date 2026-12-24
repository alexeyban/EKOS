# Devlog 442 — Studio on the desktop, on Azure, and measured (RFC 0320 P7.21–P7.24)

**Date:** 2026-12-24
**PRs:** none (pushed to main): 313a54d6, 3ecb2c44, and this commit
**Branch:** main

---

## Summary

`ekos studio down` exists now, and `up` starts Studio without BI where there is no container runtime. The framed
dashboard renders in WebKitGTK, the engine the desktop app embeds on Linux. The Azure module installs the Studio set
on AKS. A laptop install is measured, and `docs/studio.md` is its operator's guide. What waits:

- the desktop app's change, which this machine cannot build;
- the installer run on three targets, and the release (the owner's);
- the demo video.

---

## P7.21 — desktop and Superset on a laptop
- `studio down`: `console::stop_console(Ask)`, then `docker stop` (laptop) or `compose stop` (server).
- `up`: a failure to start Superset is reported on stderr, and the console still starts.
- WebKitGTK check: PyGObject with `WebKit2 4.1` in a `Gtk.OffscreenWindow`. It signs in with a one-time code, opens
  `/w/doli/bi?path=/bi/superset/dashboard/2/`, and reads the frame's `contentDocument` (same origin). The charts were
  there, with no login prompt.
- `desktop/src-tauri/src/ekos.rs`: `is_studio`, `start` through `studio up`, `stop_if_idle` through `studio down`.
  It is not committed: the app needs `libwebkit2gtk-4.1-dev` and `libsoup-3.0-dev`, missing here, and building it in
  a container was not done.

## P7.22 — the Azure module
- `studio` variable, validated against `compute`. `random_password.studio` (3) plus a derived `EKOS_FLOW_STATE`.
  The chart's `studio-secret.yaml` makes the Secret from `studio.secrets`.
- `terraform test`: 18 pass, the two new ones among them.

## P7.24 — footprint and guide
| What | Measured |
| --- | --- |
| cold start | 36 s |
| warm start | 7.8 s |
| console idle RSS | 141 MiB |
| Superset idle | 235 MiB |
| Superset image | 922 MiB |
| lakehouse binary | 157 MiB |

- `docs/studio.md` covers the set, one machine, compose, Helm, Azure, backup, restore and upgrade, and why Superset
  is safe behind the console.
- `console::start_reporting`: `ekos studio up --json` printed the console's start messages before its JSON. They now
  go to stderr under `studio`.

---

## Knowledge Captured
- WebKitGTK can be driven headless from Python (`gi` `WebKit2 4.1` + `Gtk.OffscreenWindow`). `get_snapshot` gives a
  PNG, and `evaluate_javascript` can read a same-origin frame. That is a check of the desktop app's engine without
  building the app.
- A Superset container at idle used 235 MiB here, well under its 2 GiB limit. The limit is for queries and the
  first `superset init`.
- The Azure module reads the generated `deploy/studio/values-studio.yaml` with `yamldecode(file(...))`. The set reaches
  Terraform only through that golden file, which a cargo test keeps equal to the generator.

---

## Files Changed
| File | Change summary |
| --- | --- |
| `ekos/crates/cli/src/commands/{studio,studio_upgrade,console,catalogue}.rs`, `app.rs` | `down`, no-BI start, `start_reporting` |
| `deploy/helm/ekos/{values.yaml,templates/studio-secret.yaml}`, `deploy/terraform/modules/azure/*` | Azure Studio |
| `docs/studio.md` (new), `docs/deployment.md`, `docs/REFERENCE.md`, self-documentation | guide and reference |
| RFC 0320 §9.9–9.11, `TODO.md`, `CLAUDE.md` | records |
