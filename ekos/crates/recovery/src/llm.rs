//! LLM provider trait and types (RFC 0008).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One prior turn in a multi-turn conversation (RFC 0099) — a clean
/// question/answer pair, never the raw grounded prompt a turn was actually
/// sent with (which can carry a large retrieved-context JSON blob nobody
/// wants repeated verbatim in every later turn).
pub struct Message<'a> {
    /// `"user"` or `"assistant"` — the two roles every real provider's wire
    /// format needs; never validated beyond that here, each provider maps
    /// it directly onto its own API's role field.
    pub role: &'a str,
    pub content: &'a str,
}

/// A single LLM completion request.
pub struct LlmRequest<'a> {
    /// System-role instructions (persona + output format).
    pub system: &'a str,
    /// User-role message containing the content to analyse.
    pub user: &'a str,
    /// Short identifier baked into the cache key; bump to invalidate cached responses.
    pub prompt_version: &'static str,
    /// Hard cap on generated tokens.
    pub max_tokens: u32,
    /// Prior conversation turns (RFC 0099), oldest first, inserted between
    /// the system prompt and this request's own `user` message. Empty for
    /// every single-shot caller (analyzer passes, `docs --prose`,
    /// `marketing`, the NL-to-SQL bridge, …) — only `ekos ask --session`
    /// populates this.
    pub history: &'a [Message<'a>],
    /// RFC 0273: the length in bytes of a stable prefix of the conversation's first user turn
    /// (`history[0]` when there is history, else `user`), the part the next requests repeat
    /// word for word: a benchmark prompt up to the end of its schema. A provider with prompt
    /// caching on marks it cacheable; `None` (every other caller) marks nothing beyond what the
    /// provider caches anyway. Never part of the response-cache key: it changes no text.
    pub cache_prefix: Option<usize>,
}

/// Successful LLM completion result.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmResponse {
    pub content: String,
    pub model: String,
    /// Input tokens billed at the full input price (cached ones excluded where the host reports
    /// them apart).
    pub input_tokens: u32,
    pub output_tokens: u32,
    /// RFC 0197: input tokens served from the host's prompt cache.
    #[serde(default)]
    pub cache_read_tokens: u32,
    /// RFC 0197: input tokens written to the host's prompt cache.
    #[serde(default)]
    pub cache_write_tokens: u32,
}

/// RFC 0197: what an LLM call is for. Each call site names its task, and `[llm.tasks.<name>]`
/// may route it to its own model; a task without a route uses `[llm]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Task {
    /// Whatever has no task of its own.
    Default,
    /// `SqlAnalyzerPass`: semantic naming per schema file.
    SqlNaming,
    /// `DocumentSemanticsAnalyzerPass`: one call per document section.
    DocSemantics,
    /// `llm_description`: one call per module, rollup or symbol.
    Description,
    /// `semantics_llm`: cite-or-drop concept text.
    Semantics,
    /// `session` capture: strict-JSON extraction from a transcript slice.
    SessionCapture,
    /// `ekos ask` and the eval harness.
    Ask,
    /// `ArchitectureReasoningPass` and `ekos architecture`.
    Architecture,
    /// `ekos migrate reconstruct`.
    Reconstruct,
    /// The ClickHouse NL-to-SQL bridge.
    NlSql,
    /// `docs generate --prose` and its findings memo.
    DocsProse,
    /// `marketing publish`.
    Marketing,
    /// RFC 0200: legacy ETL code (a Pentaho step) translated to SQL.
    Translate,
    /// RFC 0215: an operator's plain-language request drafted as mart metadata.
    Requirements,
    /// RFC 0233: `ekos check explain` — a suggested target or entry point for one finding.
    Triage,
}

impl Task {
    pub const ALL: [Task; 15] = [
        Task::Default,
        Task::SqlNaming,
        Task::DocSemantics,
        Task::Description,
        Task::Semantics,
        Task::SessionCapture,
        Task::Ask,
        Task::Architecture,
        Task::Reconstruct,
        Task::NlSql,
        Task::DocsProse,
        Task::Marketing,
        Task::Translate,
        Task::Requirements,
        Task::Triage,
    ];

    /// The name used in `[llm.tasks.<name>]` and the usage log.
    pub fn as_str(self) -> &'static str {
        match self {
            Task::Default => "default",
            Task::SqlNaming => "sql-naming",
            Task::DocSemantics => "doc-semantics",
            Task::Description => "description",
            Task::Semantics => "semantics",
            Task::SessionCapture => "session-capture",
            Task::Ask => "ask",
            Task::Architecture => "architecture",
            Task::Reconstruct => "reconstruct",
            Task::NlSql => "nl-sql",
            Task::DocsProse => "docs-prose",
            Task::Marketing => "marketing",
            Task::Translate => "translate",
            Task::Requirements => "requirements",
            Task::Triage => "xref-triage",
        }
    }

    pub fn parse(name: &str) -> Option<Task> {
        Task::ALL.into_iter().find(|t| t.as_str() == name)
    }
}

impl std::fmt::Display for Task {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned by any `LlmProvider` implementation.
#[derive(Debug, Error)]
pub enum LlmError {
    #[error("no API key configured (env var: {0})")]
    NoApiKey(String),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("api error {status}: {body}")]
    Api { status: u16, body: String },
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    /// RFC 0197: the call could take spend past `[llm] budget-usd`, or its price is unknown
    /// while a budget is set. Never retried.
    #[error("llm budget: {0}")]
    Budget(String),
    /// RFC 0197 §5: the model's provider may keep or train on what it receives.
    #[error("llm data policy: {0}")]
    Policy(String),
    #[error("{0}")]
    Other(String),
}

