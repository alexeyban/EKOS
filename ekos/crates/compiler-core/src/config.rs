use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct EkosConfig {
    #[serde(default)]
    pub workspace: WorkspaceConfig,
    #[serde(default)]
    pub observe: ObserveConfig,
    #[serde(default)]
    pub llm: LlmConfig,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default)]
    pub document_semantics: DocumentSemanticsConfig,
    #[serde(default)]
    pub architecture_reasoning: ArchitectureReasoningConfig,
    #[serde(default)]
    pub llm_description: LlmDescriptionConfig,
    #[serde(default)]
    pub binary_reconstruction: BinaryReconstructionConfig,
    #[serde(default)]
    pub embeddings: EmbeddingsConfig,
    #[serde(default)]
    pub marketing: MarketingConfig,
    #[serde(default)]
    pub recover: RecoverConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub clickhouse: ClickHouseConfig,
    #[serde(default)]
    pub architecture: ArchitectureConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub retrieval: RetrievalConfig,
    #[serde(default)]
    pub session_memory: SessionMemoryConfig,
    #[serde(default)]
    pub migrate: MigrateConfig,
    #[serde(default)]
    pub semantics: SemanticsConfig,
    #[serde(default)]
    pub freshness: FreshnessConfig,
    #[serde(default)]
    pub conflicts: ConflictsConfig,
    /// RFC 0233: `[xref]` — the cross-reference integrity check.
    #[serde(default)]
    pub xref: XrefConfig,
    /// RFC 0270: `[rdf]` — defaults of `ekos export rdf`.
    #[serde(default)]
    pub rdf: RdfConfig,
    /// RFC 0250: `[sql-generate]` — EKOS's SQL agent over MCP (`ekos_sql_generate`).
    #[serde(default)]
    pub sql_generate: SqlGenerateConfig,
    /// RFC 0219: issue-tracker keys whose ticket ids join commits, change sets and code.
    #[serde(default)]
    pub tickets: TicketsConfig,
    /// RFC 0213: `[review]` — how the review subjects are computed.
    #[serde(default)]
    pub review: ReviewConfig,
    /// RFC 0214: `[docs-estate]` — source-estate documentation (`ekos docs generate --layout estate`).
    #[serde(default)]
    pub docs_estate: DocsEstateConfig,
    /// RFC 0292: `[docs]` — the documentation profile's settings.
    #[serde(default)]
    pub docs: DocsConfig,
    /// RFC 0253: `[ocr]` — local text recognition of images (standalone files and images embedded
    /// in documents).
    #[serde(default)]
    pub ocr: OcrConfig,
    /// RFC 0253: `[inbox]` — how material people send is read.
    #[serde(default)]
    pub inbox: InboxConfig,
    /// RFC 0254: `[questions]` — who is asked what nobody can explain, and how much.
    #[serde(default)]
    pub questions: QuestionsConfig,
    /// RFC 0254: `[code-vs-data]` — thresholds of the code-against-data checks.
    #[serde(default)]
    pub code_vs_data: CodeVsDataConfig,
    /// RFC 0253: `[testimony]` — what a person's statement may decide.
    #[serde(default)]
    pub testimony: TestimonyConfig,
    /// RFC 0254: `[probe]` — aggregates-only exploration of the live databases for agents.
    #[serde(default)]
    pub probe: ProbeConfig,
    /// RFC 0256: `[interaction]` — who reads and writes each table, declared and observed.
    #[serde(default)]
    pub interaction: InteractionConfig,
    /// RFC 0178 Part 2: the project's named inputs (`[[sources]]`). Empty = one unnamed source,
    /// the directories of `[observe] paths`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceConfig>,
    /// RFC 0211: live databases whose catalog `ekos build` reads (`[[databases]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub databases: Vec<DatabaseConfig>,
    /// RFC 0191: settings of out-of-tree extensions, one table each (`[extensions.lakehouse]`).
    /// Core keeps them as given and never reads them; an extension reads its own with
    /// [`EkosConfig::extension_settings`]. Every other unknown section is still an error.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: std::collections::BTreeMap<String, serde_json::Value>,
    /// RFC 0178: set when the command selected a project in the EKOS home (`--project`). Never
    /// read from or written to a file.
    #[serde(skip)]
    pub location: Option<ProjectLocation>,
    /// RFC 0181: the read scope this process was started with (`--read-scope`), as JSON. Every
    /// store the CLI opens is wrapped in it. Never read from or written to a file: a scope is
    /// given by whoever starts the process, not by the project.
    #[serde(skip)]
    pub read_scope: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct WorkspaceConfig {
    #[serde(default = "default_root")]
    pub root: PathBuf,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
}

fn default_root() -> PathBuf {
    PathBuf::from(".")
}
fn default_log_level() -> String {
    "info".into()
}
fn default_log_format() -> String {
    "pretty".into()
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            root: default_root(),
            log_level: default_log_level(),
            log_format: default_log_format(),
        }
    }
}

fn default_ignore_patterns() -> Vec<String> {
    [".ekos", ".git", "target", "node_modules"]
        .iter()
        .map(std::string::ToString::to_string)
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ObserveConfig {
    #[serde(default)]
    pub paths: Vec<PathBuf>,
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,
    /// How many of the newest commits `ekos build` reads from git history (RFC 0219: ticket
    /// links need the history that cites them; a long-lived estate has tens of thousands).
    #[serde(default = "default_git_max_commits")]
    pub git_max_commits: usize,
}

fn default_git_max_commits() -> usize {
    500
}

impl Default for ObserveConfig {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            ignore_patterns: default_ignore_patterns(),
            git_max_commits: default_git_max_commits(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LlmConfig {
    pub provider: Option<String>,
    pub api_key_env: Option<String>,
    pub model: Option<String>,
    /// RFC 0145: `provider = "openai"` only — any OpenAI-compatible Chat Completions host, e.g.
    /// `https://opencode.ai/zen/v1`. Falls back to `OPENAI_BASE_URL`, then OpenAI itself.
    #[serde(default)]
    pub base_url: Option<String>,
    /// RFC 0145: `provider = "ollama"` only — sent as `num_ctx`. Falls back to `OLLAMA_NUM_CTX`,
    /// then 8192.
    #[serde(default)]
    pub context_window: Option<u32>,
    /// RFC 0146 Phase 3: output-token ceiling for **compiler-pass** LLM calls (`SqlAnalyzerPass`'s
    /// semantic naming, and any later pass that opts in). Distinct from `[ai] max-tokens`, which
    /// governs the read-side `ekos ask` runtime and never reached these passes — the confusion
    /// that let `SqlAnalyzerPass` sit on a hardcoded 4096 while a workspace's `ekos.toml` plainly
    /// said `max-tokens = 8192`.
    ///
    /// Leave unset (the default) to let each pass size its own budget from the work in front of
    /// it; see `sql_analyzer::enrichment_token_budget`. Set it only to raise a ceiling a provider
    /// or a bill requires.
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// RFC 0197: models tried in order when this route's model answers 429 or 5xx.
    #[serde(default)]
    pub fallback: Vec<String>,
    /// RFC 0197: sent as the Responses API's `reasoning.effort` and Chat Completions'
    /// `reasoning_effort` (`minimal`/`low`/`medium`/`high`); unset sends nothing.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// RFC 0197: mark the system prompt cacheable on the Messages API (a cache write costs more
    /// than plain input, so only for a task that resends one system prompt many times).
    #[serde(default)]
    pub prompt_cache: Option<bool>,
    /// RFC 0197: refuse a metered call that could take this process's spend past this many US
    /// dollars (worst case: estimated input + `max_tokens` output). A metered model with no
    /// known price is refused whenever a budget is set.
    #[serde(default)]
    pub budget_usd: Option<f64>,
    /// RFC 0197 §5: allow models whose provider may keep or train on what it receives.
    #[serde(default)]
    pub allow_data_collection: bool,
    /// RFC 0197: per-task routes — `[llm.tasks.<task>]`, each field inherited from `[llm]`
    /// when omitted. Task names: `ekos_recovery::llm::Task`.
    #[serde(default)]
    pub tasks: std::collections::BTreeMap<String, LlmRoute>,
    /// RFC 0197: prices per million tokens, overriding the built-in table (`[llm.prices."<model>"]`).
    #[serde(default)]
    pub prices: std::collections::BTreeMap<String, LlmPrice>,
}

/// RFC 0197: one task's route. Every field left unset is taken from `[llm]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LlmRoute {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub max_tokens: Option<u32>,
    pub context_window: Option<u32>,
    pub fallback: Option<Vec<String>>,
    pub reasoning_effort: Option<String>,
    pub prompt_cache: Option<bool>,
}

/// RFC 0197: US dollars per million tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LlmPrice {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: Option<f64>,
    #[serde(default)]
    pub cache_write: Option<f64>,
}

impl LlmConfig {
    /// RFC 0197: `[llm]` with `[llm.tasks.<task>]` laid over it. The result has no tasks of its
    /// own; prices, budget and the data policy are the workspace's, whatever the task.
    pub fn for_task(&self, task: &str) -> LlmConfig {
        let mut out = LlmConfig {
            tasks: Default::default(),
            ..self.clone()
        };
        let Some(r) = self.tasks.get(task) else {
            return out;
        };
        if r.provider.is_some() {
            out.provider = r.provider.clone();
            // A different provider does not inherit the default route's host or key.
            out.base_url = None;
            out.api_key_env = None;
        }
        macro_rules! over {
            ($($f:ident),*) => { $( if r.$f.is_some() { out.$f = r.$f.clone(); } )* };
        }
        over!(
            model,
            base_url,
            api_key_env,
            max_tokens,
            context_window,
            reasoning_effort,
            prompt_cache
        );
        if let Some(f) = &r.fallback {
            out.fallback = f.clone();
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AiConfig {
    pub model: Option<String>,
    pub max_matches: Option<u32>,
    pub neighborhood_depth: Option<u32>,
    pub max_tokens: Option<u32>,
    pub system_prompt: Option<String>,
    /// Overrides the REASON prompt (`ekos ask`'s default path). Separate from `system_prompt`,
    /// which only affects the pre-RFC-0123 `--classic` path (RFC 0139 §4.1).
    pub reason_system_prompt: Option<String>,
    pub max_context_chars: Option<u32>,
    /// RFC 0140 §3 — how many distinct evidence-set entities get real, on-demand source text
    /// attached. Only takes effect when the caller also wires up an `ArtifactStore`
    /// (`AiRuntime::with_artifact_store`); has no effect otherwise.
    pub source_text_top_k: Option<u32>,
}

/// Gating for RFC 0026's `DocumentSemanticsAnalyzerPass`. Opt-in because the
/// pass makes one LLM call per document section — thousands for a large corpus.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocumentSemanticsConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Safety valve for "opted in, then ran against a huge corpus by accident".
    pub max_sections: Option<u32>,
}

/// Gating for RFC 0065 Phase 2's `ArchitectureReasoningPass`. Opt-in, same reasoning as
/// `DocumentSemanticsConfig`: one batched LLM call per `recover` run (all crates in one prompt,
/// not one call per crate — RFC 0065 §42's cost discipline), but still a real network call a
/// workspace shouldn't pay for unless it asked to.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArchitectureReasoningConfig {
    #[serde(default)]
    pub enabled: bool,
}

/// Gating for RFC 0088's `describe_objects` post-`commit` step. Opt-in, same reasoning as
/// `ArchitectureReasoningConfig`: a real, potentially large LLM spend (~900 calls at the default
/// `scope = "modules"` against a real mid-size codebase, ~5x that at `scope = "all"`) a workspace
/// shouldn't pay for unless it asked to. `scope` defaults to the cheaper tier specifically so
/// enabling this once doesn't silently commit a user to the larger `"all"` spend without a second,
/// explicit choice.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LlmDescriptionConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub scope: DescriptionScope,
}

/// RFC 0151: `[session-memory]` — the agent session inbox. Off by default; `ekos session note`
/// refuses to write anything until `enabled = true`. Caps bound both a single note and a whole
/// session so a runaway agent cannot flood the inbox.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SessionMemoryConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Relative to the workspace root; defaults to `.ekos/session/inbox`.
    #[serde(default)]
    pub inbox_dir: Option<PathBuf>,
    #[serde(default = "default_session_max_note_chars")]
    pub max_note_chars: usize,
    #[serde(default = "default_session_max_entries")]
    pub max_entries_per_session: usize,
    #[serde(default = "default_session_max_bytes")]
    pub max_bytes_per_session: u64,
    /// Days redacted transcript slices are kept (`ekos session capture`); expired ones are
    /// deleted on every capture and by `ekos session purge`.
    #[serde(default = "default_session_retention_days")]
    pub capture_retention_days: u64,
    /// Opt-in LLM extraction of claims from captured slices (`ekos session extract`). Output is
    /// always an unconfirmed proposal; uses the `[llm]` provider, so a cloud provider means a
    /// metered call — leave off unless that is intended.
    #[serde(default)]
    pub extraction: bool,
}

