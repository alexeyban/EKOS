//! RFC 0274 — BIRD-CRITIC: a user's issue and the SQL that fails them; the task is the fix.
//!
//! What lives here is pure: the public task record (the gold is refused, §2.3), BIRD's baseline
//! prompt, the answer extractor, the statement splitter and the list of statements a rolled-back
//! sandbox must not run (§2.5), the agent loop over a [`Sandbox`] trait, and the report that joins
//! BIRD's evaluator output with a run's trace. The PostgreSQL sandbox is [`super::critic_pg`];
//! downloads, the model and the files of a run are the CLI's (`commands/eval_critic.rs`).
//!
//! Scoring is never done here: BIRD's test cases are Python that its own evaluator runs
//! (`evals/bench/<suite>/score.sh`).

use super::report::Price;
use super::stats;
use anyhow::{Context, Result, bail};
use ekos_recovery::llm::{LlmError, LlmProvider, LlmRequest, Message};
use ekos_sqlgen::agent::{CallStat, ToolCall, tool_calls};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Fields that only the withheld full dataset has. A task file holding any is refused.
pub const GOLD_FIELDS: &[&str] = &["sol_sql", "test_cases"];

/// `evals/bench/<suite>/suite.toml` for a BIRD-CRITIC suite. Every file lives under the suite's
/// `data/` directory (gitignored) and is checked against its pinned checksum.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CriticSuite {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub notes: String,
    /// The public task file (no gold).
    pub tasks: super::suite::Source,
    /// The schema text BIRD's baseline shows, per instance.
    pub schemas: super::suite::Source,
    /// BIRD's table dumps (a zip), unpacked into `data/dumps/`.
    pub dumps: super::suite::Source,
    /// The evaluation server the sandbox uses.
    pub sandbox: SandboxSpec,
    /// A cap on the spend of every run of this suite together.
    #[serde(default)]
    pub spend: Option<SpendCap>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SpendCap {
    /// US dollars, summed over `data/llm/llm-usage.jsonl`; each run gets what is left of it.
    pub cap_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SandboxSpec {
    /// The variable holding the server's URL; never written to a file.
    pub url_env: String,
}

impl CriticSuite {
    pub fn load(path: &Path) -> Result<CriticSuite> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        toml::from_str(&text)
            .with_context(|| format!("{} is not a BIRD-CRITIC suite", path.display()))
    }
}

/// One task, public fields only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CriticTask {
    /// An integer in `flash`, a string (`PostgreSQL_0`) in `open`; echoed back as given.
    pub instance_id: serde_json::Value,
    #[serde(default)]
    pub dialect: String,
    #[serde(default)]
    pub version: String,
    pub db_id: String,
    /// The user's issue.
    pub query: String,
    pub issue_sql: Vec<String>,
    #[serde(default)]
    pub preprocess_sql: Vec<String>,
    #[serde(default)]
    pub clean_up_sql: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub efficiency: bool,
}

impl CriticTask {
    /// The id as text, for keys and file names.
    pub fn id(&self) -> String {
        id_text(&self.instance_id)
    }

    /// A slow-query task: the fix is judged by plan cost.
    pub fn is_efficiency(&self) -> bool {
        self.efficiency || self.category.eq_ignore_ascii_case("Efficiency")
    }
}

pub fn id_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Reads a task file (JSON lines). Refuses one that carries the gold (§2.3).
pub fn parse_tasks(text: &str) -> Result<Vec<CriticTask>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(line).with_context(|| format!("line {} is not JSON", i + 1))?;
        if let Some(f) = GOLD_FIELDS.iter().find(|f| v.get(**f).is_some()) {
            bail!(
                "line {} has `{f}`: this is the withheld gold file. The run reads the public task \
                 file only; the gold goes to score.sh",
                i + 1
            );
        }
        out.push(
            serde_json::from_value(v)
                .with_context(|| format!("line {} is not a BIRD-CRITIC task", i + 1))?,
        );
    }
    Ok(out)
}

pub fn load_tasks(path: &Path) -> Result<Vec<CriticTask>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    parse_tasks(&text).with_context(|| path.display().to_string())
}

/// `flash_schema.jsonl` and its kin: instance id → the schema text BIRD's baseline shows.
pub fn parse_schemas(text: &str, field: &str) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value = serde_json::from_str(line)
            .with_context(|| format!("schema line {} is not JSON", i + 1))?;
        let id = v
            .get("instance_id")
            .map(id_text)
            .with_context(|| format!("schema line {} has no instance_id", i + 1))?;
        let schema = v
            .get(field)
            .and_then(serde_json::Value::as_str)
            .with_context(|| format!("schema line {} has no `{field}`", i + 1))?;
        out.insert(id, schema.to_string());
    }
    Ok(out)
}

/// BIRD's `baseline_v1` (baseline/src/baseline_prompt.py, bird-bench/BIRD-CRITIC-1 @ 2dd89b62),
/// word for word.
pub const BASELINE_V1: &str = "You are a SQL assistant. Your task is to understand user issue and correct their problematic SQL given the database schema. Please wrap your corrected SQL with ```sql\n[Your Fixed SQL]\n``` tags in your response.\n\n# Database Schema:\n[[SCHEMA]]\n\n# User issue:\n[[USER_ISSUE]]\n\n# Problematic SQL:\n[[ISSUE_SQL]]\n\n# Corrected SQL:\n";

/// The baseline prompt for a task, as BIRD's `prompt_generator.py` fills it (the replacements in
/// its order, so a schema containing `[[USER_ISSUE]]` behaves the same).
pub fn baseline_prompt(task: &CriticTask, schema: &str) -> String {
    let issue: String = task
        .issue_sql
        .iter()
        .map(|s| format!("```sql\n{s}\n```\n"))
        .collect();
    BASELINE_V1
        .replace("[[SCHEMA]]", schema)
        .replace("[[USER_ISSUE]]", &task.query)
        .replace("[[ISSUE_SQL]]", &issue)
}