impl LlmError {
    pub fn other(msg: impl Into<String>) -> Self {
        Self::Other(msg.into())
    }

    /// RFC 0197: worth trying a route's next model — rate limits, server errors and transport
    /// failures; never a request the next model would refuse alike, a budget or a policy.
    pub fn is_transient(&self) -> bool {
        match self {
            LlmError::Http(_) => true,
            LlmError::Api { status, body } => {
                *status == 429
                    || *status >= 500
                    // Zen reports a disabled or unavailable model as an upstream failure.
                    || body.contains("Model access is disabled")
                    || body.contains("Endpoint is unavailable")
            }
            _ => false,
        }
    }
}

/// Provider-agnostic interface for LLM completions.
///
/// # Contract (RFC 0008)
/// - Every implementation MUST send `temperature: 0` where the model accepts one (RFC 0197:
///   current Claude and reasoning models refuse it, and the request then goes without).
/// - Every implementation MUST include the model name in the cache key.
/// - Structured (JSON) output is expected; callers reject free-text responses.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn model_name(&self) -> &str;
    async fn complete(&self, req: &LlmRequest<'_>) -> Result<LlmResponse, LlmError>;

    /// Same contract and final return value as [`Self::complete`], but calls
    /// `on_chunk` with each piece of generated text as it becomes available,
    /// in the order the provider emits it, before returning (RFC 0098).
    /// Takes an owned `String` per chunk rather than `&str` — `async_trait`'s
    /// lifetime-elision rewriting doesn't preserve the higher-ranked
    /// `for<'r> FnMut(&'r str)` a borrowed-str callback parameter needs here,
    /// confirmed live (a real, non-obvious borrow-check error, not a
    /// hypothetical); an owned `String` sidesteps it entirely, at the cost of
    /// one allocation per chunk — negligible at LLM token-chunk granularity.
    ///
    /// Default implementation falls back to [`Self::complete`] and reports
    /// the whole response as a single chunk — real incremental streaming is
    /// a per-provider opt-in. `AnthropicProvider`/`OpenAiProvider`/
    /// `OllamaProvider` override this with true SSE/NDJSON streaming;
    /// `MockLlmProvider` and other test-only implementors don't need to.
    async fn complete_stream(
        &self,
        req: &LlmRequest<'_>,
        on_chunk: &mut (dyn FnMut(String) + Send),
    ) -> Result<LlmResponse, LlmError> {
        let resp = self.complete(req).await?;
        on_chunk(resp.content.clone());
        Ok(resp)
    }

    /// Cumulative `(hits, misses)` for a disk-backed cache wrapping this provider, if any (RFC
    /// 0138 — the eval harness's "tokens saved" metric samples this before/after each call to
    /// tell whether that specific call was served from cache). `None` by default — only
    /// `CachedLlmProvider` overrides it; every other implementor (including a `CachedLlmProvider`
    /// wrapping another `CachedLlmProvider`, which nobody does) reports no cache at all.
    fn cache_stats(&self) -> Option<(u64, u64)> {
        None
    }

    /// RFC 0145: provider settings that change a response without changing the request — an
    /// Ollama `num_ctx` (same prompt, truncated differently) or a non-default OpenAI-compatible
    /// base URL (a same-named model on a different host). `CachedLlmProvider` folds it into the
    /// cache key only when `Some`, so every provider returning the default `None` keeps its
    /// pre-RFC-0145 keys byte-identical.
    fn cache_namespace(&self) -> Option<String> {
        None
    }
}

/// Reads an HTTP response body incrementally and calls `on_line` once per
/// non-empty, trimmed line as it arrives — the shared low-level primitive
/// every streaming `LlmProvider` implementation's SSE (Anthropic/OpenAI) or
/// NDJSON (Ollama) parsing builds on. A line split across two chunks is
/// buffered and only yielded once complete. Uses `Response::chunk()` rather
/// than `bytes_stream()` deliberately — it needs no extra `reqwest`
/// feature/dependency, and this shared helper is the only place that logic
/// needs to exist at all.
pub(crate) async fn stream_lines(
    mut resp: reqwest::Response,
    mut on_line: impl FnMut(&str),
) -> Result<(), LlmError> {
    let mut buf = String::new();
    while let Some(chunk) = resp.chunk().await? {
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(pos) = buf.find('\n') {
            let line = buf[..pos].trim().to_string();
            buf.drain(..=pos);
            if !line.is_empty() {
                on_line(&line);
            }
        }
    }
    let trailing = buf.trim();
    if !trailing.is_empty() {
        on_line(trailing);
    }
    Ok(())
}

/// [`MockLlmProvider::model_name`]'s fixed value — `pub` so a caller that needs to detect "this
/// is the stub, not a real model" (`ekos eval`'s hard-fail on a silent provider-selection
/// fallback, RFC 0138 Phase 4) can compare against this constant instead of a duplicated string
/// literal that could silently drift out of sync with it.
pub const MOCK_MODEL_NAME: &str = "mock-v1";

/// In-process no-op provider for unit tests. Returns a fixed response without network calls.
pub struct MockLlmProvider {
    pub model: String,
    pub response: String,
}

impl MockLlmProvider {
    pub fn new(response: impl Into<String>) -> Self {
        Self {
            model: MOCK_MODEL_NAME.into(),
            response: response.into(),
        }
    }
}

#[async_trait]
impl LlmProvider for MockLlmProvider {
    fn model_name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, _req: &LlmRequest<'_>) -> Result<LlmResponse, LlmError> {
        Ok(LlmResponse {
            content: self.response.clone(),
            model: self.model.clone(),
            ..Default::default()
        })
    }
}