/// RFC 0170 — `[semantics]`: business-semantics hypotheses (`BusinessConcept`, `EnumMeaning`,
/// `ConstraintCandidate`, `SemanticGap`, `RationaleLink`) synthesized at `ekos commit` from the
/// predicates, constraints, lookup seeds and comments recovery recorded. Off by default — an
/// experiment until its evaluation numbers exist. Deterministic, no LLM.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SemanticsConfig {
    #[serde(default)]
    pub enabled: bool,
    /// `git blame` each concept's and gap's evidence lines when the workspace is a git repository.
    #[serde(default = "default_true")]
    pub rationale: bool,
    /// Distinct statements/views a filter must recur in to become a concept.
    #[serde(default = "default_semantics_min_sites")]
    pub min_sites: usize,
    /// A column compared against more distinct literals than this is a lookup key, not a code.
    #[serde(default = "default_semantics_max_enum_values")]
    pub max_enum_values: usize,
    /// Opt-in: one-or-two-sentence plain-language text for undocumented concepts, from the `[llm]`
    /// provider. Every sentence must cite the concept's own evidence or it is dropped; the text
    /// never changes a concept's status. A cloud provider makes this a metered call per concept.
    #[serde(default)]
    pub llm_definitions: bool,
    /// The most concepts described per commit.
    #[serde(default = "default_semantics_llm_max")]
    pub llm_max_definitions: usize,
    /// A vocabulary file to suggest ontology mappings from — exact word matches only, always
    /// hypotheses. YAML/JSON (`terms: [{id, label, synonyms}]`, optional `prefixes`), or a
    /// Turtle file (`.ttl`) with SKOS labels: `skos:prefLabel` names a term, `skos:altLabel` a
    /// synonym. Relative to the workspace root. Unset: no suggestions.
    #[serde(default)]
    pub ontology: Option<PathBuf>,
}

fn default_semantics_llm_max() -> usize {
    50
}

fn default_semantics_min_sites() -> usize {
    2
}

fn default_semantics_max_enum_values() -> usize {
    12
}

impl Default for SemanticsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            rationale: true,
            min_sites: default_semantics_min_sites(),
            max_enum_values: default_semantics_max_enum_values(),
            llm_definitions: false,
            llm_max_definitions: default_semantics_llm_max(),
            ontology: None,
        }
    }
}

/// RFC 0171 — `[freshness]`: compare the source tree with what the ledger was compiled from.
/// On by default; reads file metadata only (size, mtime), never contents.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FreshnessConfig {
    /// `false` turns off every check: `ekos status`/`doctor` lines, the `FRESH001` warning at
    /// compile/commit, and the MCP note.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// How long the MCP server reuses one check before walking the tree again.
    #[serde(default = "default_freshness_ttl")]
    pub ttl_seconds: u64,
    /// Off by default. `true` makes `ekos build` also record a content hash per file, so a file
    /// whose modification time moved but whose bytes did not (`touch`, a fresh checkout) stops
    /// counting as changed. Build then reads every observed file once more; a check only reads
    /// the files whose size is unchanged and whose time moved. Files RFC 0043 excludes are never
    /// hashed.
    #[serde(default)]
    pub content_hash: bool,
}

fn default_freshness_ttl() -> u64 {
    30
}

impl Default for FreshnessConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ttl_seconds: default_freshness_ttl(),
            content_hash: false,
        }
    }
}

/// RFC 0172 — `[conflicts]`: when sources disagree about one fact (a table defined twice, a merge
/// that would drop a column type, two labels for one code), keep both claims as a
/// `ConflictingEvidence` item instead of silently keeping one. On by default; deterministic, no LLM.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ConflictsConfig {
    /// `false` restores the old behaviour: the last definition wins without a trace.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for ConflictsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// RFC 0270 — `[rdf]`: the defaults of `ekos export rdf`. The command's own options override
/// each of them for one run.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RdfConfig {
    /// Name objects, relationships, evidence and graphs under this IRI (`<base>object/<id>`)
    /// instead of `urn:uuid:<id>`. An absolute IRI ending in `/` or `#`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_iri: Option<String>,
    /// The optional graphs an export writes: `provenance` (the evidence records) and `claims`
    /// (what is pending review). Default `["provenance"]`.
    #[serde(default = "default_rdf_include")]
    pub include: Vec<String>,
}

fn default_rdf_include() -> Vec<String> {
    vec!["provenance".to_string()]
}

impl Default for RdfConfig {
    fn default() -> Self {
        Self {
            base_iri: None,
            include: default_rdf_include(),
        }
    }
}

/// RFC 0233 — `[xref]`: the cross-reference integrity check (`ekos check refs`). On by default:
/// deterministic, no LLM, one pass over the objects at `ekos commit`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct XrefConfig {
    /// `false`: `ekos commit` does not write the integrity index (`ekos check refs` still runs).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Findings below this confidence (0–1) are not shown or failed on; `--min-confidence`
    /// overrides it for one run.
    #[serde(default)]
    pub min_confidence: f64,
    /// The suppression file, relative to the state directory (default `xref-ignore.toml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore_file: Option<PathBuf>,
    /// Per-kind severity: `UnresolvedReference = "warning"`. Kinds and severities are checked
    /// when the check runs.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub severity: std::collections::BTreeMap<String, String>,
    /// Reachability roots beyond what the analyzers record: globs (`*`) over symbol names, e.g.
    /// `["api_*", "public.report__*"]` for routines an external system calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entry_points: Vec<String>,
}

impl Default for XrefConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_confidence: 0.0,
            ignore_file: None,
            severity: std::collections::BTreeMap::new(),
            entry_points: Vec::new(),
        }
    }
}

/// RFC 0250 — `[sql-generate]`: the `ekos_sql_generate` MCP tool, which runs `ekos sql generate`'s
/// agent (a model call) for an MCP client. Off by default: it is the first MCP tool that calls a
/// model, so it is listed only when `mcp = true`, a metered provider also needs
/// `allow-metered = true`, and every call counts toward a daily cap kept in the state directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SqlGenerateConfig {
    /// `true`: the MCP server lists and serves `ekos_sql_generate`.
    #[serde(default)]
    pub mcp: bool,
    /// `true`: a provider other than Ollama may be called (the CLI's `--allow-metered`).
    #[serde(default)]
    pub allow_metered: bool,
    /// Generations per UTC day for the whole project; over it the tool answers `limit` and no
    /// model is called.
    #[serde(default = "default_sql_generate_daily_calls")]
    pub daily_calls: u32,
    /// Model tokens (input + output) per UTC day for the whole project.
    #[serde(default = "default_sql_generate_daily_tokens")]
    pub daily_tokens: u64,
    /// Agent turns per question (the CLI's `--max-turns`).
    #[serde(default = "default_sql_generate_max_turns")]
    pub max_turns: usize,
}

fn default_sql_generate_daily_calls() -> u32 {
    50
}
fn default_sql_generate_daily_tokens() -> u64 {
    200_000
}
fn default_sql_generate_max_turns() -> usize {
    6 // the CLI's default, the setting BIRD was measured with
}

impl Default for SqlGenerateConfig {
    fn default() -> Self {
        Self {
            mcp: false,
            allow_metered: false,
            daily_calls: default_sql_generate_daily_calls(),
            daily_tokens: default_sql_generate_daily_tokens(),
            max_turns: default_sql_generate_max_turns(),
        }
    }
}

/// RFC 0154 — `[migrate]`. Off by default; `ekos migrate` refuses to do anything until
/// `enabled = true`.
///
/// The section exists from Phase 0 on purpose: `EkosConfig` is `deny_unknown_fields`, so an
/// `ekos.toml` carrying `[migrate]` would fail to parse against a build that does not know the
/// section — the same reason RFC 0149 keeps `[binary-reconstruction]` public.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MigrateConfig {
    #[serde(default)]
    pub enabled: bool,
    /// The active migration project's name. `ekos migrate init` writes it; every other verb reads
    /// it unless `--project` overrides.
    #[serde(default)]
    pub project: Option<String>,
    /// Which environment writes target by default. Never `production`: promoting to production is
    /// an explicit act with an approval behind it (RFC 0160/0161), not a config default somebody
    /// set once and forgot.
    #[serde(default = "default_migrate_environment")]
    pub default_environment: String,
    /// Path to the approval policy file, relative to the workspace root (RFC 0161).
    #[serde(default = "default_migrate_policy_path")]
    pub policy: PathBuf,
    /// The ClickHouse **named collection** holding the source connection (RFC 0160).
    ///
    /// EKOS never emits a credential inside a statement — a generated statement is hashed, pinned
    /// to an approval, printed in a dry run and pasted into tickets. The collection is configured
    /// in ClickHouse's own server config by whoever administers it.
    #[serde(default = "default_source_named_collection")]
    pub source_named_collection: String,
    /// Key-range width per load chunk. Shared by `review` and `load` so the two agree on the
    /// artifact set they are respectively approving and executing.
    #[serde(default = "default_chunk_rows")]
    pub chunk_rows: i64,
    /// How a connection *alias* resolves to a host. The alias is what a `MigrationConnectionRef`
    /// stores and what a DSN names, so the ledger never holds a hostname-with-credentials and a
    /// workspace can be pointed at a different environment by editing config, not facts.
    #[serde(default)]
    pub connections: std::collections::BTreeMap<String, MigrateConnection>,
}

/// One connection alias. **No password field, deliberately** — `secret_env` names the environment
/// variable that holds it, and `ekos.toml` is a file people commit.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MigrateConnection {
    pub host: String,
    #[serde(default = "default_pg_port")]
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub secret_env: Option<String>,
    /// Maximum replica lag tolerated before a run is refused (RFC 0157).
    #[serde(default = "default_max_replica_lag")]
    pub max_replica_lag_seconds: f64,
    /// `true` marks a throwaway engine EKOS may **write** to (RFC 0164 V5 loads fixtures there).
    /// Never set it on a migration source: V5 refuses a connection without it, and that refusal
    /// is the only thing between a fixture and a real database.
    #[serde(default)]
    pub sandbox: bool,
}

fn default_chunk_rows() -> i64 {
    100_000
}

fn default_source_named_collection() -> String {
    "ekos_migrate_source".to_string()
}

