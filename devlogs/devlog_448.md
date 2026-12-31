# Devlog 448 — v1.10.0: typed secrets, source text by reference, loss as a number

**Date:** 2026-12-31
**PRs:** the v1.10.0 pull request
**Branch:** release-1.10.0 → main

---

## Summary

A pilot that asked how well EKOS understands source code (typst, with a task and tests from ProgramBench) showed that
a symbol's evidence stops at 40 lines and nothing says so. RFC 0329 makes that a rule: what was observed can be read
back, or the answer says it cannot. The owner decided that the ledger holds a reference and not a copy of the source.
Checking the result file by file found two redaction faults: a quoted secret behind a type was stored as written, in
every release since 1.0.0, and a redacted type annotation made whole files unparsable.

---

## The pilot

30 questions sampled from the task's tests (predict the output or the error message), Claude Haiku as sub-agents, two
runs each:

| The model sees | Right of 30 |
|---|---|
| documentation | 19, 23 |
| + the ledger without raw fragments | 20, 22 |
| + the whole ledger, as text | 27, 28 |
| + EKOS over MCP | 28, 26 |
| + the source | 28, 26 |

What the ledger adds here comes from the raw fragments, not from the recovered structure. One well-known program and
30 questions: a reason to look, not a result to publish. It is not a ProgramBench score: there an agent never sees the source.

---

## RFC 0329 — source text by reference

### What was built

| Piece | Where |
|---|---|
| the reader: file, moved span, git at the compiled commit, else a reason | `ekos-common::source_ref` |
| `source_sha256` on symbols, `content_sha256` on `File` | `recovery::source_evidence::attach`, `build.rs` |
| `ekos_source`, `Knowledge.source()` | `ekos-read::source` |
| `source_cut` in `ekos_state` | `ekos-read::tools` |
| `ekos coverage --loss [--fail-on-loss]` | `cli/src/loss.rs` |

### What was measured

typst (`tests/` left out): 6,241 symbols and 564 files read back, every symbol line equal to the source, about 3 ms a
symbol. Before: 23.4% of the lines inside symbols were cut (576 of 6,140 symbols). EKOS itself: 2,247 files and 1,436
cut texts, all readable, 48 s.

### Decisions

- **No full copy by default** (the owner). A first version kept whole fragments; it was replaced.
- **Text only when the hash matches.** No option returns today's text for changed code: it would be read as what the
  ledger describes, and with two sources of one path it could come from a source the reader may not see.
- `path` finds a `File` object and is never opened as given.

---

## Redaction (RFC 0043)

- **Missed:** `API_KEY: &str = "…"`, `password: str = "…"`. The value pattern took the type and stopped. Confirmed on
  the build before the fix: both literals were in its RDF export. The pattern is the same in v1.0.0.
- **By mistake:** `pub const accesskey: HtmlAttr = …` in typst's `attr.rs`: the type became `[REDACTED:…]`, the file
  did not parse (RUST003), all its symbols were gone. 75 of 21,241 Rust files (EKOS, typst, a crates registry); now 0.
- A declaration is left alone only where the grammar rules a literal out, never inside a string or a comment. Every
  other unquoted value is still redacted, with a placeholder that is a name.

---

## Not merged

Search over cited fragments finds the function behind an error message in 130 of 132 cases (38 before) with no query
worse. The same 30 questions over MCP went from 27.0 to 23.4 right on average (five runs each, interval −29 to +1
points). No cause found. It stays on a branch until a larger run.

---

## Knowledge Captured

- **A parse failure can be redaction's fault.** The log says "unexpected token"; the file on disk is fine.
- **Write the test for what must still be caught, not only for what must pass.** The typed-secret leak was found by a
  list of real secrets written to guard a *narrowing* of the rule.
- **`ekos ask` never reads source text.** RFC 0140 §3 reads it from an artifact store that no CLI command passes in.
- **Index size jumps at a segment seal.** 9.9 → 23.0 MB was a second index run after 16.4 MB of facts, not new data.
- **An analyzer on the default pass version `v1` replays old output.** The Java one was; the guard test covers it now.
- **SonarCloud's `secrets:S2068` reads test fixtures.** Passwords invented for the filter's tests turned the gate red
  (security rating C). Test code is now excluded from the analysis, and those tests are a file of their own
  (`redaction/tests.rs`): a module inside a source file cannot be excluded by path. The scan runs only on `main`, so
  a pull request does not show this.
- **A newer clippy than the pinned 1.98 fails on untouched files** (`needless_range_loop` in `schema_history.rs`).

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/common/src/{source_ref,redaction}.rs` | the reader; the typed-secret pattern, declarations, placeholders |
| `ekos/crates/read/src/{source,tools}.rs`, `cli/src/commands/mcp.rs`, `python/*`, `web/api/app/mcp_policy.py` | `ekos_source`, `source_cut` |
| `ekos/crates/cli/src/loss.rs`, `commands/coverage.rs`, `app.rs` | the loss report |
| `ekos/crates/recovery/src/*_analyzer.rs`, `source_evidence.rs` | span hashes, pass versions |
| `ekos/docs/rfcs/0329-no-silent-loss.md` | the RFC |
| `sonar-project.properties`, `ekos/crates/common/src/{redaction,source_ref}/tests.rs` | test code left out of SonarCloud |
| `CHANGELOG.md`, `SECURITY.md`, `TODO.md`, `CLAUDE.md`, `docs/*` | the release's notes |
| version files, four `Cargo.lock` | 1.10.0 |