/// Every ```` ```sql ```` block of a reply, trimmed: BIRD's `sql_response_extract`
/// (`` ```[ \t]*sql\s*([\s\S]*?)``` ``, case-insensitive, non-overlapping, left to right).
pub fn extract_blocks(reply: &str) -> Vec<String> {
    let bytes = reply.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = reply[i..].find("```") {
        let start = i + off;
        let mut j = start + 3;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        let is_sql = bytes.len() >= j + 3 && bytes[j..j + 3].eq_ignore_ascii_case(b"sql");
        if is_sql {
            let body_start = j + 3;
            if let Some(end) = reply[body_start..].find("```") {
                // `\s*` then a lazy body: leading white space is not part of it; `strip()` takes
                // the rest.
                out.push(reply[body_start..body_start + end].trim().to_string());
                i = body_start + end + 3;
                continue;
            }
        }
        i = start + 1;
    }
    out
}

/// Splits SQL at top-level `;`, respecting quotes, dollar quotes and comments. Empty statements
/// are dropped; the text of each is kept as written (without its `;`).
pub fn split_statements(sql: &str) -> Vec<String> {
    let b = sql.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        i = match b[i] {
            b'\'' => skip_single_quoted(b, i),
            b'"' => skip_until(b, i + 1, b'"') + 1,
            b'-' if b.get(i + 1) == Some(&b'-') => skip_until(b, i, b'\n'),
            b'/' if b.get(i + 1) == Some(&b'*') => skip_block_comment(b, i),
            b'$' if !ident_byte(b, i.wrapping_sub(1)) => skip_dollar_quoted(sql, i),
            b';' => {
                push_statement(&mut out, &sql[start..i]);
                start = i + 1;
                i + 1
            }
            _ => i + 1,
        };
    }
    push_statement(&mut out, &sql[start.min(sql.len())..]);
    out
}

fn push_statement(out: &mut Vec<String>, s: &str) {
    if !s.trim().is_empty() {
        out.push(s.trim().to_string());
    }
}

/// The index of the first `c` at or after `i` (or the end).
fn skip_until(b: &[u8], mut i: usize, c: u8) -> usize {
    while i < b.len() && b[i] != c {
        i += 1;
    }
    i
}

/// Past a `'…'` string starting at `i`. `E'…'` takes backslash escapes; `''` is a quote in both.
fn skip_single_quoted(b: &[u8], start: usize) -> usize {
    let escapes = start > 0
        && (b[start - 1] == b'E' || b[start - 1] == b'e')
        && !ident_byte(b, start.wrapping_sub(2));
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' if escapes => i += 2,
            b'\'' if b.get(i + 1) == Some(&b'\'') => i += 2,
            b'\'' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// Past a block comment starting at `i`; PostgreSQL block comments nest.
fn skip_block_comment(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0usize;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            depth += 1;
            i += 2;
        } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    b.len()
}

/// Past a `$tag$…$tag$` string starting at `i`, or one byte when `$` opens none (`$1`).
fn skip_dollar_quoted(sql: &str, i: usize) -> usize {
    match dollar_tag(&sql[i..]) {
        Some(tag) => {
            let body = i + tag.len();
            sql[body..]
                .find(tag)
                .map_or(sql.len(), |end| body + end + tag.len())
        }
        None => i + 1,
    }
}

fn ident_byte(b: &[u8], i: usize) -> bool {
    b.get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// `$tag$` or `$$` at the start of `s`.
fn dollar_tag(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let mut j = 1;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
        j += 1;
    }
    (j < b.len() && b[j] == b'$' && !b[1..j].first().is_some_and(u8::is_ascii_digit))
        .then(|| &s[..=j])
}

/// The first `n` words of a statement, upper-cased, comments and leading `(` skipped.
fn leading_words(stmt: &str, n: usize) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = stmt;
    while words.len() < n {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        if let Some(r) = rest.strip_prefix("--") {
            rest = r.split_once('\n').map(|x| x.1).unwrap_or("");
            continue;
        }
        if let Some(r) = rest.strip_prefix("/*") {
            rest = r.split_once("*/").map(|x| x.1).unwrap_or("");
            continue;
        }
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if end == 0 {
            break;
        }
        words.push(rest[..end].to_ascii_uppercase());
        rest = &rest[end..];
    }
    words
}

/// Why a statement must not run inside the sandbox's transaction, if it must not (RFC §2.5).
pub fn refusal(stmt: &str) -> Option<&'static str> {
    let w = leading_words(stmt, 4);
    let at = |i: usize| w.get(i).map(String::as_str).unwrap_or("");
    let ends = "it ends or leaves the transaction";
    let outside = "PostgreSQL runs it only outside a transaction";
    let server = "it changes the server, not the database";
    match at(0) {
        "BEGIN" | "START" | "COMMIT" | "END" | "ROLLBACK" | "ABORT" | "SAVEPOINT" | "RELEASE" => {
            Some(ends)
        }
        "PREPARE" if at(1) == "TRANSACTION" => Some(ends),
        "VACUUM" | "CHECKPOINT" | "REINDEX" | "CLUSTER" => Some(outside),
        "LOAD" | "LISTEN" | "COPY" => Some(server),
        "ALTER"
            if matches!(
                at(1),
                "SYSTEM" | "ROLE" | "USER" | "DATABASE" | "TABLESPACE"
            ) =>
        {
            Some(server)
        }
        "CREATE" | "DROP"
            if matches!(at(1), "DATABASE" | "TABLESPACE" | "ROLE" | "USER" | "GROUP") =>
        {
            Some(server)
        }
        "CREATE"
            if w.iter().take(4).any(|x| x == "CONCURRENTLY")
                && w.iter().take(3).any(|x| x == "INDEX") =>
        {
            Some(outside)
        }
        "DROP" if at(1) == "INDEX" && at(2) == "CONCURRENTLY" => Some(outside),
        _ => None,
    }
}

/// What one statement (one entry of a statement list) did in the sandbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StmtOutcome {
    /// A result set: its columns, its first rows (text, `NULL` as `None`) and its row count.
    Rows {
        columns: Vec<String>,
        rows: Vec<Vec<Option<String>>>,
        total: u64,
    },
    /// No result set: the rows the last command touched.
    Done {
        affected: u64,
    },
    Error {
        message: String,
    },
    /// Not run (RFC §2.5); `reason` says why.
    Refused {
        reason: String,
    },
    /// Not run: an earlier statement failed.
    Skipped,
}