fn default_pg_port() -> u16 {
    5432
}

fn default_max_replica_lag() -> f64 {
    30.0
}

fn default_migrate_environment() -> String {
    "sandbox".to_string()
}

fn default_migrate_policy_path() -> PathBuf {
    PathBuf::from("migrate.policy.toml")
}

impl Default for MigrateConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            project: None,
            default_environment: default_migrate_environment(),
            policy: default_migrate_policy_path(),
            source_named_collection: default_source_named_collection(),
            chunk_rows: default_chunk_rows(),
            connections: Default::default(),
        }
    }
}

fn default_session_retention_days() -> u64 {
    14
}

fn default_session_max_note_chars() -> usize {
    2000
}
fn default_session_max_entries() -> usize {
    200
}
fn default_session_max_bytes() -> u64 {
    256 * 1024
}

impl Default for SessionMemoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            inbox_dir: None,
            max_note_chars: default_session_max_note_chars(),
            max_entries_per_session: default_session_max_entries(),
            max_bytes_per_session: default_session_max_bytes(),
            capture_retention_days: default_session_retention_days(),
            extraction: false,
        }
    }
}

/// RFC 0148 stage 2: `[binary-reconstruction]` — the opt-in LLM reconstruction of business logic
/// from compiled binaries. Same opt-in-table shape as `[llm-description]`: absent or
/// `enabled = false` means no LLM is ever contacted about a binary, and `ekos recover`'s
/// deterministic structural facts are the whole output.
///
/// `max-slices` is a declared cost ceiling rather than a tuning knob — one slice is one type and
/// one LLM call, and a real legacy estate has thousands of types.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BinaryReconstructionConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_max_slices")]
    pub max_slices: usize,
    #[serde(default = "default_min_confidence")]
    pub min_confidence: f32,
    /// Reconstruct compiler-generated types (lambda closures, async state machines) too.
    #[serde(default)]
    pub include_compiler_generated: bool,
}

fn default_max_slices() -> usize {
    50
}

fn default_min_confidence() -> f32 {
    0.5
}

impl Default for BinaryReconstructionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_slices: default_max_slices(),
            min_confidence: default_min_confidence(),
            include_compiler_generated: false,
        }
    }
}

/// RFC 0125: `[embeddings]` — the opt-in vector-search arm. Same opt-in-table shape as
/// `[llm-description]`; `enabled = false` by default, so a workspace with no `[embeddings]` table
/// never embeds anything and `retrieve` runs the pure BM25 + `ExactName` path.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct EmbeddingsConfig {
    #[serde(default)]
    pub enabled: bool,
    /// `"ollama"` | `"openai"` | `"mock"`. Falls back to `[llm] provider` when unset.
    #[serde(default)]
    pub provider: Option<String>,
    /// Model override (else the provider default: `nomic-embed-text` / `text-embedding-3-small`).
    #[serde(default)]
    pub model: Option<String>,
    /// Env var holding the API key for `provider = "openai"` (default `OPENAI_API_KEY`).
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Wrap the provider in the `.ekos/embed-cache/` disk cache (default `true`).
    #[serde(default = "default_true")]
    pub cache: bool,
}

fn default_true() -> bool {
    true
}

/// RFC 0140 §4: `[retrieval]` — the opt-in LLM-assisted rerank. Off by default: an ordinary
/// `ekos ask`/`ekos eval` run is byte-identical to before this RFC, and RFC 0126's CI gate (which
/// assumes reproducible ranking) never exercises this at all, since it tests `retrieve()`
/// directly and never builds an `AiRuntime`. Same opt-in-table shape as `[embeddings]`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RetrievalConfig {
    /// `Some("llm")` turns the rerank on; anything else (including absent) leaves it off. A
    /// string rather than a bool leaves room for a future non-LLM reranker with no breaking
    /// config change, matching `[embeddings] provider`'s own shape.
    #[serde(default)]
    pub rerank: Option<String>,
    /// How many of the top evidence items the rerank call considers — RFC 0140 §4's own "top
    /// *n*, bounded" framing, since cost and latency scale with it. Falls back to
    /// `AiRuntimeConfig`'s own default when unset.
    #[serde(default)]
    pub rerank_candidates: Option<u32>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum DescriptionScope {
    /// `Module`/`Rollup`/`Crate` objects only — the cheaper, default tier.
    #[default]
    Modules,
    /// `Symbol` objects only (function/method-level) — no module-level overviews.
    Symbols,
    /// Both modules and symbols — the full, most expensive tier.
    All,
}

/// RFC 0027: marketing-agent config. `[marketing]` in `ekos.toml`, replacing the source
/// design doc's standalone `marketing/config.yaml` — this repo has exactly one config file
/// and one format, and this follows the same opt-in-table pattern as `[document-semantics]`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MarketingConfig {
    /// Project GitHub URL, always included in generated tweets.
    #[serde(default = "default_github")]
    pub github: String,
    /// Hashtags offered to the tweet-generation prompt (at most 3 are used).
    #[serde(default = "default_hashtags")]
    pub hashtags: Vec<String>,
    #[serde(default)]
    pub twitter: TwitterConfig,
}

fn default_github() -> String {
    "https://github.com/alexeyban/EKOS".to_string()
}

fn default_hashtags() -> Vec<String> {
    ["Rust", "AI", "MCP"]
        .iter()
        .map(std::string::ToString::to_string)
        .collect()
}

impl Default for MarketingConfig {
    fn default() -> Self {
        Self {
            github: default_github(),
            hashtags: default_hashtags(),
            twitter: TwitterConfig::default(),
        }
    }
}

/// RFC 0031: pluggable SQL dialect selection. `[recover.sql]` in `ekos.toml`. Omitting the
/// section entirely preserves pre-RFC-0031 behavior exactly — every `.sql` file parsed with
/// the ANSI/`GenericDialect` baseline, no per-path rules.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecoverConfig {
    #[serde(default)]
    pub sql: SqlRecoverConfig,
    /// RFC 0324: `[recover.php]`.
    #[serde(default)]
    pub php: PhpRecoverConfig,
}

/// RFC 0324: `[recover.php]` in `ekos.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PhpRecoverConfig {
    /// Values for constants the code defines only at run time, used when folding SQL and include
    /// paths: `constants = { MAIN_DB_PREFIX = "llx_" }`. A value here wins over a `define()` the
    /// code states; a constant neither gives stays a placeholder.
    #[serde(default)]
    pub constants: std::collections::BTreeMap<String, String>,
}

fn default_sql_dialect() -> String {
    "generic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SqlRecoverConfig {
    /// The ANSI-SQL baseline fallback — "first, follow generic ANSI SQL rules." Used for any
    /// `.sql` file that no `dialect-rules` entry matches.
    #[serde(default = "default_sql_dialect")]
    pub default_dialect: String,
    /// Checked in order; the first `path-glob` match wins. A real workspace can mix dialects
    /// by folder (e.g. a `Destination MySQL/` vs. `Source MSSQL/` split) — a single global
    /// dialect setting can't express that.
    #[serde(default)]
    pub dialect_rules: Vec<SqlDialectRuleConfig>,
}

