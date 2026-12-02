# RFC 0273 — Prompt caching for text-to-SQL

**Status:** Accepted (2026-12-02)
**Builds on:** RFC 0197 (`[llm] prompt-cache`, the system prompt as a cache block), RFC 0242
(the agent), RFC 0240/0241 (benchmark reports)

## 1. Problem

On BIRD, input tokens are most of the bill. The usage logs show it for every run:

| Run | Input share of cost | Cached input |
|---|---|---|
| Sonnet 5.5, 300 dev questions | 83% ($12.11 of $14.54) | 0 |
| Haiku 5.5, 1,534 dev questions | 73% ($2.34 of $3.20) | 0 |
| Sonnet 5.5, 20 Mini-Dev PostgreSQL questions | 79% ($0.89 of $1.13) | 0 |

Every call re-sends the whole compiled schema: 6,000–14,000 tokens. A question takes 2–3 calls,
and each later call re-sends the conversation.

RFC 0197's switch caches only the system prompt. The benchmark's system prompt is empty: its
schema is in the first user message, after a fixed head and before the question. RFC 0197 also
sent an empty system prompt as a text block, which the API refuses.

## 2. Design

### 2.1 `LlmRequest::cache_prefix`

A new field, `cache_prefix: Option<usize>`.
- It is the length in bytes of a stable prefix of the conversation's first user turn: `history[0]`
  when there is history, else `user`.
- Every existing caller passes `None`.
- It changes no text, so it is not part of the response-cache key.

### 2.2 Anthropic provider, with `[llm] prompt-cache = true`

The messages become text blocks with at most two breakpoints (`cache_control: ephemeral`):

1. **The end of the prefix in the first user turn.** Every question on the same database repeats
   it, so the next question reads it from the cache.
2. **The end of the last message.** The next turn of the same question reads the whole
   conversation from the cache.

How the request is built:
- The text is unchanged: the blocks joined are the old string.
- A prefix that is empty, the whole message, or not on a character boundary is ignored.
- An empty system prompt is sent as a plain string, never as an empty cache block.
- With a system prompt that is three breakpoints, within the API's four.
- With `prompt-cache` off, the body is byte-identical to before.

### 2.3 The benchmark

- `bird::cache_prefix(template, engine, schema, prompt)` measures the prefix: the template up to
  `{schema}` (engine filled), then the schema text.
- The question's value lookup and everything after it are not shared, so they are left out.
- If the prompt does not start with that prefix, the result is `None`.
- The agent passes the prefix on every call (`AgentConfig::cache_prefix`).

The prefix comes before the question in BIRD's own template, so no reordering is needed. A run
spreads questions over the databases, so each database comes back within a few questions, well
inside the cache's 5 minutes.

### 2.4 Counting tokens and cost

A host reports cached input apart from `input_tokens`.
- Per call, `CallStat` records `cache_read_tokens` / `cache_write_tokens`.
- Per question, `Prediction` records `billed_cache_read_tokens` / `billed_cache_write_tokens`.
- `Prediction::input_tokens` counts all three: what the model processed. So "input tokens per
  question" stays comparable with earlier reports.
- `billed_input_tokens` stays the full-price part.

The report's price is `report::Price` (input, output, cache read, cache write), from
`[llm.prices]`. A table without cache prices bills them at the input price, as `pricing::cost`
does. The report prints "Prompt cache: N input tokens read, M written" when there are any.

## 3. Expected effect

On the Sonnet dev log, a question's schema is 6,000–12,000 tokens. A cache read costs a tenth of
the input price; a write costs 1.25×, once per database per 5 minutes. My estimate is:
- input cost down 50–65%;
- the total bill down roughly 40–50%.

The model reads the same text, so answers are unaffected. A provider that does not cache bills as
before.

## 4. Tests

- **Provider:**
  - body unchanged without `prompt-cache`;
  - two breakpoints at the prefix and the end, the joined text equal to the original, at most four
    breakpoints;
  - prefix and end in one message;
  - a prefix that does not fit is ignored;
  - an empty system prompt is not a block.
- **Benchmark:** the prefix ends with the schema, excludes the value lookup, and is byte-identical
  for two questions on one database.
- **Offline end to end:** two Mini-Dev PostgreSQL questions against a local stand-in for the
  Messages API (no model call).
  - Each request has 2 breakpoints.
  - The two questions share the 7,253-character prefix byte for byte.
  - The report's cost matches the hand computation at the cell's four prices.
