# Devlog 360 — every `ekos` command from Python: `ekos.Cli`, `ekos.Project`, `ekos-bin`

**Date:** 2026-11-29
**PRs:** none (direct to main)
**Branch:** main

---

## Summary

RFC 0269 phase 2. The Python package could only read a ledger; making one still needed a shell.
It now runs the `ekos` command itself: `ekos.Project.add(...)`, `.compile()`, `.open()` take a
directory of sources to a read answer with no shell, and `project.run(...)` / `ekos.Cli().run(...)`
reach every other command. Command lines are built from the binary's own catalogue
(`ekos commands --json`), so nothing in the package lists commands by hand. The binary is also
packaged as a second wheel, `ekos-bin`, built by the wheels workflow and not published yet.
`ekos.connect` (remote) was not asked for and is now phase 2b.

---

## Commands from Python

### Problem / motivation

"Add to the Python interface the same features as in the CLI: add project, compile project etc —
full functionality must work the same via Python." Phase 1 deliberately shipped the read half only.

### What was built

| Piece | What it is |
|---|---|
| `python/ekos/_cli.py` | `Cli` (find the binary, read the catalogue, `run` / `argv` / `start`), `build_argv`, `Command`, `Argument`, `Result`, `CommandError`, `BinaryNotFound` |
| `python/ekos/_project.py` | `Project` (`add`, `init`, `list`, `show`, `remove`, `compile` and the five stages, `status`, `doctor`, `coverage`, `freshness`, sources, `run`, `start`, `open`), `Stage`, `CompileRun` |
| `python/ekos/aio.py` | `AsyncCli`, `AsyncProject` (each call on a worker thread) |
| `python/bin/` | the `ekos-bin` distribution: maturin `bindings = "bin"` over `ekos/crates/cli` |
| `wheels.yml` | jobs `bin` (six targets, install-and-run check) and `publish-bin` (variable `PYPI_PUBLISH_BIN`) |
| `python/tests/test_cli.py` | 19 tests with no binary, 12 with it |
| `python/examples/compile_project.py` | add, compile, read; run by the test script |

### Implementation details worth remembering

- **The catalogue is the interface.** `ekos commands --json` (RFC 0186) already gives every
  command's path, class and arguments (id, `--long`, position, flag / value / path, repeatable,
  required, closed set of values). The console builds its run forms from it; the package builds
  command lines from it the same way: options as `--long=value`, positionals after `--`. 180
  commands are reachable and none is named in Python source except the ones `Project` wraps.
- **The parity test asks the binary.** For each catalogue command the test fills every argument
  with a placeholder, builds the argv and runs it with `--help` inserted before `--`. clap stops
  at `--help` with exit 0, but an option it does not know fails first. All 180 pass; three
  placeholders were rejected as "invalid value", which means the option was recognised (the test
  allows exactly that message).
- **A stage's numbers come from its run log.** `Project._stage` points `EKOS_RUN_LOG` at a
  temporary file; the last `run finished` line has `warnings`, the last `llm calls` line the
  model-call count. No output parsing.
- **Binary lookup order**: `bin=`, `EKOS_BIN`, the scripts directory of the running interpreter
  (where a `bindings = "bin"` wheel installs), `PATH`. The RFC outline had `ekos-bin` before
  `EKOS_BIN`; a variable someone set must win over an installed default.
- `~` is expanded only for arguments the catalogue marks as `path`: there is no shell to do it.
- `Project.list` is defined last in its class. After a method named `list`, `list[...]` in a
  later signature names the method for mypy.

### Decisions

- **A subprocess, not an in-process pipeline** (decided in the RFC): `main_with` owns the working
  directory, a global logger and a tokio runtime. The engine crate still must not depend on the
  CLI crate, and its no-write-path guard is untouched.
- **Human decisions need `review=True`.** RFC decision 6 excluded them from the package. The
  runner starts the same binary a shell does, so a refusal protects nothing a shell script could
  not do; an opt-in keeps a script from approving by accident while "everything the CLI does" is
  still true. The embedded engine has no path to a decision either way. This amends decision 6.
- **No `ekos[cli]` extra.** The first push had `cli = ["ekos-bin"]` in `python/pyproject.toml`.
  SonarCloud turned the gate red on it: S8565, a dependency with no lock file, counted as a
  vulnerability (security rating C on new code). A library has no lock file, so the extra went
  and the binary is `pip install ekos-bin`. `Cli` warns when the binary and the package differ in
  version, which is what a pin would have been for.
- **Typed methods return the command's JSON as dicts**, not new dataclasses: the `--json` shapes
  belong to the CLI and are versioned there (`schema_version`).

### Release

Version 1.7.0 (workspace, desktop app, four lockfiles, CHANGELOG). The tag publishes `ekos` and
`ekos-bin` together and runs the full release; `ekos-bin` has its own PyPI trusted publisher and
the repository variable `PYPI_PUBLISH_BIN`.

---

## Knowledge Captured

- `ekos mcp serve` over stdio exits at once when stdin is at end of file, so it cannot stand in
  for "a command that keeps running" in a timeout test; `--tcp 127.0.0.1:0` does.
- `gh run list --commit` wants the full 40-character hash; a short one returns nothing, silently.
- `subprocess.run(timeout=)` kills the child before raising; no server was left behind.
- **CI sets `RUST_BACKTRACE=1`, a developer's shell usually does not.** With it, `anyhow` prints
  a stack trace after the error. An exception message made from the *end* of stderr was then 2000
  characters of trace with the error cut off — the first push failed CI on exactly the test that
  checks the message. The trace is now cut from the message (`_cli.failure_text`);
  `CommandError.stderr` keeps everything. Run a subprocess test once with `RUST_BACKTRACE=1`.
- SonarCloud's S8565 fires on any `pyproject.toml` that declares a dependency (optional ones
  included) when no lock file sits beside it. `scripts/sonar-local.sh` now checks for it
  (`scripts/sonar-local/pylock.py`; the system Python has no `tomllib`, so it reads table headers
  and keys itself).
- `ekos-bin` must be published before the docs can recommend it, and PyPI needs a trusted publisher registered for that project name first (the name was free on
  2026-11-29).
- PyPI shows a new README only with a new version: 1.6.1's page still describes a read-only
  package until the next release.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0269-python-package.md` | "Phase 2 design: the commands"; decision 6 amended; phase 2 split into 2 and 2b |
| `python/ekos/_cli.py`, `_project.py` | new: the runner and `Project` |
| `python/ekos/aio.py`, `__init__.py` | async wrappers; exports |
| `python/tests/test_cli.py` | new |
| `python/examples/compile_project.py`, `examples/README.md` | new example |
| `python/bin/pyproject.toml`, `README.md` | the `ekos-bin` distribution |
| `.github/workflows/wheels.yml` | jobs `bin`, `publish-bin` |
| `scripts/python-package-test.sh` | exports `EKOS_BIN`; runs the new example in a scratch home |
| `docs/python.md`, `python/README.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html` | the commands half |
| `scripts/sonar-local.sh`, `scripts/sonar-local/pylock.py` | S8565 checked before a push |
| `CLAUDE.md`, `TODO.md` | crate-map row; phase 2 ticked, 2b and the PyPI registration open |