impl Default for SqlRecoverConfig {
    fn default() -> Self {
        Self {
            default_dialect: default_sql_dialect(),
            dialect_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SqlDialectRuleConfig {
    pub path_glob: String,
    pub dialect: String,
}

/// RFC 0043: additive-only extension of the built-in secrets/PII redaction baseline
/// (`ekos_common::redaction`). `[security]` in `ekos.toml`. Deliberately no `enabled` flag — the
/// built-in baseline (AWS/GitHub/Slack/... token shapes, PEM key blocks, `.env`/`*.pem`/... file
/// exclusion) always runs; this section can only add patterns/exclusions on top of it, matching
/// the "global limitation, not an opt-in feature" requirement behind this RFC.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SecurityConfig {
    #[serde(default)]
    pub extra_patterns: Vec<SecretPatternConfig>,
    #[serde(default)]
    pub extra_excluded_globs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SecretPatternConfig {
    pub label: String,
    pub regex: String,
}

/// Publishing is off by default — `ekos marketing publish` without `enabled = true` always
/// behaves as `--dry-run`, so opting in requires an explicit, visible config change.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TwitterConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// RFC 0056: gating for the live ClickHouse NL-to-SQL query engine's MCP exposure. `[clickhouse]`
/// in `ekos.toml`. Off by default — omitting the section (or `enable-mcp-query`) means `ekos mcp
/// serve` never advertises the `ekos_clickhouse_query` tool, even though `ekos clickhouse ask`
/// always works from the CLI regardless of this flag. Every existing MCP tool reads only the
/// local ledger; this one hits a live external system, so — unlike `[document-semantics]`'s
/// LLM-cost gate — this flag exists purely to control blast radius to connected AI agents, not
/// cost.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ClickHouseConfig {
    #[serde(default)]
    pub enable_mcp_query: bool,
}

/// RFC 0083 (System Decomposition, Phase 3): `[architecture.system-decomposition]` in
/// `ekos.toml`. A convention-based path→layer classifier ([`ekos_docs_gen::classify_path`]) needs
/// a real escape hatch for the workspaces it guesses wrong on — same shape and same
/// first-match-wins precedence `[recover.sql.dialect-rules]` already established for the
/// equivalent SQL-dialect problem (`SqlRecoverConfig`/`SqlDialectRuleConfig` above).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArchitectureConfig {
    #[serde(default)]
    pub system_decomposition: SystemDecompositionConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SystemDecompositionConfig {
    /// Checked in order; the first `path-glob` match wins over the built-in extension
    /// convention. `layer` is one of `backend`/`frontend`/`database` (case-insensitive).
    #[serde(default)]
    pub overrides: Vec<LayerOverrideConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LayerOverrideConfig {
    pub path_glob: String,
    pub layer: String,
}

/// RFC 0111 groundwork (`[storage]` in `ekos.toml`): a config-driven mapping from a named
/// "storage container" to an arbitrary local folder. Lets a workspace's whole `.ekos` tree be
/// redirected to a configured folder instead of the default `<cwd>/.ekos` — the mechanism used to
/// simulate RFC 0111's distributed storage containers (S3/ADLS buckets, eventually) locally today:
/// point two `ekos.toml`s at two different container folders and each behaves as an independent
/// storage location, provable without any cloud dependency. Same shape as `[architecture.
/// system-decomposition]`'s `overrides` list (`SystemDecompositionConfig`, above) — a Vec of named
/// entries, first/only match by name wins, nothing fancier.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct StorageConfig {
    /// Name of the container this workspace's `.ekos` tree resolves into. `None` (the default)
    /// keeps today's behavior — `<cwd>/.ekos` — completely unaffected; existing workspaces with
    /// no `[storage]` section see no change at all.
    #[serde(default)]
    pub active_container: Option<String>,
    #[serde(default)]
    pub containers: Vec<StorageContainerConfig>,
    /// RFC 0111 §1 — the partition model (`[storage.partition]`). Defaults to "no partitioning"
    /// (`dimension` unset), which is today's single-`FactLedger` behavior, unaffected.
    #[serde(default)]
    pub partition: StoragePartitionConfig,
    /// RFC 0113 B4 — point this workspace's reads at a Distributed-mode cluster
    /// (`[storage.distributed]`). `coordinator` unset (the default) keeps every read local.
    #[serde(default)]
    pub distributed: StorageDistributedConfig,
}

/// RFC 0113 B4b's `[storage.distributed]` block. Strings only — `compiler-core` does not depend on
/// `ekos-distributed`; the `cli` layer builds the `DistributedLedger` from these.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct StorageDistributedConfig {
    /// `host:port` of the cluster coordinator. `None` = not distributed (default) — reads stay
    /// local against the SQLite / fact-engine / partitioned store.
    #[serde(default)]
    pub coordinator: Option<String>,
    /// `host:port` of each query worker (Service B). At least one required when `coordinator` is
    /// set.
    #[serde(default)]
    pub query_workers: Vec<String>,
}

impl StorageDistributedConfig {
    /// Whether `[storage.distributed]` asks reads to go through a cluster gateway.
    pub fn is_enabled(&self) -> bool {
        self.coordinator.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct StorageContainerConfig {
    pub name: String,
    pub path: PathBuf,
}

/// RFC 0111 §1's `[storage.partition]` block. Held here as plain strings — `compiler-core` does
/// not depend on `ekos-ledger`, so `ekos_ledger::{PartitionDimension, TimeBucket}` translation is
/// the `cli` layer's job (the same split CLAUDE.md documents for `ArchitectureConfidence`). Time
/// bucket has a global default plus per-scope glob overrides, reusing the first-match-wins
/// `[[recover.sql.dialect-rules]]` shape rather than inventing a second override convention.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct StoragePartitionConfig {
    /// `"source-scope"` | `"entity-kind"` | `"composite"`. `None` = no partitioning (default).
    #[serde(default)]
    pub dimension: Option<String>,
    /// Global default time bucket: `"daily"` | `"weekly"` | `"monthly"`. `None` → `"monthly"`.
    #[serde(default)]
    pub time_bucket: Option<String>,
    /// Checked in order; first `scope-glob` match wins over `time_bucket` for that scope.
    #[serde(default)]
    pub time_bucket_overrides: Vec<TimeBucketOverrideConfig>,
    /// RFC 0113 B4 — object-storage URL each partition's **sealed segments** are published to /
    /// fetched from (`s3://bucket/prefix`, `az://…`, `file://…`). `None` (default) keeps every
    /// partition's segments on local disk. The small local working state (active segment, `HEAD`,
    /// `manifest.json`, `dict.bin`, `search/`) always stays under the partition's local root.
    /// Needs an `ekos` built with `--features distributed`.
    #[serde(default)]
    pub segment_backend_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TimeBucketOverrideConfig {
    pub scope_glob: String,
    pub time_bucket: String,
}

impl StoragePartitionConfig {
    /// Whether `[storage.partition]` actually asks for partitioning. `false` (the default) means
    /// the single-`FactLedger` path is unchanged.
    pub fn is_enabled(&self) -> bool {
        self.dimension.is_some()
    }

    /// The global default time bucket string, `"monthly"` when unset. Per-scope
    /// `time_bucket_overrides` resolution (needs a glob matcher) is the wiring layer's job, not
    /// this data-only config struct's.
    pub fn default_time_bucket(&self) -> &str {
        self.time_bucket.as_deref().unwrap_or("monthly")
    }
}

impl StorageConfig {
    /// The active container's config, if `active-container` names one that actually exists in
    /// `containers`. A name set but not found logs a warning and falls back to `None` (→ default
    /// `<cwd>/.ekos` behavior) rather than erroring — consistent with `from_file_or_default`'s
    /// existing graceful-fallback convention for this crate's config loading.
    pub fn active_container(&self) -> Option<&StorageContainerConfig> {
        let name = self.active_container.as_ref()?;
        let found = self.containers.iter().find(|c| &c.name == name);
        if found.is_none() {
            tracing::warn!(
                "storage.active-container = \"{name}\" does not match any storage.containers \
                 entry; falling back to the default <workspace>/.ekos location"
            );
        }
        found
    }
}

/// RFC 0219: `[tickets]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TicketsConfig {
    /// Issue-tracker project keys (`IDEMPIERE` for `IDEMPIERE-6203`). Exact keys only — a generic
    /// `ABC-123` pattern would also match `UTF-8`. Empty: commits are not linked to tickets.
    #[serde(default)]
    pub keys: Vec<String>,
}

/// RFC 0214: `[docs-estate]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocsEstateConfig {
    /// Source or database name → SPDX licence id, or `none` to leave its text out. Overrides the
    /// licence file found at a source's root; a database has none, so its text (comments, check
    /// expressions, routine conditions) is left out unless named here.
    #[serde(default)]
    pub licences: std::collections::BTreeMap<String, String>,
    /// The most tables one ER diagram draws (default 30); the most connected are drawn.
    #[serde(default)]
    pub max_er_tables: Option<usize>,
    /// Tables and views that are not part of the documented estate, by name: `*` matches any
    /// run of characters, case is ignored, quotes are dropped (`iceberg.*` leaves out every
    /// `"iceberg"."bronze_public"."film"`). For the tables a pipeline writes, compiled from its own
    /// SQL: they are the target, documented by its generator, not the source.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// RFC 0292: `[docs]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocsConfig {
    /// Owner shown on each page of `--layout data-project`: an artifact id (`DM-SRC-LOG`) or an
    /// owner role (`Data Architect`) → a person or team. Unnamed artifacts show their role.
    #[serde(default)]
    pub owners: std::collections::BTreeMap<String, String>,
    /// RFC 0297: `[docs.twin]` — where the machine-readable twin (`_model/`) goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin: Option<DocsTwinConfig>,
    /// RFC 0298: `[docs.readability]` — thresholds and severities of `ekos docs check
    /// --readability`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readability: Option<DocsReadabilityConfig>,
    /// RFC 0298: `[docs.reader]` — the reader layer (`guide/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader: Option<DocsReaderConfig>,
}

/// RFC 0298: `[docs.reader]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocsReaderConfig {
    /// Tables that are always core entities (tier 1), whatever their score.
    #[serde(default)]
    pub core: Vec<String>,
    /// How many core entities the guide describes (default 40).
    #[serde(default)]
    pub core_size: Option<usize>,
}

/// RFC 0298: `[docs.readability]`. Every threshold left out keeps the RFC's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocsReadabilityConfig {
    /// R1: words the opening paragraph needs (default 8).
    #[serde(default)]
    pub lead_words: Option<usize>,
    /// R5: more than this many items rendered the same way must be summarised (default 5).
    #[serde(default)]
    pub repeat: Option<usize>,
    /// R9: a table column empty in at least this % of its rows is dropped (default 90).
    #[serde(default)]
    pub empty_column_pct: Option<usize>,
    /// R11: words on a guide page (default 1200, about 5 minutes).
    #[serde(default)]
    pub guide_words: Option<usize>,
    /// R11: columns of a table (default 7).
    #[serde(default)]
    pub table_columns: Option<usize>,
    /// R11: rows of a table on a guide page (default 40).
    #[serde(default)]
    pub table_rows: Option<usize>,
    /// R12: nodes of a guide diagram (default 9).
    #[serde(default)]
    pub guide_diagram_nodes: Option<usize>,
    /// R12: nodes of a reference diagram (default 25).
    #[serde(default)]
    pub reference_diagram_nodes: Option<usize>,
    /// R13: rows above which a one-value column becomes a banner (default 5).
    #[serde(default)]
    pub banner_rows: Option<usize>,
    /// R14: identifier tokens in guide prose, % (default 15).
    #[serde(default)]
    pub identifier_pct: Option<usize>,
    /// Rule (`R1`…`R15`) → `off`, `warn` or `fail`. Unnamed rules warn; `--strict` fails them.
    #[serde(default)]
    pub severity: std::collections::BTreeMap<String, String>,
}

/// RFC 0297: `[docs.twin]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DocsTwinConfig {
    /// `repo`: `_model/` is written beside the pages and stays in the repository (publishers skip
    /// it); `wiki`: publishers attach it to the wiki; `both`; `none`: not written. Must be chosen
    /// before `--layout data-project` runs: nothing leaves the repository before then.
    pub publish: TwinPublish,
}

/// RFC 0297: where the twin goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TwinPublish {
    Repo,
    Wiki,
    Both,
    None,
}

impl TwinPublish {
    pub const ALL: [TwinPublish; 4] = [Self::Repo, Self::Wiki, Self::Both, Self::None];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Wiki => "wiki",
            Self::Both => "both",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// What the choice does, in words (the prompt and the console show it).
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Repo => {
                "write _model/ beside the pages; it stays in the repository and no wiki receives it"
            }
            Self::Wiki => "write _model/ and let the publishers attach it to the wiki",
            Self::Both => "write _model/, keep it in the repository and attach it to the wiki",
            Self::None => "write no _model/; `ekos docs check` then checks ledger drift only",
        }
    }

    /// `_model/` is written.
    pub fn writes(self) -> bool {
        self != Self::None
    }

    /// The publishers attach `_model/`.
    pub fn to_wiki(self) -> bool {
        matches!(self, Self::Wiki | Self::Both)
    }
}

/// RFC 0253: `[ocr]` — local OCR (Tesseract). Never a remote model: images stay on the machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct OcrConfig {
    /// Tesseract language packs, `+`-joined (default `eng+rus+srp`). Packs that are not installed
    /// are dropped with a warning; the build never fails over a missing pack.
    #[serde(default = "default_ocr_languages")]
    pub languages: String,
    /// Read standalone image files (PNG, JPEG, TIFF, WebP) in the observed tree as documents.
    /// Default off: a repository's images are mostly icons and screenshots, and OCR on every build
    /// is slow. The inbox (RFC 0253) reads images whatever this says. Images embedded in
    /// PDF/DOCX/PPTX are read either way.
    #[serde(default)]
    pub images: bool,
}

fn default_ocr_languages() -> String {
    "eng+rus+srp".into()
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            languages: default_ocr_languages(),
            images: false,
        }
    }
}

/// RFC 0254: one `[[questions.owners]]` rule: a table / `table.column` name or `*` glob, and the
/// people (console user names or e-mail addresses) who know it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct QuestionOwner {
    pub pattern: String,
    pub people: Vec<String>,
}

/// RFC 0254: `[questions]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct QuestionsConfig {
    /// Derive open questions at `ekos commit` (default on; deterministic, no model call).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Who knows which tables, strongest signal first.
    #[serde(default)]
    pub owners: Vec<QuestionOwner>,
    /// Asked when no owner or code author is known.
    #[serde(default)]
    pub reviewers: Vec<String>,
    /// At most this many questions per person per digest (default 5).
    #[serde(default = "default_per_person")]
    pub per_person_per_day: usize,
    /// Values shown when a person reveals a question's unexplained values (default 10).
    #[serde(default = "default_reveal_top")]
    pub reveal_top: usize,
    /// A value held by fewer rows is shown as `<N rows` without the value (default 5).
    #[serde(default = "default_min_cell")]
    pub min_cell: i64,
}

fn default_per_person() -> usize {
    5
}

fn default_reveal_top() -> usize {
    10
}

fn default_min_cell() -> i64 {
    5
}

impl Default for QuestionsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            owners: Vec::new(),
            reviewers: Vec::new(),
            per_person_per_day: default_per_person(),
            reveal_top: default_reveal_top(),
            min_cell: default_min_cell(),
        }
    }
}

/// RFC 0254: `[code-vs-data]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CodeVsDataConfig {
    /// Share of a column's rows an enumeration leaves unhandled before it is a finding (0.01).
    #[serde(default = "default_min_share")]
    pub min_share: f64,
}

fn default_min_share() -> f64 {
    0.01
}

impl Default for CodeVsDataConfig {
    fn default() -> Self {
        Self {
            min_share: default_min_share(),
        }
    }
}