impl StmtOutcome {
    pub fn is_error(&self) -> bool {
        matches!(self, StmtOutcome::Error { .. })
    }
}

/// The outcome of one sandbox run: the setup's error, if it failed, and one outcome per statement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SandboxRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
    pub statements: Vec<StmtOutcome>,
}

impl SandboxRun {
    pub fn first_error(&self) -> Option<(usize, &str)> {
        self.statements
            .iter()
            .enumerate()
            .find_map(|(i, o)| match o {
                StmtOutcome::Error { message } => Some((i, message.as_str())),
                _ => None,
            })
    }
}

/// A database copy on which statements run in a transaction that is always rolled back.
pub trait Sandbox {
    /// Runs `setup` (the task's `preprocess_sql`), then each statement, in one transaction, and
    /// rolls it back. Statements [`refusal`] names are not run.
    fn run(&self, db_id: &str, setup: &[String], statements: &[String]) -> SandboxRun;
    /// The plan cost BIRD's `performance_compare_by_qep` would compute for `statements`, after
    /// `setup`: the sum of `EXPLAIN (FORMAT JSON)` total costs of the DML entries, the others run.
    fn plan_cost(
        &self,
        db_id: &str,
        setup: &[String],
        statements: &[String],
    ) -> std::result::Result<f64, String>;
}

/// The DML entries `performance_compare_by_qep` measures: those starting with SELECT, INSERT,
/// UPDATE, DELETE or WITH (after `strip().upper()`).
pub fn is_measured_dml(sql: &str) -> bool {
    let u = sql.trim().to_ascii_uppercase();
    ["SELECT", "INSERT", "UPDATE", "DELETE", "WITH"]
        .iter()
        .any(|k| u.starts_with(k))
}

/// How a cell reaches its answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CriticStrategy {
    /// BIRD's baseline: one call.
    #[default]
    Baseline,
    /// The tool loop with the sandbox (RFC §2.4).
    Agent,
}

/// RFC 0275: BIRD-CRITIC runs PostgreSQL 14.
const PG_REFERENCE: ekos_sql_dialect_sdk::DialectReference =
    ekos_plugin_sql_dialect_postgres::reference::REFERENCE;

/// One cell: `configs/<cell>.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CriticConfig {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub strategy: CriticStrategy,
    /// Which field of the schema file the prompt shows (BIRD's baseline: `preprocess_schema`).
    #[serde(default = "default_schema_field")]
    pub schema_field: String,
    /// Model replies in total for the agent.
    #[serde(default = "default_turns")]
    pub max_turns: usize,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    /// Agent: show the first clean fix's effect once and ask whether it does what was asked.
    #[serde(default)]
    pub verify: bool,
    /// Agent: run the problematic SQL in the sandbox and show what it does in the first prompt.
    #[serde(default)]
    pub show_issue_result: bool,
    /// RFC 0275: a failed fix's error is followed by PostgreSQL 14's sourced replacement when it
    /// names a function the engine lacks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dialect_reference: bool,
    /// The model route: `ekos.toml`'s `[llm]` keys, read by the CLI.
    #[serde(default)]
    pub llm: serde_json::Value,
}

fn default_schema_field() -> String {
    "preprocess_schema".into()
}
fn default_turns() -> usize {
    6
}
fn default_max_tokens() -> u32 {
    8192
}

impl CriticConfig {
    pub fn load(path: &Path) -> Result<CriticConfig> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read cell {}", path.display()))?;
        let v: toml::Value = toml::from_str(&text)
            .with_context(|| format!("cell {} is not TOML", path.display()))?;
        let json = serde_json::to_value(v)?;
        serde_json::from_value(json).with_context(|| format!("cell {}", path.display()))
    }

    /// A short hash of everything that changes answers, the budget and the key name excluded.
    pub fn hash(&self) -> String {
        let mut c = self.clone();
        if let Some(o) = c.llm.as_object_mut() {
            for k in ["budget-usd", "api-key-env", "prices"] {
                o.remove(k);
            }
        }
        let text = serde_json::to_string(&c).unwrap_or_default();
        hex::encode(&Sha256::digest(text.as_bytes())[..6])
    }
}

/// What one task produced: the predicted statements and how they were reached.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskOutcome {
    pub instance_id: serde_json::Value,
    pub db_id: String,
    pub category: String,
    pub pred_sqls: Vec<String>,
    pub turns: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    /// Submissions whose sandbox run failed (the agent), in order.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub failed_submissions: usize,
    /// The final fix still failed in the sandbox.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub final_failed: bool,
    pub calls: Vec<CallStat>,
    /// The conversation after the first prompt: each reply and what was sent back, in order (the
    /// first prompt is BIRD's, rebuilt from the task).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transcript: Vec<String>,
    /// The model was not reached or stopped answering (a spent budget among the reasons).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub latency_ms: u64,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

impl TaskOutcome {
    pub fn cost(&self, p: &Price) -> f64 {
        self.calls
            .iter()
            .filter(|c| !c.cached)
            .map(|c| {
                (c.input_tokens as f64 * p.input
                    + c.output_tokens as f64 * p.output
                    + c.cache_read_tokens as f64 * p.cache_read
                    + c.cache_write_tokens as f64 * p.cache_write)
                    / 1e6
            })
            .sum()
    }
}

/// The prompt-cache version of the prompts below; bump when their text changes.
pub const PROMPT_VERSION: &str = "critic-v1";
const MAX_TOOL_CHARS: usize = 3000;
const MAX_TOOLS_PER_TURN: usize = 4;
const PREVIEW_ROWS: usize = 10;

