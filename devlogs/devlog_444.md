# Devlog 444 — EKOS 1.9.0 released; the Studio set gets a checksum per target

**Date:** 2026-12-25
**PRs:** none (pushed to `main`)
**Branch:** main

---

## Summary

EKOS 1.9.0 is out: the GitHub release, `ekos` and `ekos-bin` on PyPI, and the image on ghcr. Two things stood in
the way, neither in the code: PyPI had no pending publisher for `ekos-bin`, and GitHub dropped the macOS installer
job twice for lack of a runner. Pinning the Studio set's binaries, the step the release unblocked, turned out not to
be possible with the set as designed, so RFC 0320 got an amendment (§4.4.1) and the mechanism was built. The set
itself still cannot be published.

---

## The release

### Problem / motivation

The tag's two workflows both ended red.

### What happened

| Step | What failed | Fix |
|---|---|---|
| `Publish ekos-bin to PyPI` | `400 Non-user identities cannot create new projects` | The owner registered a pending trusted publisher for `ekos-bin` (repository `alexeyban/EKOS`, workflow `wheels.yml`, environment `pypi`); the job was re-run with `gh run rerun <id> --failed` |
| `macOS installer (pkg)` | cancelled after 15 minutes in the queue, twice: "The job was not acquired by Runner of type hosted even after multiple attempts" | re-run until a `macos-15` runner took it (third attempt) |

`Publish release` and the install checks depend on the installer job, so the release appeared only after it.

---

## Pinning the set (RFC 0320 §4.4.1, §9.12)

### Problem / motivation

`studio-set.toml` had one `sha256` per binary component. EKOS is built for six targets, and the set is compiled
into the binary it would pin.

### What was built

| Part | What |
|---|---|
| `Component::sha256_targets` | a table from release target to checksum, beside `sha256`; `checksum_for(target)`; `check_set` refuses a target that is not a release target and a checksum that is not 64 hex digits |
| `studio::host_target` | the release target of the running build, from `ARCH`, `OS` and `target_env`; empty for any other build |
| `ekos studio doctor` | compares the running program with its own target's entry |
| `scripts/studio-set-checksums.sh` | checks each plain archive of a release against `SHA256SUMS`, opens it and prints the table |
| `release.yml` | `SHA256SUMS` without CR |

### Decisions

- **The built-in set never pins its own `ekos` component.** A program cannot hold its own checksum, and the image
  holds the program. Pinning the previous release's digest was the alternative; it was refused because a version
  bump that forgets to clear it makes compose pull the old image under the new tag, and no offline test can see
  that.
- **A published set is a file of the release** (`--set`), since the built-in one cannot be complete.
- **A table beside `sha256`, not a new meaning for it**, so a set written for one build still reads.

---

## Knowledge Captured

- **A pending trusted publisher is per project name.** `ekos` being published says nothing about `ekos-bin`; the
  first upload of a new project from a workflow needs its own pending publisher, registered by a person.
- **A re-run of failed jobs keeps the built artifacts.** Neither workflow rebuilt anything.
- **GitHub cancels a job no macOS runner takes within about 15 minutes**, with no steps and no log (the log URL
  answers 404). Other `macos-15` jobs of the same run had started. It is not a workflow fault: re-run it.
- **`doctor` hashes the program, `SHA256SUMS` lists archives.** The two are different numbers; a set must be filled
  from the opened archives.
- **`SHA256SUMS` carried CR LF on the Windows lines** (PowerShell's `Out-File`), in 1.8.3 and 1.9.0. `grep
  "  name$"` and `sha256sum -c` both miss those lines; the script found it by printing five targets of six with
  exit code 0. Check a list script's line count against the list.
- **The set is blocked on other repositories:** ekos-cdc has no release or tag; ekos-lakehouse 0.2.0 is 23 commits
  behind `main` and has no Studio pages; its glibc build ships only as a full package, so only musl has a plain
  archive to hash.
- **EKOS 1.9.0 refuses a set with `sha256_targets`** (`deny_unknown_fields`). The first published set needs the
  release after it.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/cli/src/commands/studio.rs` | `sha256_targets`, `checksum_for`, `RELEASE_TARGETS`, `host_target`, checks and two tests |
| `ekos/crates/cli/studio/studio-set.toml` | why `ekos` is never pinned in the built-in set |
| `scripts/studio-set-checksums.sh` | new |
| `.github/workflows/release.yml` | `SHA256SUMS` without CR |
| `ekos/docs/rfcs/0320-studio-shell-identity-install.md` | §4.4.1, §9.12 |
| `docs/studio.md`, `docs/REFERENCE.md`, `TODO.md`, `CLAUDE.md` | the set's pinning; open items |