/// RFC 0254: `[probe]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProbeConfig {
    /// Offer `ekos_probe` over MCP (default off: it queries the live databases).
    #[serde(default)]
    pub mcp: bool,
    /// Refuse a probe on a table with more rows than this, by the catalog's estimate (5,000,000).
    #[serde(default = "default_probe_rows")]
    pub max_rows: i64,
    /// Probes per day for the project, counted before each runs (default 200).
    #[serde(default = "default_probe_calls")]
    pub daily_calls: u32,
    /// A value held by fewer rows is shown as `<N rows` without the value (default 5).
    #[serde(default = "default_min_cell")]
    pub min_cell: i64,
}

fn default_probe_rows() -> i64 {
    5_000_000
}

fn default_probe_calls() -> u32 {
    200
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            mcp: false,
            max_rows: default_probe_rows(),
            daily_calls: default_probe_calls(),
            min_cell: default_min_cell(),
        }
    }
}

/// RFC 0256: `[interaction]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct InteractionConfig {
    /// How many leading directories of a source file make one application component (default 1:
    /// `org.adempiere.base/src/…` → `org.adempiere.base`).
    #[serde(default = "default_component_depth")]
    pub component_depth: usize,
    /// How database role names are kept: `names` (default), `hashed` (salted with the project
    /// salt; two roles stay distinct) or `off` (no observed access is read).
    #[serde(default)]
    pub roles: RoleNames,
    /// A declared write never observed is reported only when the observation window is longer
    /// than this many days (default 30) and the view was not truncated.
    #[serde(default = "default_quiet_after")]
    pub quiet_after_days: u32,
}

fn default_component_depth() -> usize {
    1
}

fn default_quiet_after() -> u32 {
    30
}

impl Default for InteractionConfig {
    fn default() -> Self {
        Self {
            component_depth: default_component_depth(),
            roles: RoleNames::default(),
            quiet_after_days: default_quiet_after(),
        }
    }
}

/// RFC 0256 §3.2: how a database role's name is kept.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum RoleNames {
    #[default]
    Names,
    Hashed,
    Off,
}

/// RFC 0253: `[testimony]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TestimonyConfig {
    /// People (console user names) whose saved testimony also records their review decision on
    /// the item it answers (RFC 0253 §3.7). Empty: testimony is evidence only.
    #[serde(default)]
    pub decides_for: Vec<String>,
}

/// RFC 0253: `[inbox]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct InboxConfig {
    /// The most rows of each spreadsheet sheet (XLSX) or CSV file read as text (default 200).
    #[serde(default = "default_sheet_rows")]
    pub sheet_rows: usize,
    /// Every intake waits for a writer's `ekos inbox accept`, whoever sent it (default: only
    /// material from people without the write role waits — the console decides that).
    #[serde(default)]
    pub require_accept: bool,
    /// Hosts a link may be fetched from although they resolve to a private address (an internal
    /// Confluence). Loopback, private and link-local addresses are refused otherwise.
    #[serde(default)]
    pub allow_hosts: Vec<String>,
    /// Largest file accepted, in megabytes (default 25).
    #[serde(default = "default_max_mb")]
    pub max_file_mb: u64,
}

fn default_max_mb() -> u64 {
    25
}

fn default_sheet_rows() -> usize {
    200
}

impl Default for InboxConfig {
    fn default() -> Self {
        Self {
            sheet_rows: default_sheet_rows(),
            require_accept: false,
            allow_hosts: Vec::new(),
            max_file_mb: default_max_mb(),
        }
    }
}

/// RFC 0213: `[review]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ReviewConfig {
    #[serde(default)]
    pub scope: ReviewScopeConfig,
}

/// RFC 0213: `[review.scope]` — table classes by name, first match wins. Unset fields keep the
/// built-in defaults (`T_*` transient, `I_*` import, `*_Trl` translation, `*Log*` log, `AD_*`
/// config; transient, import and log proposed out of scope).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ReviewScopeConfig {
    /// Rules tried before the built-in ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ScopeClassRule>,
    /// Replace the built-in rules instead of extending them.
    #[serde(default)]
    pub replace_defaults: bool,
    /// Classes proposed out of scope; unset keeps the built-in list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_out: Option<Vec<String>>,
}

/// One `[[review.scope.classes]]` rule: `*` matches any run of characters, case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopeClassRule {
    pub pattern: String,
    pub class: String,
}

/// RFC 0211: one live database whose catalog `ekos build` reads, read-only.
///
/// The password is named by an environment variable; the value is never in this file, the ledger
/// or a log (RFC 0154's rule, as for `[migrate]` connections).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DatabaseConfig {
    /// Unique in the project; `[a-z0-9][a-z0-9_-]{0,62}`. It keys the database's objects.
    pub name: String,
    pub kind: DatabaseKind,
    /// Easy Connect string: `host:port/service`. Every kind but `duckdb` needs it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub connect: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// The environment variable holding the password. Every kind but `duckdb` needs it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password_env: String,
    /// RFC 0259 D5, kind `duckdb` only: the database file, relative to the workspace root or
    /// absolute. It is opened read-only and never written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<std::path::PathBuf>,
    /// The schemas (owners) to read, as the dictionary spells them (`ADEMPIERE`).
    pub owners: Vec<String>,
    /// How much `ekos build` may measure (RFC 0211 §3.4), for every kind. `p0` (default) reads
    /// the optimizer's statistics only; `p1` counts each table's rows; `p2` scans each table once
    /// for exact null counts, number and date bounds and text lengths. No tier stores a text value.
    /// ClickHouse scans only engines that store their own rows (`*MergeTree`, `Memory`, `Log`).
    #[serde(default)]
    pub profile: DatabaseProfile,
    /// RFC 0212: also read the application dictionary's table flags (`idempiere`: whether users
    /// may delete a table's rows and whether deletes are change-logged) and, RFC 0256, its
    /// processes (`AD_Process`, `AD_Scheduler`). Oracle and PostgreSQL. Off by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictionary: Option<DatabaseDictionary>,
}

/// RFC 0259 D5: a `duckdb` database is a file (`path`, nothing else); every other kind is a
/// server (`connect` and `password-env`, no `path`).
fn check_database_location(d: &DatabaseConfig) -> anyhow::Result<()> {
    if d.kind == DatabaseKind::Duckdb {
        if d.path.as_ref().is_none_or(|p| p.as_os_str().is_empty()) {
            anyhow::bail!("[[databases]] {:?}: a duckdb database needs `path`", d.name);
        }
        if !d.connect.is_empty() || !d.password_env.is_empty() || !d.user.is_empty() {
            anyhow::bail!(
                "[[databases]] {:?}: a duckdb database is a file — give `path`, not `connect`, \
                 `user` or `password-env`",
                d.name
            );
        }
        return Ok(());
    }
    if d.path.is_some() {
        anyhow::bail!(
            "[[databases]] {:?}: `path` is for duckdb databases; a {} database takes `connect`",
            d.name,
            d.kind.as_str()
        );
    }
    if d.connect.is_empty() || d.password_env.is_empty() {
        anyhow::bail!(
            "[[databases]] {:?}: a {} database needs `connect` and `password-env`",
            d.name,
            d.kind.as_str()
        );
    }
    Ok(())
}

/// RFC 0212 §3.3: which application dictionary `[[databases]] dictionary` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseDictionary {
    /// iDempiere / ADempiere: `AD_Table.IsDeleteable`, `IsChangeLog`.
    Idempiere,
}

/// RFC 0211 / 0235: which engine a `[[databases]]` entry is, and so how `connect` and `owners`
/// read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseKind {
    /// `connect` is Easy Connect (`host:port/service`), `owners` are schemas.
    Oracle,
    /// `connect` is `host[:port]/database`, `owners` are schemas.
    Postgres,
    /// `connect` is `http[s]://host[:port]`, `owners` are databases.
    Clickhouse,
    /// RFC 0252 §3.5: `connect` is `host[:port]/database`, `owners` are schemas.
    Sqlserver,
    /// RFC 0252 §3.5: `connect` is `host[:port]/database@server` (Informix Client SDK) or
    /// `drda://host[:port]/database` (IBM Data Server Driver), `owners` are table owners.
    Informix,
    /// RFC 0259 D5: a DuckDB file named by `path` (no `connect`, no user, no password), opened
    /// read-only; `owners` are its schemas (`main`, `gold`).
    Duckdb,
    /// RFC 0323: MySQL or MariaDB (told apart by the server's version); `connect` is
    /// `host[:port]`, `owners` are databases.
    #[serde(alias = "mariadb")]
    Mysql,
}

impl DatabaseKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Oracle => "oracle",
            Self::Postgres => "postgres",
            Self::Clickhouse => "clickhouse",
            Self::Sqlserver => "sqlserver",
            Self::Informix => "informix",
            Self::Duckdb => "duckdb",
            Self::Mysql => "mysql",
        }
    }
}

/// RFC 0211 §3.4 profile tiers, in increasing cost.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseProfile {
    #[default]
    P0,
    P1,
    P2,
}

/// RFC 0178 Part 2: one named input of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceConfig {
    /// Unique in the project; `[a-z0-9][a-z0-9_-]{0,62}`. It keys the source's objects, so
    /// renaming a source gives its objects new ids.
    pub name: String,
    #[serde(default)]
    pub kind: SourceKind,
    /// Absolute, or relative to the workspace root.
    pub path: PathBuf,
}

/// What a source is declared to be. Both kinds are local directories; `git` additionally states
/// that commit history is expected, so a missing `.git` can be reported instead of silently
/// yielding no commits.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    #[default]
    Dir,
    Git,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dir => "dir",
            Self::Git => "git",
        }
    }
}

/// One directory `ekos build` observes, with the key its objects are told apart by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserveBase {
    pub path: PathBuf,
    /// The qualifier hashed into ids and written as an artifact's `project` field (RFC 0044 /
    /// 0079): a source's name, or for an unnamed `[observe] paths` entry its path relative to
    /// the workspace. Empty for the workspace root itself.
    pub key: String,
    /// The `[[sources]]` name, when this base is a named source.
    pub source: Option<String>,
}

/// A tenant, project or source name: `[a-z0-9][a-z0-9_-]{0,62}`.
pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && name.len() <= 63
}

/// RFC 0178: a project in the EKOS home, `<home>/data/<tenant>/<project>/`. Its config is
/// `ekos.toml` there and its state — what `.ekos/` is for an in-tree workspace — is `state/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLocation {
    pub home: PathBuf,
    pub tenant: String,
    pub project: String,
}

impl ProjectLocation {
    /// `<home>/data/<tenant>/<project>`.
    pub fn dir(&self) -> PathBuf {
        self.home
            .join("data")
            .join(&self.tenant)
            .join(&self.project)
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir().join("ekos.toml")
    }

    pub fn state_dir(&self) -> PathBuf {
        self.dir().join("state")
    }

    /// Default destination of generated files (docs, dbt models, eval reports).
    pub fn out_dir(&self) -> PathBuf {
        self.dir().join("out")
    }
}

