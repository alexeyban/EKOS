# Devlog 368 — Prompt caching for text-to-SQL (RFC 0273); v1.8.2 and v1.8.3 released

**Date:** 2026-12-02
**PRs:** none (pushed to `main`; tags `v1.8.2`, `v1.8.3`)
**Branch:** main

---

## Summary

The person asked where the tokens go on the BIRD runs; their latest Sonnet 5.5 sample cost $1.13.
The usage logs answered it:
- every model call was the text-to-SQL step itself; EKOS's compilation, profiling and checks call
  no model;
- 73–83% of the cost is input tokens;
- no token was ever cached, because every call re-sends the whole schema.

RFC 0273 caches the schema part of the prompt and the conversation. The model reads the same
text. v1.8.2 (RFC 0272, MySQL) was released first.

---

## RFC 0273 — Prompt caching for text-to-SQL

### Problem / motivation

| Usage log | Calls | Input cost | Output cost | Cached |
|---|---|---|---|---|
| Sonnet 5.5, 300 dev questions (`output/dev-sonnet-300`) | 864 billed (+77 refused, HTTP 402, $0) | $12.11 | $2.43 | 0 |
| Haiku 5.5, 1,534 dev questions (`output/dev-full`) | 3,356 | $2.34 | $0.86 | 0 |
| Sonnet 5.5, 20 Mini-Dev PostgreSQL questions | 58 | $0.89 | $0.24 | 0 |

RFC 0197's `prompt-cache` caches the system prompt. The benchmark's system prompt is empty: the
schema is inside the first user message.

### What was built

| Component | What |
|---|---|
| `recovery/src/llm.rs` | `LlmRequest::cache_prefix: Option<usize>`; all 38 construction sites pass `None` except the agent |
| `recovery/src/anthropic.rs` | With `prompt-cache`: text blocks with a breakpoint at the end of the prefix in the first user turn, and at the end of the last message; an empty system prompt stays a string |
| `sqlgen/src/agent.rs` | `AgentConfig::cache_prefix`, passed on every call; `CallStat` cache read/write tokens |
| `evals/src/bench/bird.rs` | `cache_prefix(template, engine, schema, prompt)`; both answer paths pass it; cached tokens counted |
| `evals/src/bench/{mod,report}.rs` | `Prediction` cache tokens; `report::Price` with cache prices; "Prompt cache: …" line |
| `cli/src/commands/eval_bench.rs` | The price from `[llm.prices]` with cache prices (input price when absent) |
| Cells | `prompt-cache = true` in the Mini-Dev cells (EKOS suites, the package's Haiku/Sonnet/Opus cells); not in the BIRD-Test submission cells |

### Implementation details worth remembering

- **Checked offline before any paid call.** A 40-line stand-in for the Messages API on localhost
  recorded the bodies of two Mini-Dev PostgreSQL questions (four calls) and answered with made-up
  cache usage.
  - Each body had 2 breakpoints and an empty-string system.
  - The cached prefix was 7,253 characters, ending with the schema's join paths.
  - The two questions shared the prefix byte for byte.
  - A question's second call repeated its first turn exactly.
  - The report's cost, $0.0025, equals 400 × $2 + 80 × $10 + 4,357 × $0.10 + 200 × $2.50 per
    million.
- **`input_tokens` in reports is what the model processed** (uncached + read + written). Anthropic
  reports the three apart, and counting only the first would make "input tokens per question"
  fall for a reason that is not the prompt.
- **The value lookup is outside the prefix.** It is appended to the schema text but depends on the
  question. The prefix is measured on the schema before it is appended.

### Decisions

- **A field on the request, not a marker in the text.** A marker would change what the model
  reads, or need stripping in every provider. A byte length that the provider validates (must be
  inside the message and on a character boundary) changes nothing when it is wrong.
- **The submission cells are untouched.** `cells/k2.toml` / `k2-anthropic.toml` define the
  BIRD-Test method, and caching would change their configuration hash. The Mini-Dev cells turn it
  on, so their hashes change; the published 20-question Sonnet sample ran without it.
- **No reordering of questions.** The prefix already comes before the question in BIRD's template,
  and a run returns to each database within a few questions, inside the cache's 5 minutes.

---

## v1.8.2

Tag `v1.8.2` on df0c1fbc (RFC 0272), after CI, the audit and SonarCloud were green.
- Release published with 17 assets; the musl binary was checked against `SHA256SUMS`.
- `ekos` 1.8.2 is on PyPI.
- `ekos-bin` failed again: the project does not exist on PyPI, and trusted publishing cannot
  create one.
- In Docker, the image `ekos-bird-minidev` (1.8.2) ran `PREPARE_ONLY=1 … minidev-matrix 20`. It
  loaded MySQL fresh and prepared all three editions, with no model call.

v1.8.3 carries RFC 0273. Mini-Dev cells with `prompt-cache = true` need it: on 1.8.2 that setting
sends an empty system cache block, which the API refuses.

---

## Knowledge Captured

- **Polling GitHub with `gh run watch` from several scripts at once used up the 5,000-an-hour API
  limit.** One check after a delay costs one call; a watch costs one a few seconds.
- **Read the usage log before guessing at a bill.** `work/bench/<suite>/data/llm/llm-usage.jsonl`
  has one line per call, with input, output, cache tokens and cost.
- **A refused call costs nothing.** The 77 `ok: false` lines in the Sonnet-300 log are HTTP 402
  "Insufficient balance": 0 tokens, $0.
- **Anthropic refuses an empty text block**, so a cacheable system prompt must not be built from an
  empty string.
- **EKOS's built-in price table is OpenCode Zen's.** Its Sonnet 5.5 cache-read price ($0.20)
  differs from Anthropic's ($0.10). Cells on Anthropic's API state `[llm.prices]` with all four
  prices.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/docs/rfcs/0273-prompt-caching-for-text-to-sql.md` | The RFC |
| `ekos/crates/recovery/src/{llm,anthropic}.rs` | `cache_prefix`; breakpoints; tests |
| `ekos/crates/sqlgen/src/agent.rs` | Prefix on every call; cache tokens per call |
| `ekos/crates/evals/src/bench/{bird,mod,report,fixture}.rs`, `cli/src/commands/eval_bench.rs` | Prefix; cache tokens and prices |
| 38 `LlmRequest` sites across the workspace | `cache_prefix: None` |
| `evals/bench/bird-mini-dev-{pg,mysql}/configs/k2-sonnet.toml` | `prompt-cache = true` |
| `CHANGELOG.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | RFC 0273 |