/// The tool protocol, put before BIRD's `# Corrected SQL:` line in the agent's prompt.
pub fn agent_protocol(max_turns: usize) -> String {
    format!(
        "# Tools\nBefore answering you can try SQL on a scratch copy of the database. It is in \
         the state the user's environment is in, and every change is rolled back afterwards. To \
         use tools, reply with one or more ```tool blocks, each holding one JSON object, and \
         nothing else. For example:\n```tool\n{{\"tool\": \"run_sql\", \"args\": {{\"sql\": \
         \"SELECT count(*) FROM account\"}}}}\n```\n\
         - run_sql {{\"sql\"}}: runs one or more statements and shows each one's result, rows \
         affected or error\n\
         - explain {{\"sql\"}}: the planner's estimated total cost of the statements, to compare \
         how fast two versions are\n\
         The final answer is only the corrected SQL: one statement per ```sql block, in the order \
         they must run, and no other ```sql blocks in that reply (every one of them is executed). \
         It is tested before it is accepted. You have at most {max_turns} replies in total.\n\n"
    )
}

/// The agent's first prompt: BIRD's baseline with the tool protocol (and, if asked, what the
/// problematic SQL does now) before `# Corrected SQL:`. Returns the prompt and the length of its
/// stable prefix (up to the end of the schema).
pub fn agent_prompt(
    task: &CriticTask,
    schema: &str,
    max_turns: usize,
    issue_result: Option<&SandboxRun>,
) -> (String, usize) {
    let base = baseline_prompt(task, schema);
    let tail = "# Corrected SQL:\n";
    let head = base.strip_suffix(tail).unwrap_or(&base);
    let mut prompt = head.to_string();
    if let Some(run) = issue_result {
        prompt.push_str(&format!(
            "# What the problematic SQL does now (on the scratch copy):\n{}\n\n",
            render_run(task.issue_sql.as_slice(), run)
        ));
    }
    prompt.push_str(&agent_protocol(max_turns));
    prompt.push_str(tail);
    let prefix = prompt
        .find("\n\n# User issue:")
        .unwrap_or(0)
        .min(prompt.len());
    (prompt, prefix)
}

fn cap(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    format!("{cut} …(cut)")
}

/// A sandbox run as the model is shown it: one paragraph per statement.
pub fn render_run(statements: &[String], run: &SandboxRun) -> String {
    let mut out = String::new();
    if let Some(e) = &run.setup_error {
        out.push_str(&format!(
            "The environment's setup failed before your SQL ran: {e}\n"
        ));
    }
    for (i, o) in run.statements.iter().enumerate() {
        let label = if statements.len() > 1 {
            format!(
                "Statement {} ({}):",
                i + 1,
                cap(
                    statements.get(i).map(String::as_str).map_or("", str::trim),
                    60
                )
                .replace('\n', " ")
            )
        } else {
            "Result:".into()
        };
        let body = match o {
            StmtOutcome::Rows {
                columns,
                rows,
                total,
            } => {
                let mut t = columns.join(" | ");
                for r in rows.iter().take(PREVIEW_ROWS) {
                    let cells: Vec<String> = r
                        .iter()
                        .map(|c| cap(c.as_deref().unwrap_or("NULL"), 80))
                        .collect();
                    t.push('\n');
                    t.push_str(&cells.join(" | "));
                }
                let shown = rows.len().min(PREVIEW_ROWS) as u64;
                if *total > shown {
                    t.push_str(&format!("\n… {total} rows in all"));
                } else {
                    t.push_str(&format!("\n({total} rows)"));
                }
                t
            }
            StmtOutcome::Done { affected } => format!("done, {affected} rows affected"),
            StmtOutcome::Error { message } => format!("ERROR: {message}"),
            StmtOutcome::Refused { reason } => {
                format!("not run: cannot be tested inside a transaction ({reason})")
            }
            StmtOutcome::Skipped => "not run: an earlier statement failed".into(),
        };
        out.push_str(&format!("{label}\n{body}\n"));
    }
    cap(&out, MAX_TOOL_CHARS)
}

/// Runs one task to its predicted statements.
pub async fn solve(
    llm: &dyn LlmProvider,
    task: &CriticTask,
    schema: &str,
    sandbox: Option<&dyn Sandbox>,
    cfg: &CriticConfig,
) -> TaskOutcome {
    let started = std::time::Instant::now();
    let mut s = Session {
        task,
        sandbox,
        cfg,
        turns: Vec::new(),
        out: TaskOutcome {
            instance_id: task.instance_id.clone(),
            db_id: task.db_id.clone(),
            category: task.category.clone(),
            ..TaskOutcome::default()
        },
        verified: false,
        cache_prefix: None,
    };
    let r = match (cfg.strategy, sandbox) {
        (CriticStrategy::Baseline, _) => s.baseline(llm, schema).await,
        (CriticStrategy::Agent, Some(_)) => s.agent(llm, schema).await,
        (CriticStrategy::Agent, None) => Err(LlmError::Other(
            "the agent cell needs a sandbox (EKOS_BIRD_CRITIC_URL)".into(),
        )),
    };
    if let Err(e) = r {
        s.out.error = Some(e.to_string());
    }
    for (i, (sent, reply)) in s.turns.iter().enumerate() {
        if i > 0 {
            s.out.transcript.push(format!("[sent] {sent}"));
        }
        s.out.transcript.push(format!("[reply] {reply}"));
    }
    s.out.latency_ms = started.elapsed().as_millis() as u64;
    s.out
}

struct Session<'a> {
    task: &'a CriticTask,
    sandbox: Option<&'a dyn Sandbox>,
    cfg: &'a CriticConfig,
    turns: Vec<(String, String)>,
    out: TaskOutcome,
    verified: bool,
    cache_prefix: Option<usize>,
}