#[allow(clippy::derivable_impls)]
impl Default for EkosConfig {
    fn default() -> Self {
        Self {
            workspace: WorkspaceConfig::default(),
            observe: ObserveConfig::default(),
            llm: LlmConfig::default(),
            ai: AiConfig::default(),
            document_semantics: DocumentSemanticsConfig::default(),
            architecture_reasoning: ArchitectureReasoningConfig::default(),
            llm_description: LlmDescriptionConfig::default(),
            binary_reconstruction: BinaryReconstructionConfig::default(),
            embeddings: EmbeddingsConfig::default(),
            marketing: MarketingConfig::default(),
            recover: RecoverConfig::default(),
            security: SecurityConfig::default(),
            clickhouse: ClickHouseConfig::default(),
            architecture: ArchitectureConfig::default(),
            storage: StorageConfig::default(),
            retrieval: RetrievalConfig::default(),
            session_memory: SessionMemoryConfig::default(),
            migrate: MigrateConfig::default(),
            semantics: SemanticsConfig::default(),
            freshness: FreshnessConfig::default(),
            conflicts: ConflictsConfig::default(),
            xref: XrefConfig::default(),
            rdf: RdfConfig::default(),
            sql_generate: SqlGenerateConfig::default(),
            tickets: TicketsConfig::default(),
            review: ReviewConfig::default(),
            docs_estate: DocsEstateConfig::default(),
            docs: DocsConfig::default(),
            ocr: OcrConfig::default(),
            inbox: InboxConfig::default(),
            questions: QuestionsConfig::default(),
            code_vs_data: CodeVsDataConfig::default(),
            testimony: TestimonyConfig::default(),
            probe: ProbeConfig::default(),
            interaction: InteractionConfig::default(),
            sources: Vec::new(),
            databases: Vec::new(),
            extensions: std::collections::BTreeMap::new(),
            location: None,
            read_scope: None,
        }
    }
}

