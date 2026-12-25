# Devlog 443 — the desktop app on Studio, and EKOS 1.9.0

**Date:** 2026-12-25
**PRs:** none (direct to main: 89ba9204, the v1.9.0 release commit)
**Branch:** main

---

## Summary

The desktop app now starts and stops EKOS Studio when the home has a Studio install. The change was
built and tested in a throwaway container, because the host has no WebKitGTK build packages. EKOS
1.9.0 is cut from main: 167 commits since v1.8.3, among them Phase 6's governance catalog and
Phase 7's EKOS Studio.

---

## Desktop app — Studio start and stop (RFC 0320 §4.7, P7.21)

### What was built
`desktop/src-tauri/src/ekos.rs`:
- `is_studio()` is true when `ekos studio status --json` succeeds.
- `start()` with Studio runs `ekos studio up --json --wait 180`, then checks that the console is
  running. Without Studio, it runs `console start` as before.
- `stop_if_idle()` with Studio runs `ekos studio down --json`, and its answer is read by
  `stopped_from`.

### Implementation details worth remembering
- The host lacks `libwebkit2gtk-4.1-dev` and `libsoup-3.0-dev`, so the app cannot compile there.
  It was built in `rust:latest` with those packages installed by apt inside the container, with
  `desktop/` mounted read-only. The sources were copied in with
  `tar --exclude=./target` (the host's `target/` is not usable in the container).
- Results: 15 tests pass and clippy reports nothing with `-D warnings`. The image has no
  `rustfmt`, so formatting was checked on the host.

---

## EKOS 1.9.0

- The version is 1.9.0 in the workspace, the desktop app and the four lock files. Only our own
  crates' versions changed in the locks (191 lines).
- The changelog groups the release: Studio, govern, sources and languages, documentation,
  text-to-SQL, ETL migration, fixes.
- A tag push runs `release.yml`, which builds every target, the packages and the image (ghcr.io),
  and `wheels.yml`, which publishes `ekos` and `ekos-bin` to PyPI (`PYPI_PUBLISH`,
  `PYPI_PUBLISH_BIN` are set).
- The `release` job needs the macOS package jobs. macOS runners took jobs again on 2026-12-25
  (CI's macOS job ran); when they don't, the release waits.

---

## Knowledge Captured

- A desktop build in a container must copy the sources in, not delete the copied `target/` with
  `rm -rf`: that command is one of the user's deny rules, and auto mode refuses the whole command.
- The Studio set (`studio-set.toml`) still says `published = false`. Pinning its binaries and image
  digest needs the release's checksums, so it comes after the release.

---

## Files Changed
| File | Change summary |
|---|---|
| `desktop/src-tauri/src/ekos.rs` | Studio start/stop |
| `ekos/Cargo.toml`, `desktop/src-tauri/{Cargo.toml,tauri.conf.json}`, four `Cargo.lock` | 1.9.0 |
| `CHANGELOG.md` | v1.9.0 section |
| `docs/REFERENCE.md` | download snippet v1.9.0 |
| `TODO.md`, `CLAUDE.md` | release entry, latest devlog |