impl Session<'_> {
    async fn ask(&mut self, llm: &dyn LlmProvider, user: &str) -> Result<String, LlmError> {
        let history: Vec<Message> = self
            .turns
            .iter()
            .flat_map(|(u, a)| {
                [
                    Message {
                        role: "user",
                        content: u.as_str(),
                    },
                    Message {
                        role: "assistant",
                        content: a.as_str(),
                    },
                ]
            })
            .collect();
        let req = LlmRequest {
            system: "",
            user,
            prompt_version: PROMPT_VERSION,
            max_tokens: self.cfg.max_tokens,
            history: &history,
            cache_prefix: self.cache_prefix,
        };
        let hits_before = llm.cache_stats().map(|(h, _)| h);
        let resp = llm.complete(&req).await?;
        let hits_after = llm.cache_stats().map(|(h, _)| h);
        self.out.turns += 1;
        self.out.calls.push(CallStat {
            model: resp.model.clone(),
            input_tokens: resp.input_tokens as u64,
            output_tokens: resp.output_tokens as u64,
            cached: matches!((hits_before, hits_after), (Some(b), Some(a)) if a > b),
            cache_read_tokens: resp.cache_read_tokens as u64,
            cache_write_tokens: resp.cache_write_tokens as u64,
        });
        Ok(resp.content)
    }

    async fn baseline(&mut self, llm: &dyn LlmProvider, schema: &str) -> Result<(), LlmError> {
        let prompt = baseline_prompt(self.task, schema);
        let reply = self.ask(llm, &prompt).await?;
        self.out.pred_sqls = extract_blocks(&reply);
        self.turns.push((prompt, reply));
        Ok(())
    }

    async fn agent(&mut self, llm: &dyn LlmProvider, schema: &str) -> Result<(), LlmError> {
        let sb = self.sandbox.expect("checked by solve");
        let issue_run = self.cfg.show_issue_result.then(|| {
            sb.run(
                &self.task.db_id,
                &self.task.preprocess_sql,
                &self.task.issue_sql,
            )
        });
        let (prompt, prefix) =
            agent_prompt(self.task, schema, self.cfg.max_turns, issue_run.as_ref());
        self.cache_prefix = Some(prefix);
        let mut user = prompt;
        let max_turns = self.cfg.max_turns.max(1);
        for turn in 0..max_turns {
            let last = turn + 1 == max_turns;
            if last && turn > 0 {
                user.push_str(
                    "\n\nThis is your last reply: answer with the corrected SQL only, one \
                     statement per ```sql block.",
                );
            }
            let reply = self.ask(llm, &user).await?;
            let next = self.next(sb, &reply, last, max_turns - turn - 1);
            self.turns.push((std::mem::take(&mut user), reply));
            match next {
                Some(t) => user = t,
                None => break,
            }
        }
        Ok(())
    }

    /// What to send next, or `None` when the conversation is over.
    fn next(&mut self, sb: &dyn Sandbox, reply: &str, last: bool, left: usize) -> Option<String> {
        let calls = tool_calls(reply);
        if !calls.is_empty() && !last {
            return Some(self.use_tools(sb, &calls, left));
        }
        let blocks = extract_blocks(reply);
        if blocks.is_empty() {
            return (!last).then(|| {
                "Reply with ```tool blocks to try SQL, or with the corrected SQL in ```sql blocks."
                    .to_string()
            });
        }
        self.out.pred_sqls = blocks.clone();
        let run = sb.run(&self.task.db_id, &self.task.preprocess_sql, &blocks);
        let failed = run.first_error().is_some();
        self.out.final_failed = failed;
        if failed {
            self.out.failed_submissions += 1;
        }
        if last {
            return None;
        }
        if failed {
            let hint = self
                .cfg
                .dialect_reference
                .then(|| run.first_error())
                .flatten()
                .and_then(|(_, message)| {
                    ekos_sqlgen::dialect_ref::repair_hint(message, &PG_REFERENCE)
                })
                .map(|h| format!("{h}\n"))
                .unwrap_or_default();
            return Some(format!(
                "Testing that fix on the scratch copy:\n{}\n{hint}Correct it, and answer with \
                 the corrected SQL only, one statement per ```sql block. You may use tools \
                 first. You have {left} replies left.",
                render_run(&blocks, &run)
            ));
        }
        if !self.cfg.verify || self.verified {
            return None;
        }
        self.verified = true;
        Some(self.verify_message(sb, &blocks, &run))
    }

    fn verify_message(&self, sb: &dyn Sandbox, blocks: &[String], run: &SandboxRun) -> String {
        let mut text = format!(
            "That fix runs on the scratch copy:\n{}\n",
            render_run(blocks, run)
        );
        if self.task.is_efficiency() {
            let db = &self.task.db_id;
            let setup = &self.task.preprocess_sql;
            match (
                sb.plan_cost(db, setup, &self.task.issue_sql),
                sb.plan_cost(db, setup, blocks),
            ) {
                (Ok(old), Ok(new)) => text.push_str(&format!(
                    "Planner cost: the problematic SQL {old:.2}, your fix {new:.2}.\n"
                )),
                (a, b) => text.push_str(&format!(
                    "Planner cost could not be compared ({}).\n",
                    a.err().or(b.err()).unwrap_or_default()
                )),
            }
        }
        text.push_str(
            "\nBefore it is final, check it against the user's issue: it must do exactly what \
             they asked (the result they expect, the rows or objects they expect to change, \
             nothing else). If it does, repeat the same ```sql blocks unchanged; otherwise \
             correct them. Answer with the corrected SQL only.",
        );
        text
    }

    fn use_tools(
        &mut self,
        sb: &dyn Sandbox,
        calls: &[Result<ToolCall, String>],
        left: usize,
    ) -> String {
        let mut text = String::from("Tool results:\n");
        for c in calls.iter().take(MAX_TOOLS_PER_TURN) {
            match c {
                Ok(call) => {
                    self.out.tools.push(call.tool.clone());
                    let sql = call
                        .args
                        .get("sql")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let result = self.run_tool(sb, &call.tool, &sql);
                    text.push_str(&format!(
                        "### {} {}\n{}\n\n",
                        call.tool,
                        cap(&sql, 200).replace('\n', " "),
                        result
                    ));
                }
                Err(e) => text.push_str(&format!("### malformed tool block: {e}\n\n")),
            }
        }
        text.push_str(&format!("You have {left} replies left."));
        text
    }

    fn run_tool(&self, sb: &dyn Sandbox, tool: &str, sql: &str) -> String {
        if sql.trim().is_empty() {
            return "the tool needs {\"sql\": \"…\"}".into();
        }
        let db = &self.task.db_id;
        let setup = &self.task.preprocess_sql;
        let stmts = vec![sql.to_string()];
        match tool {
            "run_sql" => render_run(&stmts, &sb.run(db, setup, &stmts)),
            "explain" => match sb.plan_cost(db, setup, &stmts) {
                Ok(c) => format!("estimated total cost {c:.2}"),
                Err(e) => format!("error: {e}"),
            },
            other => format!("unknown tool {other}; the tools are run_sql, explain"),
        }
    }
}