impl EkosConfig {
    /// RFC 0191: the `[extensions.<name>]` table, parsed as the extension's own settings type.
    /// `None` when the project has no such table; an error names the table when it does not
    /// match `T`.
    pub fn extension_settings<T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
    ) -> anyhow::Result<Option<T>> {
        self.extensions
            .get(name)
            .map(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| anyhow::anyhow!("[extensions.{name}] in ekos.toml: {e}"))
            })
            .transpose()
    }

    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("cannot read {}: {}", path.display(), e))?;
        let config: Self =
            toml::from_str(&content).map_err(|e| anyhow::anyhow!("invalid ekos.toml: {}", e))?;
        config.check_sources()?;
        Ok(config)
    }

    /// Keys in `content` that no setting reads — a typo, or a key of another version — as dotted
    /// paths (`recover.sql.dialect-rules.0.pattern`). A section that denies unknown fields already
    /// fails to parse on one; this finds them in the sections that accept and ignore them. Empty
    /// when the text does not parse (the parse error says more).
    pub fn unknown_keys(content: &str) -> Vec<String> {
        let mut out = Vec::new();
        let de = toml::Deserializer::new(content);
        let parsed: Result<Self, _> =
            serde_ignored::deserialize(de, |path| out.push(path.to_string()));
        if parsed.is_err() {
            return Vec::new();
        }
        out
    }

    /// The config at `path` for a command: the file's settings, or the defaults when there is no
    /// file. A file that does not parse is an error naming it — never silently the defaults,
    /// which ran a whole pipeline without its databases or dialect rules. Keys nothing reads are
    /// returned beside it, for the caller to say.
    pub fn load(path: &Path) -> anyhow::Result<(Self, Vec<String>)> {
        if !path.exists() {
            return Ok((Self::default(), Vec::new()));
        }
        let config = Self::from_file(path).map_err(|e| {
            anyhow::anyhow!(
                "{} is not valid: {e}\n(check it with `ekos config validate`)",
                path.display()
            )
        })?;
        let unknown = std::fs::read_to_string(path)
            .map(|c| Self::unknown_keys(&c))
            .unwrap_or_default();
        Ok((config, unknown))
    }

    /// The config at `path`, or the defaults when it is missing **or invalid** (logged). For
    /// tools that must start whatever the file says; a command uses [`EkosConfig::load`].
    pub fn from_file_or_default(path: &Path) -> Self {
        if path.exists() {
            match Self::from_file(path) {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!("failed to load config, using defaults: {e}");
                    Self::default()
                }
            }
        } else {
            Self::default()
        }
    }

    /// Absolute path to the .ekos/ metadata directory — the whole artifact/ledger/facts tree
    /// hangs off this one path. RFC 0111 groundwork: when `[storage] active-container` names a
    /// configured container, that container's folder is used directly as this root instead of
    /// `<cwd>/.ekos`, so the entire storage tree (artifacts, SQLite ledger or fact-engine facts)
    /// lives under the configured container folder. No `[storage]` section, or an unmatched
    /// `active-container`, behaves exactly as before this field existed.
    pub fn ekos_dir(&self, cwd: &Path) -> PathBuf {
        if let Some(location) = &self.location {
            return location.state_dir();
        }
        if let Some(container) = self.storage.active_container() {
            return container.path.clone();
        }
        cwd.join(".ekos")
    }

    /// `[[sources]]` names are valid and unique, and no two sources name the same directory.
    pub fn check_sources(&self) -> anyhow::Result<()> {
        let mut names = std::collections::BTreeSet::new();
        let mut paths = std::collections::BTreeSet::new();
        for s in &self.sources {
            if !is_valid_name(&s.name) {
                anyhow::bail!(
                    "[[sources]] name {:?}: use lowercase letters, digits, `-` and `_`, starting \
                     with a letter or digit, at most 63 characters",
                    s.name
                );
            }
            if !names.insert(s.name.as_str()) {
                anyhow::bail!("[[sources]] name {:?} is used twice", s.name);
            }
            if !paths.insert(s.path.as_path()) {
                anyhow::bail!("[[sources]] path {} is listed twice", s.path.display());
            }
        }
        // RFC 0211: a database's name keys its objects as a source's does, so the two share one
        // namespace.
        for d in &self.databases {
            if !is_valid_name(&d.name) {
                anyhow::bail!(
                    "[[databases]] name {:?}: use lowercase letters, digits, `-` and `_`, starting \
                     with a letter or digit, at most 63 characters",
                    d.name
                );
            }
            if !names.insert(d.name.as_str()) {
                anyhow::bail!("[[databases]] name {:?} is already used", d.name);
            }
            if d.owners.is_empty() {
                anyhow::bail!("[[databases]] {:?} lists no owners to read", d.name);
            }
            check_database_location(d)?;
            // RFC 0235 / 0256: the application dictionary is read on Oracle and PostgreSQL (where
            // iDempiere runs); refused rather than silently ignored for the other kinds. Profiles
            // are read for every kind (RFC 0252).
            if !matches!(d.kind, DatabaseKind::Oracle | DatabaseKind::Postgres)
                && d.dictionary.is_some()
            {
                anyhow::bail!(
                    "[[databases]] {:?}: an application dictionary is read for oracle and postgres \
                     databases only",
                    d.name
                );
            }
        }
        Ok(())
    }

    /// The directories `ekos build` observes. With `[[sources]]`, one per source, keyed by its
    /// name; otherwise the `[observe] paths` entries (the workspace root when there are none),
    /// keyed by their path relative to the workspace — the rule every stage must share.
    pub fn observe_bases(&self, cwd: &Path) -> Vec<ObserveBase> {
        if !self.sources.is_empty() {
            return self
                .sources
                .iter()
                .map(|s| ObserveBase {
                    path: cwd.join(&s.path),
                    key: s.name.clone(),
                    source: Some(s.name.clone()),
                })
                .collect();
        }
        let unnamed = |path: PathBuf| ObserveBase {
            key: ekos_common::project::project_key_for_base(&path, cwd),
            path,
            source: None,
        };
        if self.observe.paths.is_empty() {
            vec![unnamed(cwd.to_path_buf())]
        } else {
            self.observe
                .paths
                .iter()
                .map(|p| unnamed(cwd.join(p)))
                .collect()
        }
    }

    /// Where a command writes generated files when no `--output` is given: the working directory,
    /// or with a project (RFC 0178) its `out/` directory, so nothing lands in a source tree.
    pub fn output_base(&self, cwd: &Path) -> PathBuf {
        match &self.location {
            Some(location) => location.out_dir(),
            None => cwd.to_path_buf(),
        }
    }

    /// RFC 0043: the `[security]` config translated into the additive-only
    /// `ekos_common::redaction::RedactionConfig` every raw-content entry point
    /// (`build.rs`, `recover.rs`) checks before persisting anything.
    pub fn redaction_config(&self) -> ekos_common::redaction::RedactionConfig {
        ekos_common::redaction::RedactionConfig {
            extra_patterns: self
                .security
                .extra_patterns
                .iter()
                .map(|p| (p.label.clone(), p.regex.clone()))
                .collect(),
            extra_excluded_globs: self.security.extra_excluded_globs.clone(),
        }
    }

    /// Absolute path to the artifact cache.
    pub fn artifact_dir(&self, cwd: &Path) -> PathBuf {
        self.ekos_dir(cwd).join("artifacts")
    }

    /// Absolute path to the directory holding the main ledger and any branches.
    pub fn ledger_dir(&self, cwd: &Path) -> PathBuf {
        self.ekos_dir(cwd).join("ledger")
    }

    /// Absolute path to the ledger database.
    pub fn ledger_path(&self, cwd: &Path) -> PathBuf {
        self.ledger_dir(cwd).join("ledger.db")
    }

    /// Absolute path to a named branch's ledger database (Phase 13).
    pub fn branch_ledger_path(&self, cwd: &Path, name: &str) -> PathBuf {
        self.ledger_dir(cwd).join(format!("{name}.db"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_nothing_reads_are_found_in_sections_that_ignore_them() {
        let text = r#"
[workspace]
root = "."
colour = "blue"

[[recover.sql.dialect-rules]]
path-glob = "sql/**"
pattern = "sql/**"
dialect = "postgres"
"#;
        let mut keys = EkosConfig::unknown_keys(text);
        keys.sort();
        assert_eq!(
            keys,
            ["recover.sql.dialect-rules.0.pattern", "workspace.colour"]
        );
        assert!(EkosConfig::unknown_keys("[workspace]\nroot = \".\"\n").is_empty());
        // Extension tables are free-form: never reported.
        assert!(EkosConfig::unknown_keys("[extensions.lakehouse]\nanything = 1\n").is_empty());
    }

    #[test]
    fn an_invalid_file_is_an_error_naming_it_never_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ekos.toml");
        std::fs::write(
            &path,
            "[[databases]]\nname = \"shop\"\nkind = \"postgres\"\nconnect = \"h:1/d\"\n",
        )
        .unwrap();
        let err = EkosConfig::load(&path).unwrap_err().to_string();
        assert!(
            err.contains("ekos.toml is not valid") && err.contains("ekos config validate"),
            "{err}"
        );
        let missing = dir.path().join("none.toml");
        assert!(EkosConfig::load(&missing).unwrap().0.databases.is_empty());
    }

    #[test]
    fn parse_minimal_config() {
        let toml = r#"
[workspace]
root = "/srv/enterprise"
log-level = "debug"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.workspace.root, PathBuf::from("/srv/enterprise"));
        assert_eq!(cfg.workspace.log_level, "debug");
    }

    #[test]
    fn default_config_is_valid() {
        let cfg = EkosConfig::default();
        assert_eq!(cfg.workspace.log_level, "info");
        assert!(!cfg.observe.ignore_patterns.is_empty());
    }

    /// RFC 0171: freshness is on by default (metadata only), and the section parses.
    #[test]
    fn freshness_defaults_on_and_parses() {
        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(cfg.freshness.enabled);
        assert_eq!(cfg.freshness.ttl_seconds, 30);
        let cfg: EkosConfig =
            toml::from_str("[freshness]\nenabled = false\nttl-seconds = 5\n").unwrap();
        assert!(!cfg.freshness.enabled);
        assert_eq!(cfg.freshness.ttl_seconds, 5);
        assert!(toml::from_str::<EkosConfig>("[freshness]\nttl = 5\n").is_err());
        // RFC 0172: conflicts are on by default too.
        assert!(EkosConfig::default().conflicts.enabled);
        let cfg: EkosConfig = toml::from_str("[conflicts]\nenabled = false\n").unwrap();
        assert!(!cfg.conflicts.enabled);
        // RFC 0233: the integrity index is on by default; severities parse as a table.
        assert!(EkosConfig::default().xref.enabled);
        let cfg: EkosConfig = toml::from_str(
            "[xref]\nmin-confidence = 0.5\n[xref.severity]\nAmbiguousReference = \"info\"\n",
        )
        .unwrap();
        assert_eq!(cfg.xref.min_confidence, 0.5);
        assert_eq!(cfg.xref.severity["AmbiguousReference"], "info");
    }

    #[test]
    fn review_scope_rules_parse_and_reject_unknown_keys() {
        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(cfg.review.scope.classes.is_empty());
        assert!(cfg.review.scope.default_out.is_none());
        let cfg: EkosConfig = toml::from_str(
            "[review.scope]\ndefault-out = [\"log\"]\nreplace-defaults = true\n\n\
             [[review.scope.classes]]\npattern = \"HR_*\"\nclass = \"personnel\"\n",
        )
        .unwrap();
        assert!(cfg.review.scope.replace_defaults);
        assert_eq!(
            cfg.review.scope.default_out.as_deref(),
            Some(&["log".to_string()][..])
        );
        assert_eq!(cfg.review.scope.classes[0].class, "personnel");
        assert!(toml::from_str::<EkosConfig>("[review.scope]\nrules = []\n").is_err());
    }

    /// RFC 0026: document-semantics extraction is opt-in, so a config that never
    /// mentions it must leave the pass disabled.
    #[test]
    fn document_semantics_defaults_to_disabled() {
        assert!(!EkosConfig::default().document_semantics.enabled);
        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(!cfg.document_semantics.enabled);
        assert!(cfg.document_semantics.max_sections.is_none());
    }

    #[test]
    fn document_semantics_parses_from_kebab_case_table() {
        let toml = r#"
[document-semantics]
enabled = true
max-sections = 500
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert!(cfg.document_semantics.enabled);
        assert_eq!(cfg.document_semantics.max_sections, Some(500));
    }

    /// RFC 0088: LLM-backed compile-time descriptions are opt-in, and default to the cheaper
    /// `"modules"` scope rather than `"all"` even once enabled — the whole point being that
    /// turning this on once must never silently commit a workspace to the ~5x larger per-symbol
    /// spend without a second, explicit `scope = "all"` choice.
    #[test]
    fn llm_description_defaults_to_disabled_at_modules_scope() {
        let cfg = EkosConfig::default();
        assert!(!cfg.llm_description.enabled);
        assert_eq!(cfg.llm_description.scope, DescriptionScope::Modules);
        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(!cfg.llm_description.enabled);
        assert_eq!(cfg.llm_description.scope, DescriptionScope::Modules);
    }

    #[test]
    fn llm_description_parses_from_kebab_case_table() {
        let toml = r#"
[llm-description]
enabled = true
scope = "all"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert!(cfg.llm_description.enabled);
        assert_eq!(cfg.llm_description.scope, DescriptionScope::All);
    }

    /// RFC 0027: publishing is off unless a config explicitly opts in, even if the
    /// `[marketing]` table is entirely absent from `ekos.toml`.
    #[test]
    fn marketing_defaults_to_disabled_with_sensible_defaults() {
        let cfg = EkosConfig::default();
        assert!(!cfg.marketing.twitter.enabled);
        assert!(!cfg.marketing.twitter.dry_run);
        assert_eq!(cfg.marketing.github, "https://github.com/alexeyban/EKOS");
        assert_eq!(cfg.marketing.hashtags, vec!["Rust", "AI", "MCP"]);

        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(!cfg.marketing.twitter.enabled);
    }

    /// RFC 0031: omitting `[recover.sql]` entirely must preserve pre-RFC-0031 behavior —
    /// every `.sql` file parsed as generic/ANSI, no dialect rules.
    #[test]
    fn sql_recover_defaults_to_generic_with_no_rules() {
        let cfg = EkosConfig::default();
        assert_eq!(cfg.recover.sql.default_dialect, "generic");
        assert!(cfg.recover.sql.dialect_rules.is_empty());

        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert_eq!(cfg.recover.sql.default_dialect, "generic");
        assert!(cfg.recover.sql.dialect_rules.is_empty());
    }

    #[test]
    fn sql_recover_parses_dialect_rules_from_kebab_case_table() {
        let toml = r#"
[recover.sql]
default-dialect = "generic"

[[recover.sql.dialect-rules]]
path-glob = "**/mysql/**/*.sql"
dialect = "mysql"

[[recover.sql.dialect-rules]]
path-glob = "**/postgres/**/*.sql"
dialect = "postgres"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.recover.sql.default_dialect, "generic");
        assert_eq!(cfg.recover.sql.dialect_rules.len(), 2);
        assert_eq!(
            cfg.recover.sql.dialect_rules[0].path_glob,
            "**/mysql/**/*.sql"
        );
        assert_eq!(cfg.recover.sql.dialect_rules[0].dialect, "mysql");
        assert_eq!(cfg.recover.sql.dialect_rules[1].dialect, "postgres");
    }

    /// RFC 0056: MCP exposure of the live ClickHouse query tool is off unless a config
    /// explicitly opts in, even if the `[clickhouse]` table is entirely absent from `ekos.toml`.
    #[test]
    fn clickhouse_mcp_query_defaults_to_disabled() {
        assert!(!EkosConfig::default().clickhouse.enable_mcp_query);
        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(!cfg.clickhouse.enable_mcp_query);
    }

    #[test]
    fn clickhouse_mcp_query_parses_from_kebab_case_table() {
        let cfg: EkosConfig = toml::from_str("[clickhouse]\nenable-mcp-query = true\n").unwrap();
        assert!(cfg.clickhouse.enable_mcp_query);
    }

    /// RFC 0083: omitting `[architecture.system-decomposition]` entirely must preserve the pure
    /// convention-based behavior — no overrides, matching every other opt-in-table pattern above.
    #[test]
    fn system_decomposition_defaults_to_no_overrides() {
        let cfg = EkosConfig::default();
        assert!(cfg.architecture.system_decomposition.overrides.is_empty());

        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert!(cfg.architecture.system_decomposition.overrides.is_empty());
    }

    #[test]
    fn system_decomposition_parses_overrides_from_kebab_case_table() {
        let toml = r#"
[[architecture.system-decomposition.overrides]]
path-glob = "vendor/**/*.rs"
layer = "frontend"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.architecture.system_decomposition.overrides.len(), 1);
        assert_eq!(
            cfg.architecture.system_decomposition.overrides[0].path_glob,
            "vendor/**/*.rs"
        );
        assert_eq!(
            cfg.architecture.system_decomposition.overrides[0].layer,
            "frontend"
        );
    }

    #[test]
    fn marketing_parses_from_kebab_case_table() {
        let toml = r#"
[marketing]
github = "https://github.com/example/repo"
hashtags = ["Foo", "Bar"]

[marketing.twitter]
enabled = true
dry-run = true
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert!(cfg.marketing.twitter.enabled);
        assert!(cfg.marketing.twitter.dry_run);
        assert_eq!(cfg.marketing.github, "https://github.com/example/repo");
        assert_eq!(cfg.marketing.hashtags, vec!["Foo", "Bar"]);
    }

    /// RFC 0111 groundwork: no `[storage]` section at all must leave `ekos_dir` byte-identical to
    /// its pre-existing behavior — the whole point of defaulting `active-container` to `None`.
    #[test]
    fn storage_defaults_to_no_container_redirect() {
        let cfg = EkosConfig::default();
        assert!(cfg.storage.active_container.is_none());
        assert!(cfg.storage.containers.is_empty());
        let cwd = PathBuf::from("/workspace");
        assert_eq!(cfg.ekos_dir(&cwd), cwd.join(".ekos"));

        let cfg: EkosConfig = toml::from_str("[workspace]\n").unwrap();
        assert_eq!(cfg.ekos_dir(&cwd), cwd.join(".ekos"));
    }

    #[test]
    fn storage_parses_containers_from_kebab_case_table() {
        let toml = r#"
[storage]
active-container = "container-a"

[[storage.containers]]
name = "container-a"
path = "/tmp/ekos-containers/a"

[[storage.containers]]
name = "container-b"
path = "/tmp/ekos-containers/b"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.storage.active_container.as_deref(), Some("container-a"));
        assert_eq!(cfg.storage.containers.len(), 2);
        assert_eq!(cfg.storage.containers[0].name, "container-a");
        assert_eq!(
            cfg.storage.containers[0].path,
            PathBuf::from("/tmp/ekos-containers/a")
        );
    }

    /// RFC 0235: PostgreSQL and ClickHouse databases parse; the dictionary is read on Oracle and
    /// (RFC 0256) PostgreSQL, where iDempiere runs, and refused for the others. Profiles are read
    /// for every kind (RFC 0252).
    #[test]
    fn postgres_and_clickhouse_databases_parse_without_oracle_only_settings() {
        for (kind, connect) in [
            ("postgres", "db.local:5432/shop"),
            ("clickhouse", "https://ch.local:8443"),
            ("sqlserver", "mssql.local:1433/shop"),
            ("informix", "ifx.local:9088/stores@ol_ifx"),
        ] {
            let db = format!(
                "[[databases]]\nname = \"wh\"\nkind = \"{kind}\"\nconnect = \"{connect}\"\n\
                 user = \"ro\"\npassword-env = \"WH_PW\"\nowners = [\"public\"]\n"
            );
            let cfg: EkosConfig = toml::from_str(&db).unwrap();
            cfg.check_sources().unwrap();
            assert_eq!(cfg.databases[0].kind.as_str(), kind);
            let c: EkosConfig =
                toml::from_str(&format!("{db}dictionary = \"idempiere\"\n")).unwrap();
            if kind == "postgres" {
                c.check_sources().unwrap();
                assert_eq!(
                    c.databases[0].dictionary,
                    Some(DatabaseDictionary::Idempiere)
                );
            } else {
                let err = c.check_sources().unwrap_err().to_string();
                assert!(
                    err.contains("oracle and postgres databases only"),
                    "{kind}: {err}"
                );
            }
            for tier in ["p1", "p2"] {
                let c: EkosConfig = toml::from_str(&format!("{db}profile = \"{tier}\"\n")).unwrap();
                c.check_sources().unwrap();
            }
        }
    }

    /// RFC 0259 D5: a duckdb database is a file — `path`, no connection or password; a server
    /// kind refuses `path` and still needs `connect` and `password-env`.
    #[test]
    fn a_duckdb_database_is_a_path() {
        let db = "[[databases]]\nname = \"marts\"\nkind = \"duckdb\"\npath = \"marts/marts.duckdb\"\n\
                  owners = [\"gold\"]\nprofile = \"p2\"\n";
        let cfg: EkosConfig = toml::from_str(db).unwrap();
        cfg.check_sources().unwrap();
        assert_eq!(cfg.databases[0].kind, DatabaseKind::Duckdb);
        assert_eq!(
            cfg.databases[0].path.as_deref(),
            Some(std::path::Path::new("marts/marts.duckdb"))
        );
        let err = |toml: &str| {
            toml::from_str::<EkosConfig>(toml)
                .unwrap()
                .check_sources()
                .unwrap_err()
                .to_string()
        };
        assert!(err(&db.replace("path = \"marts/marts.duckdb\"\n", "")).contains("needs `path`"));
        assert!(err(&format!("{db}password-env = \"X\"\n")).contains("not `connect`"));
        let pg = "[[databases]]\nname = \"wh\"\nkind = \"postgres\"\nconnect = \"h/db\"\n\
                  user = \"ro\"\npassword-env = \"WH_PW\"\nowners = [\"public\"]\n";
        assert!(err(&format!("{pg}path = \"x.duckdb\"\n")).contains("is for duckdb"));
        assert!(err(&pg.replace("password-env = \"WH_PW\"\n", "")).contains("needs `connect`"));
    }

    /// RFC 0211: `[[databases]]` parses, and its names share the sources' namespace.
    #[test]
    fn databases_parse_and_share_the_source_namespace() {
        let db = "[[databases]]\nname = \"erp\"\nkind = \"oracle\"\nconnect = \"h:1521/S\"\n\
                  user = \"ekos_ro\"\npassword-env = \"ERP_PW\"\nowners = [\"ADEMPIERE\"]\n";
        let cfg: EkosConfig = toml::from_str(db).unwrap();
        cfg.check_sources().unwrap();
        assert_eq!(cfg.databases[0].kind, DatabaseKind::Oracle);
        assert_eq!(cfg.databases[0].password_env, "ERP_PW");
        assert_eq!(
            cfg.databases[0].profile,
            DatabaseProfile::P0,
            "statistics only"
        );
        let p2: EkosConfig = toml::from_str(&format!("{db}profile = \"p2\"\n")).unwrap();
        assert_eq!(p2.databases[0].profile, DatabaseProfile::P2);
        assert_eq!(
            cfg.databases[0].dictionary, None,
            "the dictionary is opt-in"
        );
        let d: EkosConfig = toml::from_str(&format!("{db}dictionary = \"idempiere\"\n")).unwrap();
        assert_eq!(
            d.databases[0].dictionary,
            Some(DatabaseDictionary::Idempiere)
        );

        let clash: EkosConfig = toml::from_str(&format!(
            "[[sources]]\nname = \"erp\"\npath = \"x\"\n\n{db}"
        ))
        .unwrap();
        assert!(
            clash
                .check_sources()
                .unwrap_err()
                .to_string()
                .contains("already used")
        );

        let none: EkosConfig = toml::from_str(&db.replace("[\"ADEMPIERE\"]", "[]")).unwrap();
        assert!(
            none.check_sources()
                .unwrap_err()
                .to_string()
                .contains("no owners")
        );

        let password: Result<EkosConfig, _> =
            toml::from_str(&format!("{db}password = \"hunter2\"\n"));
        assert!(password.is_err(), "a password value is not a field");
    }

    /// RFC 0178 Part 2: `[[sources]]` replaces `[observe] paths` and names each base.
    #[test]
    fn sources_become_named_observe_bases() {
        let cwd = PathBuf::from("/ws");
        let key = |b: &ObserveBase| (b.path.clone(), b.key.clone(), b.source.clone());

        // Unchanged without sources: the root has an empty key, a sub-path its relative path.
        let mut cfg = EkosConfig::default();
        assert_eq!(
            cfg.observe_bases(&cwd).iter().map(key).collect::<Vec<_>>(),
            [(cwd.clone(), String::new(), None)]
        );
        cfg.observe.paths = vec![PathBuf::from("."), PathBuf::from("svc/a")];
        let bases = cfg.observe_bases(&cwd);
        assert_eq!(bases[1].key, "svc/a");
        assert_eq!(bases[1].source, None);

        let cfg: EkosConfig = toml::from_str(
            "[[sources]]\nname = \"api\"\nkind = \"git\"\npath = \"/repos/api\"\n\n\
             [[sources]]\nname = \"docs\"\npath = \"handbook\"\n",
        )
        .unwrap();
        cfg.check_sources().unwrap();
        assert_eq!(cfg.sources[1].kind, SourceKind::Dir);
        assert_eq!(
            cfg.observe_bases(&cwd).iter().map(key).collect::<Vec<_>>(),
            [
                (
                    PathBuf::from("/repos/api"),
                    "api".to_string(),
                    Some("api".to_string())
                ),
                (
                    PathBuf::from("/ws/handbook"),
                    "docs".to_string(),
                    Some("docs".to_string())
                ),
            ]
        );
    }

    #[test]
    fn invalid_duplicate_and_unknown_source_settings_are_refused() {
        let parse = |text: &str| -> anyhow::Result<()> {
            let cfg: EkosConfig = toml::from_str(text)?;
            cfg.check_sources()
        };
        let src =
            |name: &str, path: &str| format!("[[sources]]\nname = {name:?}\npath = {path:?}\n");
        assert!(parse(&src("api", "/a")).is_ok());
        assert!(parse(&src("../api", "/a")).is_err());
        assert!(parse(&src("Api", "/a")).is_err());
        assert!(parse(&format!("{}{}", src("api", "/a"), src("api", "/b"))).is_err());
        assert!(parse(&format!("{}{}", src("a", "/same"), src("b", "/same"))).is_err());
        assert!(parse("[[sources]]\nname = \"a\"\npath = \"/a\"\nurl = \"x\"\n").is_err());
        assert!(parse("[[sources]]\nname = \"a\"\nkind = \"svn\"\npath = \"/a\"\n").is_err());
    }

    /// RFC 0178: a selected project decides the state directory, ahead of the working directory
    /// and of a `[storage]` container, and gives generated files a home outside the source tree.
    #[test]
    fn a_project_location_decides_the_state_and_output_directories() {
        let mut cfg = EkosConfig::default();
        let cwd = PathBuf::from("/src/repo");
        assert_eq!(cfg.output_base(&cwd), cwd);
        cfg.storage.active_container = Some("c".into());
        cfg.storage.containers = vec![StorageContainerConfig {
            name: "c".into(),
            path: PathBuf::from("/containers/c"),
        }];
        cfg.location = Some(ProjectLocation {
            home: PathBuf::from("/home/u/.ekos"),
            tenant: "default".into(),
            project: "shop".into(),
        });
        let dir = PathBuf::from("/home/u/.ekos/data/default/shop");
        assert_eq!(cfg.ekos_dir(&cwd), dir.join("state"));
        assert_eq!(cfg.artifact_dir(&cwd), dir.join("state/artifacts"));
        assert_eq!(cfg.output_base(&cwd), dir.join("out"));
        // The location is never serialized: a config written back to disk stays portable.
        let text = toml::to_string(&cfg).unwrap();
        assert!(!text.contains("location") && !text.contains("/home/u/.ekos"));
    }

    /// `.ekos` tree to that container's folder, completely independent of `cwd` — this is the
    /// mechanism that lets two different folders stand in for two different storage containers.
    #[test]
    fn active_container_redirects_ekos_dir_independent_of_cwd() {
        let toml = r#"
[storage]
active-container = "container-a"

[[storage.containers]]
name = "container-a"
path = "/tmp/ekos-containers/a"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        let container_path = PathBuf::from("/tmp/ekos-containers/a");
        assert_eq!(
            cfg.ekos_dir(&PathBuf::from("/workspace/one")),
            container_path
        );
        assert_eq!(
            cfg.ekos_dir(&PathBuf::from("/workspace/two")),
            container_path
        );
        assert_eq!(
            cfg.ledger_dir(&PathBuf::from("/workspace/one")),
            container_path.join("ledger")
        );
        assert_eq!(
            cfg.ledger_path(&PathBuf::from("/workspace/one")),
            container_path.join("ledger").join("ledger.db")
        );
    }

    /// Two different container configs must resolve to two genuinely separate roots — the actual
    /// "simulate distributed storage with different folders" property this exists for.
    #[test]
    fn different_active_containers_resolve_to_different_roots() {
        let toml_a = r#"
[storage]
active-container = "a"
[[storage.containers]]
name = "a"
path = "/tmp/ekos-containers/a"
"#;
        let toml_b = r#"
[storage]
active-container = "b"
[[storage.containers]]
name = "b"
path = "/tmp/ekos-containers/b"
"#;
        let cfg_a: EkosConfig = toml::from_str(toml_a).unwrap();
        let cfg_b: EkosConfig = toml::from_str(toml_b).unwrap();
        let cwd = PathBuf::from("/workspace");
        assert_ne!(cfg_a.ekos_dir(&cwd), cfg_b.ekos_dir(&cwd));
        assert_eq!(
            cfg_a.ekos_dir(&cwd),
            PathBuf::from("/tmp/ekos-containers/a")
        );
        assert_eq!(
            cfg_b.ekos_dir(&cwd),
            PathBuf::from("/tmp/ekos-containers/b")
        );
    }

    /// An `active-container` name that doesn't match any declared container must fall back to
    /// default behavior, not error or panic — matches `from_file_or_default`'s existing
    /// graceful-fallback convention.
    #[test]
    fn unmatched_active_container_falls_back_to_default() {
        let toml = r#"
[storage]
active-container = "does-not-exist"

[[storage.containers]]
name = "container-a"
path = "/tmp/ekos-containers/a"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        assert!(cfg.storage.active_container().is_none());
        let cwd = PathBuf::from("/workspace");
        assert_eq!(cfg.ekos_dir(&cwd), cwd.join(".ekos"));
    }

    /// RFC 0111 §1: no `[storage.partition]` block → partitioning disabled, monthly default.
    #[test]
    fn storage_partition_defaults_to_disabled_monthly() {
        let cfg = EkosConfig::default();
        assert!(!cfg.storage.partition.is_enabled());
        assert_eq!(cfg.storage.partition.default_time_bucket(), "monthly");

        let cfg: EkosConfig = toml::from_str("[storage]\nactive-container = \"a\"\n").unwrap();
        assert!(!cfg.storage.partition.is_enabled());
    }

    #[test]
    fn storage_partition_parses_dimension_bucket_and_overrides() {
        let toml = r#"
[storage.partition]
dimension = "entity-kind"
time-bucket = "weekly"

[[storage.partition.time-bucket-overrides]]
scope-glob = "discord:*"
time-bucket = "daily"
"#;
        let cfg: EkosConfig = toml::from_str(toml).unwrap();
        let p = &cfg.storage.partition;
        assert!(p.is_enabled());
        assert_eq!(p.dimension.as_deref(), Some("entity-kind"));
        assert_eq!(p.default_time_bucket(), "weekly");
        assert_eq!(p.time_bucket_overrides.len(), 1);
        assert_eq!(p.time_bucket_overrides[0].scope_glob, "discord:*");
        assert_eq!(p.time_bucket_overrides[0].time_bucket, "daily");
    }

    /// RFC 0191: an extension's table is kept and read by the extension; any other unknown
    /// section is still refused.
    #[test]
    fn extension_tables_are_kept_and_other_unknown_sections_refused() {
        #[derive(serde::Deserialize, Debug, PartialEq)]
        #[serde(rename_all = "kebab-case", deny_unknown_fields)]
        struct Lake {
            trino_url: String,
            buckets: u32,
        }
        let c: EkosConfig = toml::from_str(
            "[extensions.lakehouse]\ntrino-url = \"http://127.0.0.1:8080\"\nbuckets = 16\n",
        )
        .unwrap();
        assert_eq!(
            c.extension_settings::<Lake>("lakehouse").unwrap(),
            Some(Lake {
                trino_url: "http://127.0.0.1:8080".into(),
                buckets: 16
            })
        );
        assert_eq!(c.extension_settings::<Lake>("other").unwrap(), None);
        let bad: EkosConfig = toml::from_str("[extensions.lakehouse]\nbuckets = 'x'\n").unwrap();
        let err = bad.extension_settings::<Lake>("lakehouse").unwrap_err();
        assert!(err.to_string().contains("[extensions.lakehouse]"), "{err}");
        assert!(toml::from_str::<EkosConfig>("[lakehouse]\nx = 1\n").is_err());
        // A config without extensions serializes as before.
        let out = toml::to_string(&EkosConfig::default()).unwrap();
        assert!(!out.contains("extensions"), "{out}");
    }
}
