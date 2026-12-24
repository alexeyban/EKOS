# Devlog 441 — Studio on a server and a cluster, and moving an install: compose, Helm, backup, restore, upgrade (RFC 0320 P7.19–P7.20)

**Date:** 2026-12-24
**PRs:** none (pushed to main): 55bded65, 949ddec1
**Branch:** main

---

## Summary

The Studio set now generates a compose file and Helm values: the console, Superset and one PostgreSQL with a schema
per store. Secrets are files, and only the console is reachable. CI validates the generated files. An install can be
backed up, restored and upgraded; an upgrade follows RFC 0320 §4.6's order and rolls back on any failure. All of it
ran for real here: a compose server healthy in 58 s, and on a laptop an upgrade, a restore and a rollback on purpose
with Superset's metadata kept.

---

## P7.19 — compose and Helm from the set

### What was built
| Part | Does |
| --- | --- |
| `commands/studio_deploy.rs` | `compose(set)`, `helm_values(set)`, `flow_state_url`; golden test over `deploy/studio/` and the chart's `files/` |
| `crates/cli/studio/postgres-init.sql` | schemas `superset`, `flow` |
| `superset_config.py` | secrets from the environment or files; PostgreSQL with `search_path=superset` when `EKOS_STUDIO_POSTGRES` is set |
| `deploy/helm/ekos/templates/studio-{superset,postgres}.yaml`, `values.yaml` `studio.*`, `deployment.yaml` | Superset Deployment + ClusterIP + ConfigMap; PostgreSQL StatefulSet + ClusterIP + init ConfigMap; the console's `bi_url` and two Secret keys |
| `ci.yml` deploy job | renders with the Studio values, refuses an exposed Service, `docker compose config` |
| `studio.rs` | `init --target server|kubernetes`, `up` through compose, `status` from compose health, `doctor` remote checks |

### Implementation details worth remembering
- Under `set -e`, a pipeline negated with `!` never fails a step. CI uses `if grep …; then exit 1; fi`.
- The chart's `ekos.selector` is the console's Service selector. A pod that reuses it is served by the console's
  Service, so the Studio pods get their own `app.kubernetes.io/name`.
- Superset's start command in compose and Helm is `superset db upgrade && superset init && exec
  /usr/bin/run-server.sh`. The image does neither step by itself.
- `docker compose ps --format json` prints one object per line on current releases and an array on older ones;
  `compose_healthy` reads both.

## P7.20 — backup, restore, upgrade

### What was built
| Part | Does |
| --- | --- |
| `commands/studio_upgrade.rs` | `backup`, `check_backup`, `restore`, `may_upgrade`, `switched`, `upgrade` (the §4.6 steps); `StudioEffects::stop_console` |
| CLI `ekos studio backup | restore <dir> | upgrade [--to] [--rehearse-rollback]` | class `local` |

### Decisions
- RFC 0183's home backup leaves `console.toml` and `control/studio` out of `control/`. Its restore moves `control/`
  to `trash/` when the console database exists. So a Studio backup carries `install/` itself and puts it back after
  the home restore, moving whatever is there to `trash/`.
- Each store that migrates itself when opened (the console, ekos-flow) or is keyed by a version (the catalog index) is
  named as a step and left to do so. Superset is the one store `upgrade` migrates itself.

---

## Knowledge Captured
- `cargo test` rebuilds the test harness, not `target/debug/ekos`. A live check after editing needs `cargo build`.
  A stale binary restored a home without its install here.
- GitHub sometimes never starts a macOS job ("not acquired by Runner of type hosted"). `continue-on-error` does not
  help: the run is still marked failed.
- `ekos-superset:6.1.0-ekos.30` has no `EkosProxyUser`, so no earlier Studio set can use it. `6.1.0-ekos.31` is the
  first image that runs Studio's Superset configuration.
- The EKOS image `1.8.3` predates `/bi/`. A server set needs the next release's image.

---

## Files Changed
| File | Change summary |
| --- | --- |
| `ekos/crates/cli/src/commands/{studio,studio_deploy,studio_upgrade,catalogue,mod}.rs`, `app.rs` | the commands |
| `ekos/crates/cli/studio/*`, `deploy/studio/*`, `deploy/helm/ekos/*` | set, generated files, chart |
| `.github/workflows/ci.yml` | Studio deploy files validated |
| RFC 0320 §9.7–9.8, `TODO.md`, `docs/REFERENCE.md`, `docs/deployment.md`, self-documentation, `CLAUDE.md` | records |