/// One line of BIRD's `*_output_with_status.jsonl`: what the report needs.
#[derive(Debug, Clone, Deserialize)]
pub struct EvalStatus {
    pub instance_id: serde_json::Value,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
}

pub fn parse_statuses(text: &str) -> Result<BTreeMap<String, EvalStatus>> {
    let mut out = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let s: EvalStatus = serde_json::from_str(line)
            .with_context(|| format!("status line {} is not a BIRD status record", i + 1))?;
        out.insert(id_text(&s.instance_id), s);
    }
    Ok(out)
}

/// A rate: passed of total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    pub passed: usize,
    pub total: usize,
}

impl Rate {
    pub fn pct(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.passed as f64 * 100.0 / self.total as f64
        }
    }
}

/// A scored run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CriticReport {
    pub cell: String,
    pub model: String,
    pub tasks: usize,
    pub overall: Rate,
    pub success_interval: (f64, f64),
    /// BIRD's four categories in their order, then any other.
    pub by_category: BTreeMap<String, Rate>,
    pub by_database: BTreeMap<String, Rate>,
    /// Tasks the evaluator has no status for (counted as failed, as BIRD's total does).
    pub unscored: Vec<String>,
    pub no_sql: usize,
    pub model_errors: usize,
    pub final_failed_in_sandbox: usize,
    pub turns_mean: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    pub cost_usd: Option<f64>,
    /// Passed ids, for comparisons.
    pub passed_ids: BTreeSet<String>,
}

pub const CATEGORIES: &[&str] = &["Query", "Management", "Personalization", "Efficiency"];

impl CriticReport {
    pub fn assemble(
        cell: &str,
        outcomes: &[TaskOutcome],
        statuses: &BTreeMap<String, EvalStatus>,
        price: Option<&Price>,
    ) -> CriticReport {
        let mut r = CriticReport {
            cell: cell.to_string(),
            model: outcomes
                .iter()
                .flat_map(|o| o.calls.iter())
                .map(|c| c.model.clone())
                .next()
                .unwrap_or_default(),
            tasks: outcomes.len(),
            ..CriticReport::default()
        };
        let mut xs = Vec::new();
        let mut turns = 0usize;
        for o in outcomes {
            let id = id_text(&o.instance_id);
            let passed = match statuses.get(&id) {
                Some(s) => s.status.as_deref() == Some("success"),
                None => {
                    r.unscored.push(id.clone());
                    false
                }
            };
            if passed {
                r.passed_ids.insert(id);
            }
            xs.push(if passed { 1.0 } else { 0.0 });
            for rate in [
                &mut r.overall,
                r.by_category.entry(o.category.clone()).or_default(),
            ] {
                rate.total += 1;
                rate.passed += passed as usize;
            }
            let d = r.by_database.entry(o.db_id.clone()).or_default();
            d.total += 1;
            d.passed += passed as usize;
            r.no_sql += (o.pred_sqls.is_empty() && o.error.is_none()) as usize;
            r.model_errors += o.error.is_some() as usize;
            r.final_failed_in_sandbox += o.final_failed as usize;
            turns += o.turns;
            for c in o.calls.iter().filter(|c| !c.cached) {
                r.input_tokens += c.input_tokens;
                r.output_tokens += c.output_tokens;
                r.cache_read_tokens += c.cache_read_tokens;
                r.cache_write_tokens += c.cache_write_tokens;
            }
        }
        if !outcomes.is_empty() {
            r.turns_mean = turns as f64 / outcomes.len() as f64;
            let i = stats::bootstrap_mean(&xs);
            r.success_interval = (i.low * 100.0, i.high * 100.0);
        }
        r.cost_usd = price.map(|p| outcomes.iter().map(|o| o.cost(p)).sum());
        r
    }

    pub fn render(&self) -> String {
        let mut t = format!(
            "BIRD-CRITIC — cell {} ({}), {} tasks\n\nSuccess rate: {:.1}% ({}/{}), 95% CI [{:.1}, \
             {:.1}]\n\n",
            self.cell,
            self.model,
            self.tasks,
            self.overall.pct(),
            self.overall.passed,
            self.overall.total,
            self.success_interval.0,
            self.success_interval.1
        );
        t.push_str("Category          passed / total   rate\n");
        let mut cats: Vec<&String> = self.by_category.keys().collect();
        cats.sort_by_key(|c| {
            CATEGORIES
                .iter()
                .position(|k| k == c)
                .unwrap_or(CATEGORIES.len())
        });
        for c in cats {
            let r = self.by_category[c];
            t.push_str(&format!(
                "{c:<17} {:>6} / {:<6}  {:>5.1}%\n",
                r.passed,
                r.total,
                r.pct()
            ));
        }
        t.push_str("\nDatabase                    passed / total   rate\n");
        for (d, r) in &self.by_database {
            t.push_str(&format!(
                "{d:<27} {:>6} / {:<6}  {:>5.1}%\n",
                r.passed,
                r.total,
                r.pct()
            ));
        }
        t.push_str(&format!(
            "\nTurns per task {:.2}; input tokens {} at full price, {} written to and {} read from \
             the prompt cache; output {}",
            self.turns_mean,
            self.input_tokens,
            self.cache_write_tokens,
            self.cache_read_tokens,
            self.output_tokens
        ));
        if let Some(c) = self.cost_usd {
            t.push_str(&format!("; cost ${c:.3}"));
        }
        t.push('\n');
        t.push_str(&format!(
            "No SQL in the answer: {}; model errors: {}; final fix still failing in the sandbox: \
             {}\n",
            self.no_sql, self.model_errors, self.final_failed_in_sandbox
        ));
        if !self.unscored.is_empty() {
            t.push_str(&format!(
                "Not in the evaluator's output (counted as failed): {}\n",
                self.unscored.join(", ")
            ));
        }
        t
    }

