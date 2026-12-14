# Devlog 400 — RFC 0298 narration on a hosted model

**Date:** 2026-12-14
**PRs:** direct to main
**Branch:** main

---

## Summary
The maintainer asked for RFC 0298's `--narrate` on a hosted model. Claude Sonnet 5.5 (through
OpenCode Zen; the shell's `ANTHROPIC_API_KEY` was refused with 401 before any token was billed)
narrated the iDempiere pack's 40 "what it is" blocks for $0.08. The run found one bug: the claim
check gave a citation written after the full stop to the next sentence, and removed three
supported sentences.

---

## The run

### Set-up
A scratch EKOS home (`EKOS_HOME`) holding a copy of the project's `ekos.toml` with
`[llm] provider = "zen"`, `model = "claude-sonnet-5-5"`, `budget-usd = 2.0`; its `state` is a link
to the real project's state, so the ledger was read and the real `ekos.toml` never changed. The
earlier llama3 answers were moved out of `<state>/docs/narration` so every block was asked.
`docs generate --layout data-project --narrate --allow-metered`, output to a scratch directory.

### Result
| | llama3 (local, 2026-12-12) | Sonnet 5.5 (hosted) |
|---|---|---|
| blocks narrated | 39 of 40 | 40 of 40 |
| sentences removed by the claim check | 53 | 3, all false (bug below); 0 after the fix |
| cost | 0 | $0.081 (8,987 input, 6,313 output tokens) |
| time | — | 309 s for 40 calls |

Every kept sentence was read by hand against the page's facts: none states anything the facts
lack (the c_order mart's "last two years" is the mart's own description in the pipeline).

### What the narration does not do
Sonnet restates the facts in their own words — "Each business Partner must refer to: ad client,
ad org, c bp group." The facts name referenced tables by table name and carry the casing of
`one row is one <business name>`; narration cannot improve on that without breaking the claim
check, so the next improvement is in the fact texts (TODO). The template text for c_order is
still the better paragraph; the narrated one adds the three marts that read the table.

---

## Fix — a citation after the full stop

`narrate::sentences` ended a sentence at `.` followed by whitespace; `… the Package table. [F1]
Each row …` gave `[F1]` to the next sentence, and the first sentence "cited no fact". The comment
above the code already said a trailing citation belongs to its sentence — the code never did it.
Now `trailing_citation` takes whitespace plus one `[F1]` / `[F1, F2]` group after the stop into the
sentence (repeated). Test: `a_citation_after_the_full_stop_belongs_to_its_sentence`. Re-running
from the narration cache (0 model calls) applied the fixed check to the same answers: 0 removed.

---

## Knowledge Captured
- The narration cache keeps the model's raw answer, and the claim check runs on every
  generation: a checker fix is verified for free by re-running from the cache.
- `ANTHROPIC_API_KEY` in the maintainer's shell is not valid for the Anthropic API; metered runs
  go through `OPENCODE_API_KEY` (Zen serves the same Claude models, `provider = "zen"`).
- A model told to write `… [F1].` will still write `… . [F1]` sometimes; parse both.

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/src/narrate.rs` | `sentences` keeps a trailing citation; `trailing_citation`; test |
| `TODO.md` | hosted run ticked; fact-text follow-up |