    /// Paired comparison on the tasks both runs hold: (only self passed, only other passed, p).
    pub fn compare(&self, other: &CriticReport, ids: &BTreeSet<String>) -> (usize, usize, f64) {
        let b = ids
            .iter()
            .filter(|i| self.passed_ids.contains(*i) && !other.passed_ids.contains(*i))
            .count();
        let c = ids
            .iter()
            .filter(|i| !self.passed_ids.contains(*i) && other.passed_ids.contains(*i))
            .count();
        (b, c, stats::mcnemar_exact(b, c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> CriticTask {
        CriticTask {
            instance_id: serde_json::json!(7),
            dialect: "PostgreSQL".into(),
            version: "14.12".into(),
            db_id: "financial".into(),
            query: "Why does it fail?".into(),
            issue_sql: vec!["SELECT 1".into(), "SELECT 2".into()],
            preprocess_sql: vec![],
            clean_up_sql: vec![],
            category: "Query".into(),
            efficiency: false,
        }
    }

    #[test]
    fn the_baseline_prompt_is_birds_template_filled_in() {
        let p = baseline_prompt(&task(), "CREATE TABLE t (a int);");
        assert_eq!(
            p,
            "You are a SQL assistant. Your task is to understand user issue and correct their \
             problematic SQL given the database schema. Please wrap your corrected SQL with \
             ```sql\n[Your Fixed SQL]\n``` tags in your response.\n\n# Database Schema:\nCREATE \
             TABLE t (a int);\n\n# User issue:\nWhy does it fail?\n\n# Problematic SQL:\n```sql\n\
             SELECT 1\n```\n```sql\nSELECT 2\n```\n\n\n# Corrected SQL:\n"
        );
    }

    #[test]
    fn the_agent_prompt_keeps_birds_text_and_marks_the_schema_as_its_prefix() {
        let (p, prefix) = agent_prompt(&task(), "SCHEMA", 6, None);
        assert!(
            p.starts_with(&baseline_prompt(&task(), "SCHEMA").replace("# Corrected SQL:\n", ""))
        );
        assert!(p.ends_with("# Corrected SQL:\n"));
        assert!(p.contains("run_sql"));
        assert!(p[..prefix].ends_with("SCHEMA"));
    }

    #[test]
    fn blocks_are_extracted_as_birds_regex_does() {
        let r = "Text\n```sql\nSELECT 1;\n```\nthen ```SQL SELECT 2``` and\n```tool\n{}\n```\n\
                 ``` sql\n  UPDATE t SET a = 1  \n```\n```sqlite\nx\n```";
        assert_eq!(
            extract_blocks(r),
            vec!["SELECT 1;", "SELECT 2", "UPDATE t SET a = 1", "ite\nx"]
        );
        assert!(extract_blocks("no code").is_empty());
        assert!(extract_blocks("```sql\nunclosed").is_empty());
    }

    #[test]
    fn statements_split_at_top_level_semicolons_only() {
        let sql = "SELECT 'a;b', E'it\\'s;' ; -- c;d\nDO $$ BEGIN PERFORM 1; END $$;\n\
                   CREATE FUNCTION f() RETURNS int AS $body$ SELECT 1; $body$ LANGUAGE sql;\
                   /* x; /* y; */ z; */ SELECT \"q;\"";
        let s = split_statements(sql);
        assert_eq!(s.len(), 4, "{s:#?}");
        assert!(s[1].starts_with("-- c;d\nDO $$"));
        assert!(s[2].contains("$body$ SELECT 1; $body$"));
        assert!(s[3].ends_with("SELECT \"q;\""));
        assert_eq!(split_statements("SELECT $1, a$b FROM t; SELECT 2").len(), 2);
    }

    #[test]
    fn statements_that_would_escape_the_transaction_are_refused() {
        for s in [
            "COMMIT",
            "commit;",
            "END",
            "BEGIN",
            "start transaction",
            "ROLLBACK",
            "savepoint a",
            "PREPARE TRANSACTION 'x'",
            "VACUUM ANALYZE t",
            "CREATE DATABASE x",
            "DROP DATABASE x",
            "ALTER SYSTEM SET work_mem = '1GB'",
            "CREATE ROLE r",
            "ALTER ROLE r SUPERUSER",
            "CREATE INDEX CONCURRENTLY i ON t (a)",
            "CREATE UNIQUE INDEX CONCURRENTLY i ON t (a)",
            "DROP INDEX CONCURRENTLY i",
            "COPY t TO PROGRAM 'x'",
            "-- c\n/* d */ COMMIT",
        ] {
            assert!(refusal(s).is_some(), "{s}");
        }
        for s in [
            "SELECT 1",
            "DO $$ BEGIN PERFORM 1; END $$",
            "CREATE INDEX i ON t (a)",
            "CREATE TABLE ends (a int)",
            "UPDATE t SET a = CASE WHEN b THEN 1 END",
            "WITH x AS (SELECT 1) SELECT * FROM x",
            "ALTER TABLE t ADD COLUMN c int",
            "CREATE PREPARED_THING",
            "(SELECT 1)",
        ] {
            assert!(refusal(s).is_none(), "{s}");
        }
    }

    #[test]
    fn a_task_file_with_the_gold_is_refused() {
        let public = r#"{"instance_id": 0, "db_id": "financial", "query": "q", "issue_sql": ["SELECT 1"], "category": "Query", "efficiency": false}"#;
        assert_eq!(parse_tasks(public).unwrap().len(), 1);
        for field in GOLD_FIELDS {
            let gold = public.replace("\"query\"", &format!("\"{field}\": [], \"query\""));
            let e = parse_tasks(&gold).unwrap_err().to_string();
            assert!(e.contains(field), "{e}");
        }
    }

    #[test]
    fn measured_dml_matches_birds_prefix_rule() {
        assert!(is_measured_dml("  select 1"));
        assert!(is_measured_dml("WITH x AS (SELECT 1) SELECT 1"));
        assert!(!is_measured_dml("CREATE INDEX i ON t (a)"));
        assert!(!is_measured_dml("(SELECT 1)"));
    }

    struct FakeSandbox;
    impl Sandbox for FakeSandbox {
        fn run(&self, _: &str, _: &[String], stmts: &[String]) -> SandboxRun {
            SandboxRun {
                setup_error: None,
                statements: stmts
                    .iter()
                    .map(|s| {
                        if s.contains("year(") {
                            StmtOutcome::Error {
                                message: "function year(date) does not exist".into(),
                            }
                        } else if s.contains("bad") {
                            StmtOutcome::Error {
                                message: "syntax error".into(),
                            }
                        } else {
                            StmtOutcome::Rows {
                                columns: vec!["a".into()],
                                rows: vec![vec![Some("1".into())]],
                                total: 1,
                            }
                        }
                    })
                    .collect(),
            }
        }
        fn plan_cost(&self, _: &str, _: &[String], s: &[String]) -> Result<f64, String> {
            Ok(s.len() as f64)
        }
    }

    struct Scripted(std::sync::Mutex<Vec<&'static str>>);
    #[async_trait::async_trait]
    impl LlmProvider for Scripted {
        async fn complete(
            &self,
            _: &LlmRequest<'_>,
        ) -> Result<ekos_recovery::llm::LlmResponse, LlmError> {
            let next = self.0.lock().unwrap().remove(0);
            Ok(ekos_recovery::llm::LlmResponse {
                content: next.into(),
                model: "scripted".into(),
                input_tokens: 100,
                output_tokens: 10,
                ..Default::default()
            })
        }
        fn model_name(&self) -> &str {
            "scripted"
        }
    }

    fn agent_cfg() -> CriticConfig {
        CriticConfig {
            name: "t".into(),
            description: String::new(),
            strategy: CriticStrategy::Agent,
            schema_field: default_schema_field(),
            max_turns: 6,
            max_tokens: 1000,
            verify: true,
            show_issue_result: true,
            dialect_reference: false,
            llm: serde_json::Value::Null,
        }
    }

    #[tokio::test]
    async fn the_agent_tests_sends_back_errors_verifies_once_and_keeps_the_last_fix() {
        let llm = Scripted(std::sync::Mutex::new(vec![
            "```tool\n{\"tool\": \"run_sql\", \"args\": {\"sql\": \"SELECT 1\"}}\n```",
            "```sql\nSELECT bad\n```",
            "```sql\nSELECT 1\n```",
            "```sql\nSELECT 1\n```",
        ]));
        let o = solve(&llm, &task(), "S", Some(&FakeSandbox), &agent_cfg()).await;
        assert_eq!(o.error, None);
        assert_eq!(o.turns, 4);
        assert_eq!(o.tools, vec!["run_sql"]);
        assert_eq!(o.failed_submissions, 1);
        assert!(!o.final_failed);
        assert_eq!(o.pred_sqls, vec!["SELECT 1"]);
    }

    #[tokio::test]
    async fn a_missing_function_is_answered_with_the_sourced_replacement_only_when_asked() {
        let script = || {
            Scripted(std::sync::Mutex::new(vec![
                "```sql\nSELECT year(d) FROM t\n```",
                "```sql\nSELECT 1\n```",
                "```sql\nSELECT 1\n```",
            ]))
        };
        let mut cfg = agent_cfg();
        cfg.verify = false;
        let plain = solve(&script(), &task(), "S", Some(&FakeSandbox), &cfg).await;
        assert!(
            !plain
                .transcript
                .join("\n")
                .contains("extract(year FROM ts)")
        );
        cfg.dialect_reference = true;
        let o = solve(&script(), &task(), "S", Some(&FakeSandbox), &cfg).await;
        let all = o.transcript.join("\n");
        assert!(all.contains("extract(year FROM ts)"), "{all}");
        assert!(all.contains("postgresql.org/docs/14"), "{all}");
        assert_eq!(o.failed_submissions, 1);
    }

    #[tokio::test]
    async fn the_baseline_makes_one_call_and_takes_every_block() {
        let llm = Scripted(std::sync::Mutex::new(vec![
            "Fix:\n```sql\nSELECT 1;\n```\n```sql\nSELECT 2;\n```",
        ]));
        let mut cfg = agent_cfg();
        cfg.strategy = CriticStrategy::Baseline;
        let o = solve(&llm, &task(), "S", None, &cfg).await;
        assert_eq!(o.turns, 1);
        assert_eq!(o.pred_sqls, vec!["SELECT 1;", "SELECT 2;"]);
    }

    #[test]
    fn the_report_joins_statuses_and_counts_missing_ones_as_failed() {
        let mk = |id: i64, cat: &str| TaskOutcome {
            instance_id: serde_json::json!(id),
            db_id: "financial".into(),
            category: cat.into(),
            pred_sqls: vec!["SELECT 1".into()],
            turns: 1,
            calls: vec![CallStat {
                model: "m".into(),
                input_tokens: 1_000_000,
                output_tokens: 0,
                ..Default::default()
            }],
            ..TaskOutcome::default()
        };
        let outcomes = vec![mk(0, "Query"), mk(1, "Query"), mk(2, "Management")];
        let statuses = parse_statuses(
            "{\"instance_id\": 0, \"status\": \"success\"}\n{\"instance_id\": 1, \"status\": \"failed\"}\n",
        )
        .unwrap();
        let price = Price::from((0.1, 0.5));
        let r = CriticReport::assemble("c", &outcomes, &statuses, Some(&price));
        assert_eq!(
            r.overall,
            Rate {
                passed: 1,
                total: 3
            }
        );
        assert_eq!(
            r.by_category["Query"],
            Rate {
                passed: 1,
                total: 2
            }
        );
        assert_eq!(r.unscored, vec!["2"]);
        assert!((r.cost_usd.unwrap() - 0.3).abs() < 1e-9);
        assert!(r.render().contains("Success rate: 33.3% (1/3)"));
    }
}
