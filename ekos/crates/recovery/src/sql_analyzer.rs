//! `SqlAnalyzerPass` — extracts `KirObject`s (tables as entities) and
//! `KirRelationship`s (FK edges) from SQL DDL, then uses LLM to add
//! semantic names and descriptions.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{
    KirEvidence, KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind,
    SourceLocation,
};
use ekos_sql_dialect_sdk::SqlDialectParser;
use sqlparser::ast::{ColumnOption, Statement, TableConstraint};
use sqlparser::dialect::Dialect;
use sqlparser::parser::Parser;
use tracing::warn;
use uuid::Uuid;

use crate::llm::{LlmProvider, LlmRequest};

const SYSTEM_PROMPT: &str = r#"You are an expert database and domain modeler.
Given SQL DDL, identify the business domain entities and their semantic relationships.

For each table determine:
1. Whether it is a core business entity, a junction/mapping table, or a lookup/reference table.
2. The singular business-concept name (e.g. "Customer" not "customers").
3. The semantic meaning of each foreign-key relationship.

Respond ONLY with valid JSON in this exact schema — no markdown fences, no commentary:
{
  "entities": [
    {"table": "<table_name>", "entity_name": "<PascalCase>", "type": "core|junction|lookup", "description": "<one sentence>"}
  ],
  "relationships": [
    {"from_table": "<table>", "to_table": "<table>", "semantic_name": "<snake_case>", "description": "<one sentence>"}
  ]
}"#;

const PROMPT_VERSION: &str = "sql-analyzer-v1";

// ── Compiler pass ────────────────────────────────────────────────────────────

pub struct SqlAnalyzerPass {
    /// Human-readable name (usually the source file path).
    pass_id: String,
    /// SQL DDL content, already dialect-preprocessed (e.g. MySQL `DELIMITER` stripping) —
    /// see `SqlDialectParser::preprocess`.
    sql: String,
    /// Source file path for evidence records.
    source_path: String,
    /// LLM provider (may be a `CachedLlmProvider` wrapping `AnthropicProvider`).
    llm: Arc<dyn LlmProvider>,
    /// Resolved at construction time from a `SqlDialectParser` (RFC 0031) — which
    /// `sqlparser` dialect grammar to parse `sql` with.
    dialect: Box<dyn Dialect + Send + Sync>,
    /// The dialect's name, for a `SQL001` that says which grammar the file failed under.
    dialect_name: String,
    /// `COMMENT ON TABLE`/`COLUMN` text lifted from the raw SQL before `preprocess` removed it
    /// (RFC 0146 Phase 2). Applied to the graph after the structural parse, ahead of the LLM.
    comments: Vec<crate::sql_comments::SqlComment>,
    /// RFC 0323: what each MySQL `CREATE TABLE` states beyond its AST (engine, character sets,
    /// `ENUM` values, types as written), read from the raw file. Empty for other dialects.
    mysql_tables: Vec<ekos_mysqlpsm::ddl::TableAttrs>,
    /// Explicit output-token ceiling from `[llm] max-tokens` (RFC 0146 Phase 3). `None` — the
    /// normal case — means the budget is computed per file from the size of the graph.
    max_tokens_override: Option<u32>,
}

impl SqlAnalyzerPass {
    pub fn new(
        source_path: impl Into<String>,
        sql: impl Into<String>,
        llm: Arc<dyn LlmProvider>,
        dialect_parser: &dyn SqlDialectParser,
    ) -> Self {
        let source_path = source_path.into();
        let pass_id = format!("sql-analyzer:{source_path}");
        let raw_sql: String = sql.into();
        // RFC 0146 Phase 2: harvest `COMMENT ON` text from the *raw* file first. Phase 1's
        // `preprocess` strips those statements so the rest of the file can parse, so this is the
        // only point at which the schema's own documentation is still present.
        let mut comments = crate::sql_comments::extract_sql_comments(&raw_sql);
        let mysql_tables = if crate::MySqlAnalyzerPass::applies_to(dialect_parser.name()) {
            let tables = ekos_mysqlpsm::ddl::create_tables(
                &raw_sql,
                ekos_mysqlpsm::Flavor::of(dialect_parser.name()),
            );
            comments.extend(crate::sql_comments::mysql_comments(&tables, &raw_sql));
            tables
        } else {
            vec![]
        };
        let preprocessed = dialect_parser.preprocess(&raw_sql);
        Self {
            pass_id,
            sql: preprocessed,
            comments,
            mysql_tables,
            source_path,
            llm,
            dialect: dialect_parser.sqlparser_dialect(),
            dialect_name: dialect_parser.name().to_string(),
            max_tokens_override: None,
        }
    }

    /// Pins the LLM output-token ceiling instead of letting the pass size it per file
    /// (`[llm] max-tokens`, RFC 0146 Phase 3). Additive so no existing caller changes.
    pub fn with_max_tokens(mut self, max_tokens: Option<u32>) -> Self {
        self.max_tokens_override = max_tokens;
        self
    }
}

/// Output-token ceiling for one file's semantic-enrichment call.
///
/// The response must carry one JSON object per table and one per foreign key, so the budget has to
/// scale with the schema — a fixed ceiling is wrong in both directions at once. RFC 0146 Phase 3
/// replaced a hardcoded 4,096, which was generous for a 3-table migration and far too small for
/// LedgerSMB's `Pg-database.sql` (158 tables, 214 foreign keys): that file's enrichment came back
/// empty or covering a fraction of the schema, with no diagnostic, on three separate real runs.
///
/// `PER_ITEM_TOKENS` is measured against the prompt's own output schema — an entity line
/// (`{"table":…,"entity_name":…,"type":…,"description":"<one sentence>"}`) runs 40-60 tokens, so 80
/// leaves room for a long table name and a wordy sentence. Reasoning models spend hidden tokens
/// from the same budget, which the headroom also absorbs.
///
/// The floor keeps small files exactly where they were. The ceiling is a cost guard: a runaway
/// response is capped, and a schema big enough to need more should say so explicitly via
/// `[llm] max-tokens`.
///
/// `MAX_TOKENS` is calibrated against that same file rather than guessed. A first cut set it to
/// 16,384, which silently clamped the formula's own 30,272 estimate to half and reproduced the
/// original failure exactly — an empty response and `SQL002`. Re-running with an explicit
/// `[llm] max-tokens = 32768` named 157 of the 158 tables, so the formula had been right and the
/// guard was wrong. 32,768 is set here to let a schema of this size through untouched.
pub fn enrichment_token_budget(tables: usize, relationships: usize) -> u32 {
    const BASE_TOKENS: u32 = 512;
    const PER_ITEM_TOKENS: u32 = 80;
    const MIN_TOKENS: u32 = 4_096;
    const MAX_TOKENS: u32 = 32_768;

    let items = (tables + relationships) as u32;
    BASE_TOKENS
        .saturating_add(PER_ITEM_TOKENS.saturating_mul(items))
        .clamp(MIN_TOKENS, MAX_TOKENS)
}

#[async_trait]
impl CompilerPass for SqlAnalyzerPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    /// `v7` = RFC 0245: a `Table` records its whole `primary_key` (composite too) and its
    /// `unique_keys`, which an Apache Ossie export needs and per-column flags cannot state.
    /// `v6` = RFC 0241 §6: `COMMENT ON` reaches tables and columns declared with quoted
    /// identifiers (their names keep the quotes; the comment's do not), which it silently missed.
    /// `v5` = RFC 0210: every `Table` records the `dialect` it was read under.
    /// `v4` = RFC 0176: per-statement fallback and `ALTER TABLE … ADD … FOREIGN KEY`.
    /// `v3` = RFC 0170 Phase 3: a seed row cites its own line. `v2` = RFC 0170: `Table` objects gained `check_constraints`, `seed_rows` and column
    /// `not_null`/`primary_key`/`unique`/`description_line`. `cache_inputs` hashes only the SQL, so
    /// without this a workspace recovered before 0170 keeps serving tables without them.
    fn version(&self) -> &str {
        // v8: RFC 0323 — MySQL table and column attributes and `COMMENT` clauses.
        "v8"
    }

    fn cache_inputs(&self) -> Vec<String> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(self.dialect_name.as_bytes());
        hasher.update(self.sql.as_bytes());
        vec![hex::encode(hasher.finalize())]
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        // ── Structural parse ────────────────────────────────────────────────
        let (mut graph, report) =
            parse_ddl_structural_report(&self.sql, &self.source_path, &*self.dialect);

        if let Some(message) = report.skipped_message(&self.source_path) {
            ctx.diagnostics.lock().unwrap().warning("SQL005", message);
        }

        if graph.objects.is_empty() {
            ctx.diagnostics.lock().unwrap().warning(
                "SQL001",
                no_tables_message(&self.sql, &self.source_path, &self.dialect_name, &report),
            );
            return Ok(());
        }
        stamp_dialect(&mut graph, &self.dialect_name);
        apply_mysql_attributes(&mut graph, &self.mysql_tables);

        // ── Author-written descriptions (RFC 0146 Phase 2) ──────────────────
        // Applied before the LLM so generated prose can never displace the schema's own
        // documentation — see `apply_sql_comments`.
        let described = apply_sql_comments(&mut graph, &self.comments, &self.source_path);
        if described > 0 {
            tracing::debug!(
                "sql-analyzer: {described} description(s) recovered from COMMENT ON in {}",
                self.source_path
            );
        }

        // ── LLM semantic enrichment ─────────────────────────────────────────
        let table_count = graph
            .objects
            .iter()
            .filter(|o| o.kind == ObjectKind::Table)
            .count();
        let max_tokens = self
            .max_tokens_override
            .unwrap_or_else(|| enrichment_token_budget(table_count, graph.relationships.len()));

        let req = LlmRequest {
            cache_prefix: None,
            system: SYSTEM_PROMPT,
            user: &self.sql,
            prompt_version: PROMPT_VERSION,
            max_tokens,
            history: &[],
        };

        match self.llm.complete(&req).await {
            Ok(resp) => {
                let hit_ceiling = resp.output_tokens >= max_tokens;
                match apply_llm_enrichment(&mut graph, &resp.content) {
                    Ok(named) => {
                        // RFC 0146 Phase 3: partial enrichment used to be completely silent. On a
                        // real LedgerSMB run the model described 24 of 192 tables and nothing
                        // reported it — worse than an outright failure, because the gap looks
                        // exactly like a schema that simply has no descriptions.
                        if named < table_count {
                            let cause = if hit_ceiling {
                                format!(
                                    " (response hit the {max_tokens}-token ceiling — raise `[llm] max-tokens`)"
                                )
                            } else {
                                String::new()
                            };
                            ctx.diagnostics.lock().unwrap().warning(
                                "SQL004",
                                format!(
                                    "LLM enrichment named {named} of {table_count} tables in {}{cause}",
                                    self.source_path
                                ),
                            );
                        }
                    }
                    Err(e) => {
                        let cause = if hit_ceiling {
                            format!(
                                " (response hit the {max_tokens}-token ceiling — raise `[llm] max-tokens`)"
                            )
                        } else {
                            String::new()
                        };
                        ctx.diagnostics.lock().unwrap().warning(
                            "SQL002",
                            format!(
                                "LLM enrichment parse failed for {}: {e}{cause}",
                                self.source_path
                            ),
                        );
                    }
                }
            }
            Err(e) => {
                ctx.diagnostics.lock().unwrap().warning(
                    "SQL003",
                    format!(
                        "LLM call failed for {} (structural analysis still applied): {e}",
                        self.source_path
                    ),
                );
            }
        }

        // ── Write KnowledgeArtifact ─────────────────────────────────────────
        let knowledge = ekos_artifact::KnowledgeArtifact::new(
            &self.pass_id,
            vec![], // input IDs wired in Phase 9 when we thread artifact IDs through
            graph,
        );
        let json = serde_json::to_value(&knowledge)
            .map_err(|e| PassError::failed(format!("serialize KnowledgeArtifact: {e}")))?;
        ctx.artifact_store
            .write(&knowledge.id, &json)
            .map_err(|e| PassError::failed(format!("write artifact: {e}")))?;

        tracing::info!(
            pass = %self.pass_id,
            objects = knowledge.content.kir.objects.len(),
            relationships = knowledge.content.kir.relationships.len(),
            "sql-analyzer complete"
        );
        Ok(())
    }
}

// ── Deterministic ids (RFC 0076) ─────────────────────────────────────────────
//
// `parse_ddl_structural` used to let `KirObject::new`/`KirRelationship::new` mint their default
// random ids — unlike every sibling analyzer in this crate (`clickhouse_analyzer.rs`,
// `crate_topology_analyzer.rs`, `local_docs_analyzer.rs`, `git_analyzer.rs`, `github_analyzer.rs`,
// `cicd_analyzer.rs`, `dependency_analyzer.rs`, `confluence_analyzer.rs`,
// `document_semantics_analyzer.rs`, `crypto_analyzer.rs`), which all assign a deterministic id.
// Found live, on a real project re-recovered a second time months after its first `ekos recover`
// run: every one of that workspace's real tables existed twice in the ledger, with two different
// random ids, because `append_object`'s `(id, content_signature)` versioning (RFC 0015) never
// recognized the freshly re-parsed `Table` as "the same one" already committed. The exact failure
// class RFC 0072 root-caused for `crate_topology_analyzer.rs`'s `DependsOn` edges — this is its
// `Table`/`ForeignKey` counterpart.

/// A table is a boolean fact per normalized name within this pass — no legitimate multiplicity,
/// so this is exactly the shape RFC 0072 established as safe to key on a stable id. Lowercased to
/// match `parse_ddl_structural`'s own internal `table_ids` lookup convention (unquoted SQL
/// identifiers are case-folded by most real dialects). Prefixed distinctly from
/// `clickhouse_analyzer.rs`'s own `table_kir_id` (`"clickhouse:"`) so a same-named table recovered
/// by each analyzer never silently collides onto one id — two tables from two different systems
/// merging is RFC 0029 cross-system identity's job, never an accidental hash collision.
fn table_kir_id(table_name: &str) -> KirId {
    KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("sql-analyzer-table:{}", table_name.to_lowercase()).as_bytes(),
    ))
}

/// Unlike `table_kir_id`, `(from, to)` alone is **not** safe here — RFC 0072 found a real,
/// already-shipped case where it isn't: a table with two FK columns to the same target table
/// produces two real, distinct `ForeignKey` edges sharing the same `(from, to)` pair, distinguished
/// only by which columns are involved. `fk_desc` (`"from.col → to.col"`, already computed by every
/// caller) is exactly that distinguishing signal, so it's part of the id input, not just the
/// evidence text.
fn foreign_key_kir_id(from: KirId, to: KirId, fk_desc: &str) -> KirId {
    KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("sql-analyzer-fk:{from}:{to}:{fk_desc}").as_bytes(),
    ))
}

// ── Structural DDL parser ────────────────────────────────────────────────────

/// Parse SQL DDL and return a `KirGraph` with tables as `KirObject`s and FK
/// constraints as `KirRelationship`s. No LLM; pure structural extraction.
///
/// RFC 0210: the dialect a definition was read under. Two engines' definitions of one table share
/// its id (see [`table_kir_id`]), and `conflicts::duplicate_definitions` compares only claims made
/// under the same dialect — `NUMBER(10)` for Oracle and `NUMERIC(10)` for PostgreSQL describe two
/// databases, not one disputed column.
pub fn stamp_dialect(graph: &mut KirGraph, dialect_name: &str) {
    for o in graph
        .objects
        .iter_mut()
        .filter(|o| o.kind == ObjectKind::Table)
    {
        o.properties
            .insert("dialect".to_string(), serde_json::json!(dialect_name));
    }
}

/// `dialect` (RFC 0031) is resolved by the caller — `recover.rs` via the dialect registry, or
/// `&GenericDialect {}` directly for ANSI-baseline callers/tests that don't need the full
/// `SqlDialectParser` machinery.
pub fn parse_ddl_structural(sql: &str, source_path: &str, dialect: &dyn Dialect) -> KirGraph {
    parse_ddl_structural_report(sql, source_path, dialect).0
}

/// One statement the per-statement fallback could not parse (RFC 0176).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedStatement {
    /// 1-based line of the statement's first word.
    pub line: usize,
    /// Its first few words, on one line — enough to recognise it.
    pub head: String,
    pub error: String,
}

/// What [`parse_ddl_structural_report`] did with a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DdlParseReport {
    /// Statements the fallback looked at. Zero when the file parsed whole.
    pub statements: usize,
    pub skipped: Vec<SkippedStatement>,
    /// Set when nothing could be parsed at all: the whole-file error.
    pub failed: Option<String>,
}

impl DdlParseReport {
    /// The `SQL005` line, when statements were skipped.
    pub fn skipped_message(&self, source_path: &str) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        let tables = self
            .skipped
            .iter()
            .filter(|s| is_create_table(&s.head))
            .count();
        let mut msg = format!(
            "{source_path}: {} of {} statements were not parsed and skipped",
            self.skipped.len(),
            self.statements
        );
        if tables > 0 {
            msg.push_str(&format!(
                " — {tables} of them CREATE TABLE, so those tables are missing"
            ));
        }
        for s in self.skipped.iter().take(3) {
            msg.push_str(&format!("; line {}: `{}` — {}", s.line, s.head, s.error));
        }
        if self.skipped.len() > 3 {
            msg.push_str(&format!("; and {} more", self.skipped.len() - 3));
        }
        Some(msg)
    }
}

fn is_create_table(head: &str) -> bool {
    let words: Vec<String> = head
        .split_whitespace()
        .take(5)
        .map(str::to_ascii_uppercase)
        .collect();
    words.first().is_some_and(|w| w == "CREATE") && words.iter().any(|w| w == "TABLE")
}

/// `CREATE … TABLE` statements in `sql`, counted on code only (not inside strings, comments or
/// dollar-quoted bodies).
fn create_table_statements(sql: &str) -> usize {
    use ekos_sql_dialect_sdk::lex;
    let chars: Vec<char> = sql.chars().collect();
    lex::statement_spans(&chars)
        .into_iter()
        .filter(|&(start, end)| {
            let from = lex::skip_trivia(&chars, start).min(end);
            let head: String = chars[from..end].iter().take(80).collect();
            is_create_table(&head)
        })
        .count()
}

/// The `SQL001` line. A file that states tables and yields none is almost always parsed under the
/// wrong dialect, and "no tables found" reads as "this file has no schema" (RFC 0176).
fn no_tables_message(
    sql: &str,
    source_path: &str,
    dialect_name: &str,
    report: &DdlParseReport,
) -> String {
    let stated = create_table_statements(sql);
    if stated == 0 {
        return format!("no tables found in {source_path}");
    }
    let error = report
        .skipped
        .iter()
        .find(|s| is_create_table(&s.head))
        .map(|s| format!("line {}: {}", s.line, s.error))
        .or_else(|| report.failed.clone())
        .unwrap_or_else(|| "no parse error was recorded".to_string());
    format!(
        "no tables recovered from {source_path}, though it contains {stated} CREATE TABLE \
         statement(s): none parsed under dialect {dialect_name:?}. Check \
         [[recover.sql.dialect-rules]] in ekos.toml. First error — {error}"
    )
}

/// RFC 0176: parse what can be parsed. Each top-level statement is tried alone; one that fails is
/// blanked out — spaces, line breaks kept — and the blanked file is parsed whole, so every line
/// number downstream is still the file's own.
fn parse_statement_by_statement(
    sql: &str,
    dialect: &dyn Dialect,
) -> Option<(Vec<Statement>, DdlParseReport)> {
    use ekos_sql_dialect_sdk::lex;
    let chars: Vec<char> = sql.chars().collect();
    let spans = lex::statement_spans(&chars);
    let mut blanked = chars.clone();
    let mut report = DdlParseReport::default();
    for (start, end) in spans {
        let from = lex::skip_trivia(&chars, start).min(end);
        if chars[from..end]
            .iter()
            .all(|c| c.is_whitespace() || *c == ';')
        {
            continue;
        }
        report.statements += 1;
        let text: String = chars[start..end].iter().collect();
        let Err(e) = Parser::parse_sql(dialect, &text) else {
            continue;
        };
        for c in &mut blanked[start..end] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        let head: String = chars[from..end].iter().collect();
        let head = head
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ");
        report.skipped.push(SkippedStatement {
            line: chars[..from].iter().filter(|c| **c == '\n').count() + 1,
            head: head.chars().take(80).collect(),
            error: e.to_string(),
        });
    }
    if report.skipped.len() == report.statements {
        return None;
    }
    let text: String = blanked.into_iter().collect();
    Parser::parse_sql(dialect, &text).ok().map(|s| (s, report))
}

/// [`parse_ddl_structural`], with an account of what could not be parsed (RFC 0176).
pub fn parse_ddl_structural_report(
    sql: &str,
    source_path: &str,
    dialect: &dyn Dialect,
) -> (KirGraph, DdlParseReport) {
    let mut graph = KirGraph::new();
    let mut report = DdlParseReport::default();

    let Some(stmts) = parse_ddl_statements(sql, source_path, dialect, &mut report) else {
        return (graph, report);
    };

    // First pass: create KirObject per table, collect name → KirId mapping.
    let mut table_ids: HashMap<String, KirId> = HashMap::new();

    for stmt in &stmts {
        if let Statement::CreateTable(ct) = stmt {
            let table_name = ct.name.to_string();
            let ev = KirEvidence::new(
                SourceLocation::file(source_path),
                format!("CREATE TABLE {table_name}"),
            );
            let ev_id = graph.add_evidence(ev);

            let mut obj = KirObject::new(&table_name, ObjectKind::Table).with_evidence(ev_id);
            obj.id = table_kir_id(&table_name);
            obj.properties.insert("columns".into(), columns_json(ct));
            insert_table_keys(&mut obj, ct);
            let checks = check_constraints_json(ct, &table_name, source_path);
            if checks.as_array().is_some_and(|a| !a.is_empty()) {
                obj.properties.insert("check_constraints".into(), checks);
            }
            let obj_id = graph.add_object(obj);
            table_ids.insert(table_name.to_lowercase(), obj_id);
        }
    }

    // RFC 0170: literal rows inserted into a table this file creates — a lookup table's seed
    // (`INSERT INTO entity_class (id, class) VALUES (1, 'Vendor')`) is where a code's meaning is.
    let seeds = seed_rows(&stmts, &graph, source_path, sql);
    for obj in &mut graph.objects {
        if let Some(rows) = seeds.get(&obj.name.to_lowercase()) {
            obj.properties
                .insert("seed_rows".into(), serde_json::Value::Array(rows.clone()));
        }
    }

    // Second pass: extract FK constraints into KirRelationship.
    let mut fks = ForeignKeys {
        graph: &mut graph,
        source_path,
        table_ids: &table_ids,
    };
    for stmt in &stmts {
        match stmt {
            Statement::CreateTable(ct) => fks.in_create_table(ct),
            // RFC 0176: `ALTER TABLE a ADD [CONSTRAINT …] FOREIGN KEY (…) REFERENCES b (…)` —
            // how `pg_dump` states every foreign key.
            Statement::AlterTable {
                name, operations, ..
            } => fks.in_alter_table(&name.to_string().to_lowercase(), operations),
            _ => {}
        }
    }

    (graph, report)
}

/// The file's statements: parsed whole, else with synthetic separators, else one statement at a
/// time (`report` then says which were skipped). `None` when nothing parses; `report.failed`
/// carries the first error.
fn parse_ddl_statements(
    sql: &str,
    source_path: &str,
    dialect: &dyn Dialect,
    report: &mut DdlParseReport,
) -> Option<Vec<Statement>> {
    let first_err = match Parser::parse_sql(dialect, sql) {
        Ok(s) => return Some(s),
        Err(e) => e,
    };
    // Fallback (GitHub issue #3): some hand-written scripts omit `;` between top-level
    // statements — retry once with synthetic separators inserted. See `statement_repair`'s doc
    // comment for why this is only attempted after the unmodified text has already failed to
    // parse.
    let repaired = crate::statement_repair::ensure_statement_separators(sql);
    if let Ok(s) = Parser::parse_sql(dialect, &repaired) {
        return Some(s);
    }
    if let Some((s, r)) = parse_statement_by_statement(sql, dialect) {
        *report = r;
        return Some(s);
    }
    warn!("sqlparser failed on {source_path}: {first_err}; falling back to empty graph");
    report.failed = Some(first_err.to_string());
    None
}

/// Where foreign keys are written, and the tables this file created.
struct ForeignKeys<'a> {
    graph: &'a mut KirGraph,
    source_path: &'a str,
    table_ids: &'a HashMap<String, KirId>,
}

impl ForeignKeys<'_> {
    /// One foreign-key edge, when both tables are ones this file created.
    fn add(
        &mut self,
        from_name: &str,
        from_cols: &str,
        foreign_table: &sqlparser::ast::ObjectName,
        ref_cols: &str,
    ) {
        let to_name = foreign_table.to_string().to_lowercase();
        let (Some(&from_id), Some(&to_id)) =
            (self.table_ids.get(from_name), self.table_ids.get(&to_name))
        else {
            return;
        };
        add_fk_relationship(
            self.graph,
            self.source_path,
            from_id,
            to_id,
            from_name,
            from_cols,
            &to_name,
            ref_cols,
        );
    }

    /// Table-level `FOREIGN KEY (col) REFERENCES tbl(col)` and inline `col INT REFERENCES tbl(id)`.
    fn in_create_table(&mut self, ct: &sqlparser::ast::CreateTable) {
        let from_name = ct.name.to_string().to_lowercase();
        for constraint in &ct.constraints {
            if let TableConstraint::ForeignKey {
                foreign_table,
                referred_columns,
                columns: fk_columns,
                ..
            } = constraint
            {
                self.add(
                    &from_name,
                    &col_names(fk_columns),
                    foreign_table,
                    &col_names(referred_columns),
                );
            }
        }
        for col in &ct.columns {
            for opt in &col.options {
                if let ColumnOption::ForeignKey {
                    foreign_table,
                    referred_columns,
                    ..
                } = &opt.option
                {
                    let ref_cols = if referred_columns.is_empty() {
                        "id".to_string()
                    } else {
                        col_names(referred_columns)
                    };
                    self.add(&from_name, &col.name.value, foreign_table, &ref_cols);
                }
            }
        }
    }

    fn in_alter_table(
        &mut self,
        from_name: &str,
        operations: &[sqlparser::ast::AlterTableOperation],
    ) {
        for op in operations {
            if let sqlparser::ast::AlterTableOperation::AddConstraint(
                TableConstraint::ForeignKey {
                    foreign_table,
                    referred_columns,
                    columns: fk_columns,
                    ..
                },
            ) = op
            {
                self.add(
                    from_name,
                    &col_names(fk_columns),
                    foreign_table,
                    &col_names(referred_columns),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_fk_relationship(
    graph: &mut KirGraph,
    source_path: &str,
    from_id: KirId,
    to_id: KirId,
    from_name: &str,
    from_col: &str,
    to_name: &str,
    to_col: &str,
) {
    let fk_desc = format!("{from_name}.{from_col} → {to_name}.{to_col}");
    let ev = KirEvidence::new(SourceLocation::file(source_path), fk_desc.clone());
    let ev_id = graph.add_evidence(ev);
    let mut rel = KirRelationship::new(RelationshipKind::ForeignKey, from_id, to_id);
    rel.id = foreign_key_kir_id(from_id, to_id, &fk_desc);
    rel.properties
        .insert("fk_desc".into(), serde_json::Value::String(fk_desc));
    rel.evidence.push(ev_id);
    graph.add_relationship(rel);
}

fn col_names(cols: &[sqlparser::ast::Ident]) -> String {
    cols.iter()
        .map(|c| c.value.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// RFC 0245: the table's keys as the schema states them, composite ones included —
/// `primary_key: [col, …]` and `unique_keys: [[col, …], …]`. A column-level `PRIMARY KEY` /
/// `UNIQUE` counts as a one-column key. Names keep the schema's spelling; nothing is inferred.
fn insert_table_keys(obj: &mut KirObject, ct: &sqlparser::ast::CreateTable) {
    use sqlparser::ast::ColumnOption;
    let mut primary_key: Vec<String> = Vec::new();
    let mut unique_keys: Vec<Vec<String>> = Vec::new();
    for c in &ct.constraints {
        match c {
            TableConstraint::PrimaryKey { columns, .. } if primary_key.is_empty() => {
                primary_key = columns.iter().map(|c| c.value.clone()).collect();
            }
            TableConstraint::Unique { columns, .. } => {
                unique_keys.push(columns.iter().map(|c| c.value.clone()).collect());
            }
            _ => {}
        }
    }
    for c in &ct.columns {
        for o in &c.options {
            if let ColumnOption::Unique { is_primary, .. } = &o.option {
                if *is_primary {
                    if primary_key.is_empty() {
                        primary_key = vec![c.name.value.clone()];
                    }
                } else {
                    unique_keys.push(vec![c.name.value.clone()]);
                }
            }
        }
    }
    unique_keys.retain(|k| !k.is_empty());
    unique_keys.dedup();
    if !primary_key.is_empty() {
        obj.properties
            .insert("primary_key".into(), serde_json::json!(primary_key));
    }
    if !unique_keys.is_empty() {
        obj.properties
            .insert("unique_keys".into(), serde_json::json!(unique_keys));
    }
}

fn columns_json(ct: &sqlparser::ast::CreateTable) -> serde_json::Value {
    use sqlparser::ast::ColumnOption;
    // RFC 0170: the column constraints the schema states — candidate `required`/`identifier`
    // facts for a LinkML export. Table-level `PRIMARY KEY (a)`/`UNIQUE (a)` on a single column
    // count for that column; a composite key says nothing about any one column alone.
    let mut table_pk: Vec<String> = Vec::new();
    let mut table_unique: Vec<String> = Vec::new();
    for c in &ct.constraints {
        match c {
            TableConstraint::PrimaryKey { columns, .. } if columns.len() == 1 => {
                table_pk.push(columns[0].value.to_lowercase())
            }
            TableConstraint::Unique { columns, .. } if columns.len() == 1 => {
                table_unique.push(columns[0].value.to_lowercase())
            }
            _ => {}
        }
    }
    let cols: Vec<serde_json::Value> = ct
        .columns
        .iter()
        .map(|c| {
            let lower = c.name.value.to_lowercase();
            let mut not_null = false;
            let mut primary_key = table_pk.contains(&lower);
            let mut unique = table_unique.contains(&lower);
            for o in &c.options {
                match &o.option {
                    ColumnOption::NotNull => not_null = true,
                    ColumnOption::Unique { is_primary, .. } => {
                        if *is_primary {
                            primary_key = true;
                        } else {
                            unique = true;
                        }
                    }
                    _ => {}
                }
            }
            let mut col = serde_json::json!({
                "name": c.name.value,
                "data_type": c.data_type.to_string(),
            });
            for (k, v) in [
                ("not_null", not_null || primary_key),
                ("primary_key", primary_key),
                ("unique", unique),
            ] {
                if v {
                    col[k] = serde_json::Value::Bool(true);
                }
            }
            col
        })
        .collect();
    serde_json::Value::Array(cols)
}

/// The most seed rows kept per table: reference data, not a data dump.
const MAX_SEED_ROWS: usize = 200;

/// RFC 0170: `INSERT … VALUES` rows of literals into tables `graph` already holds, per lower-cased
/// table name, each `{"path", "line", "values": {column: literal}}`. Columns come from the `INSERT`'s own
/// list, else the table's declared order. A row with any non-literal value is skipped whole.
fn seed_rows(
    stmts: &[Statement],
    graph: &KirGraph,
    source_path: &str,
    sql: &str,
) -> HashMap<String, Vec<serde_json::Value>> {
    let sql_lines: Vec<&str> = sql.lines().collect();
    use sqlparser::ast::SetExpr;
    let declared: HashMap<String, Vec<String>> = graph
        .objects
        .iter()
        .filter(|o| o.kind == ObjectKind::Table)
        .map(|o| {
            let cols = o
                .properties
                .get("columns")
                .and_then(|c| c.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|c| c["name"].as_str().map(str::to_lowercase))
                        .collect()
                })
                .unwrap_or_default();
            (o.name.to_lowercase(), cols)
        })
        .collect();
    let mut out: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    for stmt in stmts {
        let Statement::Insert(ins) = stmt else {
            continue;
        };
        let table = ins.table_name.to_string().to_lowercase();
        let Some(table_cols) = declared.get(&table) else {
            continue;
        };
        let Some(SetExpr::Values(values)) = ins.source.as_ref().map(|q| &*q.body) else {
            continue;
        };
        let cols: Vec<String> = if ins.columns.is_empty() {
            table_cols.clone()
        } else {
            ins.columns.iter().map(|c| c.value.to_lowercase()).collect()
        };
        let line = ins
            .table_name
            .0
            .last()
            .map(|i| i.span.start.line)
            .unwrap_or_default();
        let rows = out.entry(table).or_default();
        // sqlparser 0.53 gives a literal no span, so each row's own line is found in the text: the
        // first line at or after the previous row's that holds the row's first string literal
        // (else its first literal). A row that cannot be found cites the `INSERT` line.
        let mut cursor = line.max(1) as usize - 1;
        for row in &values.rows {
            if rows.len() >= MAX_SEED_ROWS {
                break;
            }
            if row.len() > cols.len() {
                continue;
            }
            let lits: Option<Vec<String>> =
                row.iter().map(crate::sql_predicates::literal).collect();
            let Some(lits) = lits else {
                continue;
            };
            let needle = lits
                .iter()
                .find(|l| l.starts_with('\''))
                .or(lits.first())
                .cloned()
                .unwrap_or_default();
            let row_line = sql_lines
                .iter()
                .enumerate()
                .skip(cursor)
                .find(|(_, text)| !needle.is_empty() && text.contains(needle.as_str()))
                .map(|(i, _)| i);
            let row_line = match row_line {
                Some(i) => {
                    cursor = i;
                    i as u64 + 1
                }
                None => line,
            };
            let map: serde_json::Map<String, serde_json::Value> = cols
                .iter()
                .zip(lits)
                .map(|(c, v)| (c.clone(), serde_json::Value::String(v)))
                .collect();
            rows.push(serde_json::json!({"path": source_path, "line": row_line, "values": map}));
        }
    }
    out.retain(|_, v| !v.is_empty());
    out
}

/// RFC 0170: every `CHECK` on a table — column-level or table-level — as the constraint text and
/// its normalized predicates, columns resolved to the table. Lines are those of the parsed text.
fn check_constraints_json(
    ct: &sqlparser::ast::CreateTable,
    table: &str,
    source_path: &str,
) -> serde_json::Value {
    use sqlparser::ast::ColumnOption;
    let table = table.to_lowercase();
    let mut out = Vec::new();
    let mut push = |name: Option<&sqlparser::ast::Ident>, expr: &sqlparser::ast::Expr| {
        let sites = crate::sql_predicates::check_predicates(&table, expr);
        let line = sites.iter().map(|s| s.line).filter(|l| *l > 0).min();
        out.push(serde_json::json!({
            "name": name.map(|n| n.value.clone()),
            "path": source_path,
            "expression": expr.to_string(),
            "line": line,
            "predicates": crate::sql_predicates::predicates_json(&sites, 1),
        }));
    };
    for c in &ct.columns {
        for o in &c.options {
            if let ColumnOption::Check(expr) = &o.option {
                push(o.name.as_ref(), expr);
            }
        }
    }
    for c in &ct.constraints {
        if let TableConstraint::Check { name, expr } = c {
            push(name.as_ref(), expr);
        }
    }
    serde_json::Value::Array(out)
}

// ── Author-written description application (RFC 0146 Phase 2) ────────────────

/// Property carrying a description that came from the schema itself rather than from a model.
/// Kept distinct from `description` so the provenance survives into the ledger and a consumer can
/// tell an observed fact from an inferred one without consulting evidence records.
const SQL_COMMENT_PROPERTY: &str = "sql_comment";

/// Attaches `COMMENT ON` text to the matching `Table` objects and their columns, with a
/// `KirEvidence` record pointing at the exact source line.
///
/// Returns how many descriptions were applied.
///
/// Table matching is case-insensitive and ignores schema qualification, because DDL recovery keys
/// `Table` objects on the bare name `CREATE TABLE` used while `COMMENT ON` frequently qualifies it
/// (`public.account`). A comment naming a table this file does not create is skipped rather than
/// creating a bare object — the comment is evidence *about* a table, not evidence that one exists.
fn apply_sql_comments(
    graph: &mut KirGraph,
    comments: &[crate::sql_comments::SqlComment],
    source_path: &str,
) -> usize {
    use crate::sql_comments::CommentTarget;

    let mut applied = 0;

    for comment in comments {
        let bare = unquoted(comment.bare_table()).to_lowercase();
        let Some(obj_index) = graph.objects.iter().position(|o| {
            o.kind == ObjectKind::Table
                && unquoted(o.name.rsplit('.').next().unwrap_or(&o.name))
                    .eq_ignore_ascii_case(&bare)
        }) else {
            continue;
        };

        let fragment = match (&comment.target, comment.inline) {
            (CommentTarget::Table(t), false) => format!("COMMENT ON TABLE {t} IS {}", comment.text),
            (CommentTarget::Column { table, column }, false) => {
                format!("COMMENT ON COLUMN {table}.{column} IS {}", comment.text)
            }
            // RFC 0323: MySQL's clause inside `CREATE TABLE`.
            (CommentTarget::Table(t), true) => {
                format!("CREATE TABLE {t} … COMMENT '{}'", comment.text)
            }
            (CommentTarget::Column { table, column }, true) => {
                format!(
                    "CREATE TABLE {table} ({column} … COMMENT '{}')",
                    comment.text
                )
            }
        };
        let ev = KirEvidence::new(SourceLocation::at(source_path, comment.line), fragment);
        let ev_id = graph.add_evidence(ev);

        let obj = &mut graph.objects[obj_index];
        match &comment.target {
            CommentTarget::Table(_) => {
                obj.properties.insert(
                    SQL_COMMENT_PROPERTY.into(),
                    serde_json::Value::String(comment.text.clone()),
                );
                obj.properties.insert(
                    "description".into(),
                    serde_json::Value::String(comment.text.clone()),
                );
                obj.evidence.push(ev_id);
                applied += 1;
            }
            CommentTarget::Column { column, .. } => {
                if apply_column_comment(obj, column, &comment.text, source_path, comment.line) {
                    obj.evidence.push(ev_id);
                    applied += 1;
                }
            }
        }
    }

    applied
}

/// `"name"` → `name`. A table or column declared with a quoted identifier keeps its quotes in
/// its object name, while `COMMENT ON` targets are read with them stripped (RFC 0241 §6).
fn unquoted(name: &str) -> &str {
    name.strip_prefix('"')
        .and_then(|n| n.strip_suffix('"'))
        // RFC 0321: SQL Server brackets names (`[Person].[Address]`).
        .or_else(|| name.strip_prefix('[').and_then(|n| n.strip_suffix(']')))
        // RFC 0323: MySQL backticks them.
        .or_else(|| name.strip_prefix('`').and_then(|n| n.strip_suffix('`')))
        .unwrap_or(name)
}

/// RFC 0323: what a MySQL `CREATE TABLE` states beyond the AST, on the `Table` object (`engine`,
/// `charset`, `collation`, `row_format`, `partitioning`) and on each `columns` entry
/// (`declared_type` as written, `unsigned`, `zerofill`, `charset`, `collation`, `values` of an
/// `ENUM` / `SET`, `default`, `on_update`, `generated`, `auto_increment`). Matched by name, case
/// ignored, as MySQL compares them on most platforms.
fn apply_mysql_attributes(graph: &mut KirGraph, tables: &[ekos_mysqlpsm::ddl::TableAttrs]) {
    use serde_json::json;
    for t in tables {
        let bare = t.name.rsplit('.').next().unwrap_or(&t.name);
        let Some(obj) = graph.objects.iter_mut().find(|o| {
            o.kind == ObjectKind::Table
                && unquoted(o.name.rsplit('.').next().unwrap_or(&o.name)).eq_ignore_ascii_case(bare)
        }) else {
            continue;
        };
        let options = [
            ("engine", &t.engine),
            ("charset", &t.charset),
            ("collation", &t.collation),
            ("row_format", &t.row_format),
            ("partitioning", &t.partitioning),
        ];
        for (k, v) in options
            .into_iter()
            .filter_map(|(k, v)| Some((k, v.as_ref()?)))
        {
            obj.properties.insert(k.into(), json!(v));
        }
        let Some(serde_json::Value::Array(columns)) = obj.properties.get_mut("columns") else {
            continue;
        };
        for c in &t.columns {
            let entry = columns
                .iter_mut()
                .filter_map(serde_json::Value::as_object_mut)
                .find(|m| {
                    m.get("name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|n| unquoted(n).eq_ignore_ascii_case(&c.name))
                });
            if let Some(map) = entry {
                mysql_column_attributes(map, c);
            }
        }
    }
}

/// One MySQL column's attributes onto its `columns` entry; only what the definition states.
fn mysql_column_attributes(
    map: &mut serde_json::Map<String, serde_json::Value>,
    c: &ekos_mysqlpsm::ddl::ColumnAttrs,
) {
    use serde_json::json;
    map.insert("declared_type".into(), json!(c.declared_type));
    let flags = [
        ("unsigned", c.unsigned),
        ("zerofill", c.zerofill),
        ("auto_increment", c.auto_increment),
    ];
    for (k, _) in flags.into_iter().filter(|(_, v)| *v) {
        map.insert(k.into(), json!(true));
    }
    let texts = [
        ("charset", &c.charset),
        ("collation", &c.collation),
        ("default", &c.default),
        ("on_update", &c.on_update),
    ];
    for (k, v) in texts
        .into_iter()
        .filter_map(|(k, v)| Some((k, v.as_ref()?)))
    {
        map.insert(k.into(), json!(v));
    }
    if !c.values.is_empty() {
        map.insert("values".into(), json!(c.values));
    }
    if let Some((expr, kind)) = &c.generated {
        map.insert(
            "generated".into(),
            json!({"expression": expr, "kind": kind}),
        );
    }
}

/// Writes `text` onto the matching entry of a `Table` object's `columns` property array, which is
/// where `columns_json` records each column's name and data type. Returns whether a column
/// matched — a comment on a column the DDL does not declare is dropped rather than inventing one.
fn apply_column_comment(
    obj: &mut KirObject,
    column: &str,
    text: &str,
    path: &str,
    line: u32,
) -> bool {
    let Some(serde_json::Value::Array(columns)) = obj.properties.get_mut("columns") else {
        return false;
    };
    for entry in columns.iter_mut() {
        let matches = entry
            .get("name")
            .and_then(|n| n.as_str())
            .is_some_and(|n| unquoted(n).eq_ignore_ascii_case(unquoted(column)));
        if matches && let Some(map) = entry.as_object_mut() {
            map.insert(
                "description".into(),
                serde_json::Value::String(text.to_string()),
            );
            // RFC 0170: where the comment is, so a code meaning read from it cites its line.
            map.insert("description_path".into(), serde_json::json!(path));
            map.insert("description_line".into(), serde_json::json!(line));
            return true;
        }
    }
    false
}

// ── LLM enrichment application ───────────────────────────────────────────────

#[derive(serde::Deserialize)]
struct LlmOutput {
    entities: Vec<LlmEntity>,
    relationships: Vec<LlmRelationship>,
}

#[derive(serde::Deserialize)]
struct LlmEntity {
    table: String,
    entity_name: String,
    #[serde(rename = "type")]
    entity_type: String,
    description: String,
}

#[derive(serde::Deserialize)]
struct LlmRelationship {
    from_table: String,
    to_table: String,
    semantic_name: String,
    description: String,
}

/// Returns how many tables the model actually named, which the caller compares against the schema
/// to detect partial coverage (RFC 0146 Phase 3). Counting matched tables rather than returned
/// entities is deliberate: a model that invents a table this file never declared has not enriched
/// anything, and must not make the coverage look complete.
fn apply_llm_enrichment(graph: &mut KirGraph, llm_text: &str) -> anyhow::Result<usize> {
    let output: LlmOutput = serde_json::from_str(crate::llm_json::strip_json_fences(llm_text))?;
    let mut named = 0usize;

    // Apply entity enrichment.
    for entity in &output.entities {
        let table_lc = entity.table.to_lowercase();
        if let Some(obj) = graph
            .objects
            .iter_mut()
            .find(|o| o.name.to_lowercase() == table_lc)
        {
            named += 1;
            obj.properties.insert(
                "entity_name".into(),
                serde_json::Value::String(entity.entity_name.clone()),
            );
            obj.properties.insert(
                "entity_type".into(),
                serde_json::Value::String(entity.entity_type.clone()),
            );
            // RFC 0146 Phase 2: an author-written `COMMENT ON` description outranks a generated
            // one. The model still contributes `entity_name`/`entity_type`, which the schema does
            // not state anywhere, but it never overwrites text a human wrote about their own
            // table — that would replace an observed fact with an inferred one, which is the
            // opposite of what this compiler is for. Its version is kept under
            // `llm_description` so the two remain comparable.
            if obj.properties.contains_key(SQL_COMMENT_PROPERTY) {
                obj.properties.insert(
                    "llm_description".into(),
                    serde_json::Value::String(entity.description.clone()),
                );
            } else {
                obj.properties.insert(
                    "description".into(),
                    serde_json::Value::String(entity.description.clone()),
                );
            }
        }
    }

    // Apply relationship semantic names.
    for sem_rel in &output.relationships {
        let from_lc = sem_rel.from_table.to_lowercase();
        let to_lc = sem_rel.to_table.to_lowercase();

        // Find the KirObject IDs for from/to tables.
        let from_id = graph
            .objects
            .iter()
            .find(|o| o.name.to_lowercase() == from_lc)
            .map(|o| o.id);
        let to_id = graph
            .objects
            .iter()
            .find(|o| o.name.to_lowercase() == to_lc)
            .map(|o| o.id);

        if let (Some(fid), Some(tid)) = (from_id, to_id)
            && let Some(rel) = graph
                .relationships
                .iter_mut()
                .find(|r| r.from == fid && r.to == tid)
        {
            rel.properties.insert(
                "semantic_name".into(),
                serde_json::Value::String(sem_rel.semantic_name.clone()),
            );
            rel.properties.insert(
                "description".into(),
                serde_json::Value::String(sem_rel.description.clone()),
            );
        }
    }

    Ok(named)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod seed_line_tests {
    use super::*;
    use sqlparser::dialect::PostgreSqlDialect;

    /// RFC 0170: every seeded row cites its own line, so a code's meaning points at the row.
    #[test]
    fn each_seed_row_cites_its_own_line() {
        let sql = "CREATE TABLE entity_class (id int primary key, class text);\n\
INSERT INTO entity_class (id, class)\n\
VALUES (1, 'Vendor'),\n\
       (2, 'Customer'),\n\
       (3, 'Employee');\n\
INSERT INTO entity_class VALUES (4, 'Contact');\n";
        let g = parse_ddl_structural(sql, "s.sql", &PostgreSqlDialect {});
        let t = g.objects.iter().find(|o| o.name == "entity_class").unwrap();
        let lines: Vec<u64> = t.properties["seed_rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["line"].as_u64().unwrap())
            .collect();
        assert_eq!(lines, vec![3, 4, 5, 6]);
        let cols = &t.properties["columns"];
        assert_eq!(cols[0]["primary_key"], serde_json::json!(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::MockLlmProvider;
    use crate::sql_dialect_registry::GenericDialectParser;
    use ekos_compiler_core::pass::PassContext;
    use sqlparser::dialect::GenericDialect;
    use std::sync::Arc;
    use tempfile::TempDir;

    /// Issue #10: parsing the same DDL twice yields the same objects, edges and evidence —
    /// everything but `created_at` — so a re-run on a cache miss writes no new ledger version.
    #[test]
    fn reparsing_unchanged_ddl_is_byte_identical_but_for_timestamps() {
        fn stable(g: &KirGraph) -> serde_json::Value {
            let mut v = serde_json::to_value(g).unwrap();
            fn strip(v: &mut serde_json::Value) {
                match v {
                    serde_json::Value::Object(m) => {
                        m.remove("created_at");
                        m.values_mut().for_each(strip);
                    }
                    serde_json::Value::Array(a) => a.iter_mut().for_each(strip),
                    _ => {}
                }
            }
            strip(&mut v);
            v
        }
        let sql = "CREATE TABLE a (id int PRIMARY KEY);\n\
                   CREATE TABLE b (id int, a_id int REFERENCES a(id));\n";
        let first = parse_ddl_structural(
            sql,
            "db/schema.sql",
            &sqlparser::dialect::PostgreSqlDialect {},
        );
        let second = parse_ddl_structural(
            sql,
            "db/schema.sql",
            &sqlparser::dialect::PostgreSqlDialect {},
        );
        assert!(!first.evidence.is_empty());
        assert_eq!(stable(&first), stable(&second));
    }

    /// RFC 0245: composite primary and unique keys are kept whole on the table; column-level
    /// constraints count as one-column keys.
    #[test]
    fn tables_record_whole_primary_and_unique_keys() {
        let sql = "CREATE TABLE line (order_id int, line_no int, sku text UNIQUE, ext text,\n\
                   PRIMARY KEY (order_id, line_no), UNIQUE (order_id, ext));\n\
                   CREATE TABLE plain (id int PRIMARY KEY, note text);\n\
                   CREATE TABLE nokey (note text);\n";
        let g = parse_ddl_structural(sql, "s.sql", &sqlparser::dialect::PostgreSqlDialect {});
        let props = |name: &str| {
            g.objects
                .iter()
                .find(|o| o.name == name)
                .unwrap()
                .properties
                .clone()
        };
        let line = props("line");
        assert_eq!(
            line["primary_key"],
            serde_json::json!(["order_id", "line_no"])
        );
        assert_eq!(
            line["unique_keys"],
            serde_json::json!([["order_id", "ext"], ["sku"]])
        );
        assert_eq!(props("plain")["primary_key"], serde_json::json!(["id"]));
        assert!(!props("plain").contains_key("unique_keys"));
        assert!(!props("nokey").contains_key("primary_key"));
    }

    const ECOMMERCE_SQL: &str = include_str!("../../../../tests/fixtures/ecommerce.sql");
    /// Near-real, open-source fixture: a hand-cleaned ANSI subset of Microsoft's Northwind
    /// sample schema (MIT-licensed; see the fixture file's header for provenance). Deeper
    /// FK graph (13 tables) than `ecommerce.sql`, used to test structural recovery at a more
    /// realistic scale.
    const NORTHWIND_SQL: &str = include_str!("../../../../tests/fixtures/northwind.sql");
    /// Real MySQL DDL from a public GitHub ETL repo
    /// (joseph-higaki/etl_adventureworks_sales_purchases_datamart), copied verbatim during
    /// RFC 0031's testing. Uses `#`-style line comments, which `GenericDialect` rejects —
    /// the exact regression this fixture guards against (GitHub issue #3 / devlog_31).
    const MYSQL_HASH_COMMENTS_SQL: &str =
        include_str!("../../../../tests/fixtures/mysql_hash_comments.sql");

    fn make_ctx(dir: &TempDir) -> PassContext {
        use std::sync::Arc;
        let mut config = ekos_compiler_core::EkosConfig::default();
        config.observe.ignore_patterns = vec![];
        let cwd = dir.path().to_path_buf();
        std::fs::create_dir_all(cwd.join(".ekos/artifacts")).unwrap();
        PassContext::new(Arc::new(config), cwd)
    }

    // ── RFC 0146 Phase 3: the enrichment token budget ──────────────────────────────────────

    #[test]
    fn small_schemas_keep_the_previous_fixed_budget() {
        // A 3-table migration used to get 4096 and must still get it — this change is about
        // large schemas, and must not quietly shrink anything that already worked.
        assert_eq!(enrichment_token_budget(3, 2), 4_096);
        assert_eq!(enrichment_token_budget(0, 0), 4_096);
    }

    #[test]
    /// Calibration guard, measured rather than guessed. LedgerSMB's `Pg-database.sql` is 158
    /// tables + 214 foreign keys, and the real results are unambiguous: at 16,384 the model
    /// returns nothing (`SQL002`), at 32,768 it names 157 of 158. The computed budget for that
    /// shape must therefore survive unclamped — a ceiling below it is not a cost guard, it is the
    /// original bug wearing a different number.
    fn the_real_ledgersmb_core_schema_gets_a_budget_that_actually_works() {
        let budget = enrichment_token_budget(158, 214);
        assert_eq!(budget, 30_272, "512 + 80 * 372");
        assert!(
            budget > 16_384,
            "16384 was measured to fail on this exact schema, got {budget}"
        );
    }

    #[test]
    fn the_budget_is_bounded_so_a_runaway_schema_cannot_run_up_a_bill() {
        assert_eq!(enrichment_token_budget(100_000, 100_000), 32_768);
    }

    #[test]
    fn budget_grows_monotonically_between_the_floor_and_the_ceiling() {
        let a = enrichment_token_budget(60, 60);
        let b = enrichment_token_budget(120, 120);
        assert!(
            a > 4_096 && a < 32_768,
            "expected a mid-range budget, got {a}"
        );
        assert!(
            b > a,
            "more tables must not get a smaller budget: {b} vs {a}"
        );
    }

    #[tokio::test]
    async fn an_explicit_config_ceiling_overrides_the_computed_one() {
        let dir = TempDir::new().unwrap();
        let mut ctx = make_ctx(&dir);
        let llm = Arc::new(MockLlmProvider::new(
            "{\"entities\":[],\"relationships\":[]}",
        ));
        let mut pass = SqlAnalyzerPass::new(
            "s.sql",
            "CREATE TABLE a (id INT);",
            llm,
            &GenericDialectParser,
        )
        .with_max_tokens(Some(123));
        assert_eq!(pass.max_tokens_override, Some(123));
        pass.run(&mut ctx).await.unwrap();
    }

    #[tokio::test]
    async fn partial_enrichment_is_reported_instead_of_passing_silently() {
        // The real LedgerSMB failure: the model named a fraction of the schema and nothing said
        // so, which is indistinguishable from a schema that simply has no descriptions.
        let dir = TempDir::new().unwrap();
        let mut ctx = make_ctx(&dir);
        let llm = Arc::new(MockLlmProvider::new(
            r#"{"entities":[{"table":"a","entity_name":"A","type":"core","entity_type":"core","description":"d"}],"relationships":[]}"#,
        ));
        let mut pass = SqlAnalyzerPass::new(
            "s.sql",
            "CREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nCREATE TABLE c (id INT);",
            llm,
            &GenericDialectParser,
        );
        pass.run(&mut ctx).await.unwrap();

        let diags = ctx.diagnostics.lock().unwrap();
        let rendered = format!("{:?}", diags);
        assert!(
            rendered.contains("SQL004"),
            "partial coverage must raise SQL004, got: {rendered}"
        );
        assert!(
            rendered.contains("1 of 3"),
            "the diagnostic must say how short it fell, got: {rendered}"
        );
    }

    #[tokio::test]
    async fn full_enrichment_raises_no_coverage_warning() {
        let dir = TempDir::new().unwrap();
        let mut ctx = make_ctx(&dir);
        let llm = Arc::new(MockLlmProvider::new(
            r#"{"entities":[{"table":"a","entity_name":"A","type":"core","entity_type":"core","description":"d"}],"relationships":[]}"#,
        ));
        let mut pass = SqlAnalyzerPass::new(
            "s.sql",
            "CREATE TABLE a (id INT);",
            llm,
            &GenericDialectParser,
        );
        pass.run(&mut ctx).await.unwrap();

        let rendered = format!("{:?}", ctx.diagnostics.lock().unwrap());
        assert!(
            !rendered.contains("SQL004"),
            "complete coverage must stay quiet, got: {rendered}"
        );
    }

    #[test]
    fn enrichment_count_ignores_tables_the_model_invented() {
        // A hallucinated table must not make coverage look complete.
        let mut graph = graph_with_comments("CREATE TABLE a (id INT);");
        let json = r#"{"entities":[
            {"table":"a","entity_name":"A","type":"core","entity_type":"core","description":"d"},
            {"table":"ghost","entity_name":"Ghost","type":"core","entity_type":"core","description":"d"}
        ],"relationships":[]}"#;
        assert_eq!(
            apply_llm_enrichment(&mut graph, json).unwrap(),
            1,
            "only the real table counts toward coverage"
        );
    }

    // ── RFC 0146 Phase 2: COMMENT ON becomes an evidence-backed description ────────────────

    /// Builds a graph from `sql` and applies its `COMMENT ON` statements the way
    /// `SqlAnalyzerPass::run` does, without needing an LLM or a `PassContext`.
    fn graph_with_comments(sql: &str) -> KirGraph {
        let comments = crate::sql_comments::extract_sql_comments(sql);
        let dialect = GenericDialect {};
        let mut graph = parse_ddl_structural(sql, "schema.sql", &dialect);
        apply_sql_comments(&mut graph, &comments, "schema.sql");
        graph
    }

    fn table<'a>(graph: &'a KirGraph, name: &str) -> &'a KirObject {
        graph
            .objects
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| panic!("no table {name} in graph"))
    }

    #[test]
    fn table_comment_becomes_the_description() {
        let graph = graph_with_comments(
            "CREATE TABLE account (id INT);\nCOMMENT ON TABLE account IS 'The chart of accounts.';",
        );
        let t = table(&graph, "account");
        assert_eq!(
            t.properties.get("description").and_then(|v| v.as_str()),
            Some("The chart of accounts.")
        );
        assert_eq!(
            t.properties
                .get(SQL_COMMENT_PROPERTY)
                .and_then(|v| v.as_str()),
            Some("The chart of accounts."),
            "provenance must be recorded separately from the description itself"
        );
    }

    #[test]
    fn table_comment_carries_evidence_with_a_real_line_number() {
        let graph = graph_with_comments(
            "CREATE TABLE account (id INT);\n\nCOMMENT ON TABLE account IS 'desc';",
        );
        let t = table(&graph, "account");
        // One evidence record for CREATE TABLE, one for the COMMENT ON.
        assert_eq!(t.evidence.len(), 2, "comment must add its own evidence");
        let ev = graph
            .evidence
            .iter()
            .find(|e| e.fragment.starts_with("COMMENT ON TABLE"))
            .expect("comment evidence missing");
        assert_eq!(ev.location.line, Some(3));
        assert_eq!(ev.location.path, "schema.sql");
    }

    #[test]
    fn column_comment_lands_on_the_matching_column() {
        let graph = graph_with_comments(
            "CREATE TABLE language (code VARCHAR(6), description TEXT);\n\
             COMMENT ON COLUMN language.code IS 'ISO 639 code.';",
        );
        let cols = table(&graph, "language")
            .properties
            .get("columns")
            .and_then(|v| v.as_array())
            .expect("columns property");
        let code = cols
            .iter()
            .find(|c| c.get("name").and_then(|n| n.as_str()) == Some("code"))
            .unwrap();
        assert_eq!(
            code.get("description").and_then(|v| v.as_str()),
            Some("ISO 639 code.")
        );
        let other = cols
            .iter()
            .find(|c| c.get("name").and_then(|n| n.as_str()) == Some("description"))
            .unwrap();
        assert!(
            other.get("description").is_none(),
            "only the named column may be described"
        );
    }

    /// RFC 0241 §6: a table and columns declared with quoted identifiers keep the quotes in their
    /// names; `COMMENT ON` must still reach them. Every BIRD dictionary comment was dropped.
    #[test]
    fn comments_reach_tables_and_columns_declared_with_quoted_identifiers() {
        let graph = graph_with_comments(
            "CREATE TABLE \"qualifying\" (\"q3\" TEXT, \"Low Grade\" TEXT);\n\
             COMMENT ON TABLE \"qualifying\" IS 'Qualifying sessions.';\n\
             COMMENT ON COLUMN \"qualifying\".\"q3\" IS 'time in qualifying 3';\n\
             COMMENT ON COLUMN \"qualifying\".\"Low Grade\" IS 'lowest grade';",
        );
        let t = graph
            .objects
            .iter()
            .find(|o| o.kind == ObjectKind::Table)
            .expect("table");
        assert_eq!(
            t.properties.get("description").and_then(|v| v.as_str()),
            Some("Qualifying sessions.")
        );
        let cols = t.properties["columns"].as_array().unwrap();
        let described: Vec<(&str, &str)> = cols
            .iter()
            .filter_map(|c| Some((c.get("name")?.as_str()?, c.get("description")?.as_str()?)))
            .collect();
        assert_eq!(described.len(), 2, "{cols:?}");
        assert!(described.iter().any(|(_, d)| *d == "time in qualifying 3"));
        assert!(described.iter().any(|(_, d)| *d == "lowest grade"));
    }

    #[test]
    fn a_bracketed_sql_server_table_takes_its_ms_description() {
        let sql = "CREATE TABLE [Person].[Address] ([AddressID] int NOT NULL, [City] nvarchar(30))\nGO\nEXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Street address information.', @level0type=N'SCHEMA', @level0name=N'Person', @level1type=N'TABLE', @level1name=N'Address';\nEXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'City name.', @level0type=N'SCHEMA', @level0name=N'Person', @level1type=N'TABLE', @level1name=N'Address', @level2type=N'COLUMN', @level2name=N'City';";
        let parser = ekos_plugin_sql_dialect_mssql::MsSqlDialectParser::new("mssql");
        let comments = crate::sql_comments::extract_sql_comments(sql);
        let prepared = parser.preprocess(sql);
        let mut g = parse_ddl_structural(&prepared, "aw.sql", &sqlparser::dialect::MsSqlDialect {});
        assert_eq!(apply_sql_comments(&mut g, &comments, "aw.sql"), 2);
        let t = &g.objects[0];
        assert_eq!(t.properties["description"], "Street address information.");
        assert!(t.properties["columns"].to_string().contains("City name."));
    }

    #[test]
    fn schema_qualified_comment_matches_the_bare_table() {
        let graph = graph_with_comments(
            "CREATE TABLE account (id INT);\nCOMMENT ON TABLE public.account IS 'desc';",
        );
        assert_eq!(
            table(&graph, "account")
                .properties
                .get("description")
                .and_then(|v| v.as_str()),
            Some("desc")
        );
    }

    #[test]
    fn a_comment_on_an_undeclared_table_is_dropped_not_invented() {
        let graph = graph_with_comments(
            "CREATE TABLE account (id INT);\nCOMMENT ON TABLE nowhere IS 'desc';",
        );
        assert_eq!(
            graph.objects.len(),
            1,
            "no object may be created by a comment"
        );
        assert!(
            !table(&graph, "account")
                .properties
                .contains_key("description")
        );
    }

    #[test]
    fn a_comment_on_an_undeclared_column_is_dropped() {
        let graph = graph_with_comments(
            "CREATE TABLE account (id INT);\nCOMMENT ON COLUMN account.missing IS 'desc';",
        );
        let t = table(&graph, "account");
        assert_eq!(
            t.evidence.len(),
            1,
            "no evidence for a column that does not exist"
        );
    }

    /// The point of Phase 2: a human-written description must outrank a generated one.
    #[test]
    fn llm_enrichment_does_not_overwrite_an_author_written_description() {
        let mut graph = graph_with_comments(
            "CREATE TABLE account (id INT);\nCOMMENT ON TABLE account IS 'Authoritative text.';",
        );
        let llm_json = r#"{"entities":[{"table":"account","entity_name":"Account","type":"core","entity_type":"core","description":"A generated guess."}],"relationships":[]}"#;
        apply_llm_enrichment(&mut graph, llm_json).unwrap();

        let t = table(&graph, "account");
        assert_eq!(
            t.properties.get("description").and_then(|v| v.as_str()),
            Some("Authoritative text."),
            "the schema's own words must win"
        );
        assert_eq!(
            t.properties.get("llm_description").and_then(|v| v.as_str()),
            Some("A generated guess."),
            "the model's version is kept for comparison, not discarded"
        );
        assert_eq!(
            t.properties.get("entity_name").and_then(|v| v.as_str()),
            Some("Account"),
            "the model still contributes what the schema does not state"
        );
    }

    #[test]
    fn llm_description_is_used_when_the_schema_says_nothing() {
        let mut graph = graph_with_comments("CREATE TABLE account (id INT);");
        let llm_json = r#"{"entities":[{"table":"account","entity_name":"Account","type":"core","entity_type":"core","description":"A generated guess."}],"relationships":[]}"#;
        apply_llm_enrichment(&mut graph, llm_json).unwrap();
        assert_eq!(
            table(&graph, "account")
                .properties
                .get("description")
                .and_then(|v| v.as_str()),
            Some("A generated guess."),
            "with no COMMENT ON, the model's description is the only one available"
        );
    }

    // ── RFC 0176 ─────────────────────────────────────────────────────────

    const ONE_BAD_STATEMENT: &str = "CREATE TABLE a (id int PRIMARY KEY);\n\
        FROBNICATE THE widget;\n\
        CREATE TABLE b (id int PRIMARY KEY, a_id int REFERENCES a(id));\n\
        INSERT INTO a (id) VALUES (7);\n";

    #[test]
    fn one_unknown_statement_no_longer_loses_the_file() {
        let (g, report) = parse_ddl_structural_report(
            ONE_BAD_STATEMENT,
            "s.sql",
            &sqlparser::dialect::PostgreSqlDialect {},
        );
        let mut names: Vec<&str> = g.objects.iter().map(|o| o.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(g.relationships.len(), 1);
        assert_eq!(report.statements, 4);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].line, 2);
        assert_eq!(report.skipped[0].head, "FROBNICATE THE widget;");
        let msg = report.skipped_message("s.sql").unwrap();
        assert!(msg.contains("1 of 4 statements"), "{msg}");
        assert!(!msg.contains("CREATE TABLE"), "{msg}");
    }

    #[test]
    fn lines_after_a_skipped_statement_are_still_the_files_own() {
        let g = parse_ddl_structural(
            ONE_BAD_STATEMENT,
            "s.sql",
            &sqlparser::dialect::PostgreSqlDialect {},
        );
        let a = g.objects.iter().find(|o| o.name == "a").unwrap();
        assert_eq!(a.properties["seed_rows"][0]["line"], 4);
    }

    #[test]
    fn a_semicolon_in_a_dollar_quoted_body_does_not_split_a_statement() {
        let sql = "CREATE TABLE a (id int);\n\
            FROBNICATE $$ one; two; three $$;\n\
            CREATE TABLE b (id int);\n";
        let (g, report) =
            parse_ddl_structural_report(sql, "s.sql", &sqlparser::dialect::PostgreSqlDialect {});
        assert_eq!(g.objects.len(), 2);
        assert_eq!(report.statements, 3);
        assert_eq!(report.skipped.len(), 1);
    }

    #[test]
    fn a_file_that_parses_whole_reports_nothing() {
        let (g, report) =
            parse_ddl_structural_report(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        assert_eq!(g.objects.len(), 6);
        assert_eq!(report, DdlParseReport::default());
        assert!(report.skipped_message("ecommerce.sql").is_none());
    }

    #[test]
    fn a_skipped_create_table_is_named_as_a_lost_table() {
        let sql = "CREATE TABLE a (id int);\nCREATE TABLE b (id int) FROBNICATED BY x;\n";
        let (g, report) =
            parse_ddl_structural_report(sql, "s.sql", &sqlparser::dialect::PostgreSqlDialect {});
        assert_eq!(g.objects.len(), 1);
        let msg = report.skipped_message("s.sql").unwrap();
        assert!(msg.contains("1 of them CREATE TABLE"), "{msg}");
        assert!(msg.contains("line 2"), "{msg}");
    }

    #[test]
    fn sql001_says_why_when_the_file_states_tables() {
        let sql = "CREATE TABLE b (id int) FROBNICATED BY x;\n";
        let (g, report) =
            parse_ddl_structural_report(sql, "s.sql", &sqlparser::dialect::PostgreSqlDialect {});
        assert!(g.objects.is_empty());
        let msg = no_tables_message(sql, "s.sql", "postgres", &report);
        assert!(msg.contains("1 CREATE TABLE statement(s)"), "{msg}");
        assert!(msg.contains("\"postgres\""), "{msg}");
        assert!(msg.contains("dialect-rules"), "{msg}");
        // A string that mentions CREATE TABLE is not a statement.
        let plain = "SELECT 'CREATE TABLE x';\n";
        let (_, report) =
            parse_ddl_structural_report(plain, "q.sql", &sqlparser::dialect::PostgreSqlDialect {});
        assert_eq!(
            no_tables_message(plain, "q.sql", "postgres", &report),
            "no tables found in q.sql"
        );
    }

    #[test]
    fn alter_table_foreign_keys_become_edges() {
        let sql = "CREATE TABLE b (id int PRIMARY KEY);\n\
            CREATE TABLE a (id int PRIMARY KEY, b_id int, z_id int);\n\
            ALTER TABLE ONLY a ADD CONSTRAINT a_b_fkey FOREIGN KEY (b_id) REFERENCES b(id);\n\
            ALTER TABLE ONLY a ADD CONSTRAINT a_z_fkey FOREIGN KEY (z_id) REFERENCES z(id);\n";
        let g = parse_ddl_structural(sql, "dump.sql", &sqlparser::dialect::PostgreSqlDialect {});
        assert_eq!(g.relationships.len(), 1);
        let (a, b) = (
            g.objects.iter().find(|o| o.name == "a").unwrap(),
            g.objects.iter().find(|o| o.name == "b").unwrap(),
        );
        assert_eq!(
            (g.relationships[0].from, g.relationships[0].to),
            (a.id, b.id)
        );
    }

    #[test]
    fn structural_parse_extracts_six_tables() {
        let graph = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        assert_eq!(
            graph.objects.len(),
            6,
            "ecommerce schema has 6 tables: categories, customers, products, orders, order_items, payments"
        );
    }

    #[test]
    fn table_ids_are_deterministic_across_two_independent_parses() {
        // RFC 0076: found live on a real project re-recovered months after its first `ekos
        // recover` run — every table existed twice in the ledger because `Table` objects got a
        // fresh random id every parse. Two fully independent `parse_ddl_structural` calls over
        // the same DDL (simulating two separate `recover` invocations) must agree on every id.
        let run1 = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        let run2 = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});

        let mut ids1: Vec<String> = run1.objects.iter().map(|o| o.id.to_string()).collect();
        let mut ids2: Vec<String> = run2.objects.iter().map(|o| o.id.to_string()).collect();
        ids1.sort();
        ids2.sort();
        assert_eq!(ids1, ids2);

        let mut rel_ids1: Vec<String> = run1
            .relationships
            .iter()
            .map(|r| r.id.to_string())
            .collect();
        let mut rel_ids2: Vec<String> = run2
            .relationships
            .iter()
            .map(|r| r.id.to_string())
            .collect();
        rel_ids1.sort();
        rel_ids2.sort();
        assert_eq!(rel_ids1, rel_ids2);
    }

    #[test]
    fn table_id_is_case_insensitive_matching_the_internal_fk_lookup_convention() {
        let a = table_kir_id("Users");
        let b = table_kir_id("users");
        let c = table_kir_id("USERS");
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn two_foreign_keys_to_the_same_target_table_via_different_columns_get_distinct_ids() {
        // RFC 0072's own counter-example, now guarded directly against `sql_analyzer.rs`'s real
        // id: a table with two FK columns to the same target table is two real, distinct edges —
        // `(from, to)` alone would collide them, so `fk_desc` must be part of the id input.
        let sql = "CREATE TABLE customers (id INT PRIMARY KEY);\n\
                   CREATE TABLE shipments (\n\
                       id INT PRIMARY KEY,\n\
                       sender_id INT REFERENCES customers(id),\n\
                       receiver_id INT REFERENCES customers(id)\n\
                   );";
        let graph = parse_ddl_structural(sql, "shipments.sql", &GenericDialect {});
        assert_eq!(
            graph.relationships.len(),
            2,
            "two distinct FK columns to customers"
        );
        assert_ne!(
            graph.relationships[0].id, graph.relationships[1].id,
            "two real, distinct FK edges must not collapse onto one id"
        );
    }

    #[test]
    fn structural_parse_extracts_fk_relationships() {
        let graph = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        // orders→customers, order_items→orders, order_items→products, payments→orders,
        // products→categories, categories→categories (self-ref)
        assert!(
            graph.relationships.len() >= 5,
            "expected ≥5 FK relationships, got {}",
            graph.relationships.len()
        );
    }

    #[test]
    fn northwind_structural_parse_extracts_thirteen_tables() {
        let graph = parse_ddl_structural(NORTHWIND_SQL, "northwind.sql", &GenericDialect {});
        assert_eq!(
            graph.objects.len(),
            13,
            "northwind schema has 13 tables (Employees, Categories, Customers, Shippers, \
             Suppliers, Orders, Products, Order Details, Region, Territories, \
             EmployeeTerritories, CustomerDemographics, CustomerCustomerDemo)"
        );
    }

    #[test]
    fn northwind_structural_parse_extracts_deep_fk_graph() {
        let graph = parse_ddl_structural(NORTHWIND_SQL, "northwind.sql", &GenericDialect {});
        // A much deeper FK graph than ecommerce.sql's — real Northwind has 14 FK edges
        // across its 13 tables (including Employees' self-referential ReportsTo).
        assert!(
            graph.relationships.len() >= 12,
            "expected a deep FK graph (>=12 edges), got {}",
            graph.relationships.len()
        );
    }

    #[test]
    fn northwind_structural_parse_finds_order_details_composite_pk_table() {
        let graph = parse_ddl_structural(NORTHWIND_SQL, "northwind.sql", &GenericDialect {});
        // sqlparser's ObjectName::to_string() preserves the original quote style, so a
        // double-quoted identifier's name retains literal `"` characters.
        let order_details = graph
            .objects
            .iter()
            .find(|o| o.name.to_lowercase().replace('"', "") == "order details");
        assert!(
            order_details.is_some(),
            "Order Details table (quoted, contains a space) must parse"
        );
    }

    #[test]
    fn structural_parse_table_has_columns() {
        let graph = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        let customers = graph
            .objects
            .iter()
            .find(|o| o.name.to_lowercase() == "customers");
        assert!(customers.is_some());
        let cols = &customers.unwrap().properties["columns"];
        assert!(cols.is_array());
        assert!(!cols.as_array().unwrap().is_empty());
    }

    /// RFC 0031 regression: this exact file fails as a whole under `GenericDialect` (pre-RFC-0031
    /// behavior for every `.sql` file), devlog_31's 0%-mapped finding. Since RFC 0176 it degrades
    /// per statement instead of recovering nothing, and says what it skipped — the right dialect
    /// still recovers more, with nothing skipped.
    #[test]
    fn generic_dialect_degrades_on_real_mysql_hash_comments_fixture() {
        use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;

        let (generic, report) = parse_ddl_structural_report(
            MYSQL_HASH_COMMENTS_SQL,
            "mysql_hash_comments.sql",
            &GenericDialect {},
        );
        assert!(
            !report.skipped.is_empty(),
            "GenericDialect cannot parse '#' comments; the report must say what was skipped"
        );
        let (mysql, mysql_report) = parse_ddl_structural_report(
            MYSQL_HASH_COMMENTS_SQL,
            "mysql_hash_comments.sql",
            &*MySqlDialectParser::MYSQL.sqlparser_dialect(),
        );
        assert_eq!(mysql_report, DdlParseReport::default());
        assert!(generic.objects.len() < mysql.objects.len());
    }

    /// The fix: selecting `MySqlDialect` (via the registry, exercised here directly) parses
    /// the same real file successfully and recovers its tables.
    #[test]
    fn mysql_dialect_parses_real_mysql_hash_comments_fixture() {
        use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;

        let dialect = MySqlDialectParser::MYSQL.sqlparser_dialect();
        let graph = parse_ddl_structural(
            MYSQL_HASH_COMMENTS_SQL,
            "mysql_hash_comments.sql",
            &*dialect,
        );
        assert!(
            !graph.objects.is_empty(),
            "MySqlDialect must recover tables from a real MySQL DDL file with '#' comments"
        );
        let names: Vec<String> = graph
            .objects
            .iter()
            .map(|o| o.name.to_lowercase())
            .collect();
        assert!(
            names.contains(&"fact_sales".to_string()),
            "expected fact_sales among recovered tables, got {names:?}"
        );
        assert!(
            names.contains(&"dim_date".to_string()),
            "expected dim_date among recovered tables, got {names:?}"
        );
    }

    /// RFC 0323: a MySQL table keeps what its `CREATE TABLE` states beyond the AST, and its
    /// `COMMENT` clauses are descriptions cited at the statement.
    #[test]
    fn mysql_tables_carry_their_attributes_and_comments() {
        use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;
        let raw = "-- a dump\nCREATE TABLE `film` (\n  `film_id` smallint unsigned NOT NULL AUTO_INCREMENT,\n  `rating` enum('G','PG') DEFAULT 'G' COMMENT 'MPAA rating',\n  `price` double(24,8) DEFAULT NULL,\n  PRIMARY KEY (`film_id`)\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Films';\n";
        let d = &MySqlDialectParser::MYSQL;
        let tables = ekos_mysqlpsm::ddl::create_tables(raw, ekos_mysqlpsm::Flavor::MySql);
        let comments = crate::sql_comments::mysql_comments(&tables, raw);
        let (mut graph, report) =
            parse_ddl_structural_report(&d.preprocess(raw), "f.sql", &*d.sqlparser_dialect());
        assert!(report.skipped.is_empty(), "{report:?}");
        apply_mysql_attributes(&mut graph, &tables);
        assert_eq!(apply_sql_comments(&mut graph, &comments, "f.sql"), 2);
        let film = graph
            .objects
            .iter()
            .find(|o| o.kind == ObjectKind::Table)
            .unwrap();
        assert_eq!(film.properties["engine"], "InnoDB");
        assert_eq!(film.properties["charset"], "utf8mb4");
        assert_eq!(film.properties["description"], "Films");
        let cols = film.properties["columns"].as_array().unwrap();
        assert_eq!(cols[0]["unsigned"], true);
        assert_eq!(cols[0]["auto_increment"], true);
        assert_eq!(cols[1]["values"], serde_json::json!(["G", "PG"]));
        assert_eq!(cols[1]["description"], "MPAA rating");
        assert_eq!(cols[1]["description_line"], 2);
        assert_eq!(cols[2]["declared_type"], "double(24,8)");
    }

    /// GitHub issue #3's second root cause: a DDL script with multiple `CREATE TABLE`
    /// statements and no `;` separating them fails to parse at all (not just the second
    /// statement) — `parse_ddl_structural`'s fallback (`statement_repair`) recovers both tables.
    #[test]
    fn recovers_tables_from_ddl_script_missing_semicolons_between_statements() {
        let sql = "\
CREATE TABLE customers (id INT PRIMARY KEY, name VARCHAR(100))

CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT REFERENCES customers(id))
";
        let graph = parse_ddl_structural(sql, "no_semicolons.sql", &GenericDialect {});
        let names: Vec<String> = graph.objects.iter().map(|o| o.name.clone()).collect();
        assert!(
            names.contains(&"customers".to_string()) && names.contains(&"orders".to_string()),
            "expected both tables recovered despite missing statement separators, got {names:?}"
        );
    }

    #[tokio::test]
    async fn pass_runs_with_mock_llm() {
        let dir = TempDir::new().unwrap();
        let mock_resp = serde_json::json!({
            "entities": [
                {"table": "customers", "entity_name": "Customer", "type": "core", "description": "A person who buys things."}
            ],
            "relationships": [
                {"from_table": "orders", "to_table": "customers", "semantic_name": "placed_by", "description": "An order placed by a customer."}
            ]
        });
        let mock = Arc::new(MockLlmProvider::new(mock_resp.to_string()));
        let mut pass =
            SqlAnalyzerPass::new("ecommerce.sql", ECOMMERCE_SQL, mock, &GenericDialectParser);
        let mut ctx = make_ctx(&dir);
        pass.run(&mut ctx).await.unwrap();
        assert!(
            !ctx.diagnostics.lock().unwrap().has_errors(),
            "no errors expected with mock llm"
        );
    }

    #[tokio::test]
    async fn pass_tolerates_bad_llm_json() {
        let dir = TempDir::new().unwrap();
        let mock = Arc::new(MockLlmProvider::new("not valid json at all!!"));
        let mut pass =
            SqlAnalyzerPass::new("ecommerce.sql", ECOMMERCE_SQL, mock, &GenericDialectParser);
        let mut ctx = make_ctx(&dir);
        // Should not return an error — bad LLM response degrades to structural-only.
        pass.run(&mut ctx).await.unwrap();
        assert!(!ctx.diagnostics.lock().unwrap().has_errors());
    }

    #[test]
    fn llm_enrichment_applies_entity_names() {
        let mut graph = parse_ddl_structural(ECOMMERCE_SQL, "ecommerce.sql", &GenericDialect {});
        let llm_json = serde_json::json!({
            "entities": [
                {"table": "customers", "entity_name": "Customer", "type": "core", "description": "desc"}
            ],
            "relationships": []
        })
        .to_string();
        apply_llm_enrichment(&mut graph, &llm_json).unwrap();
        let customers = graph
            .objects
            .iter()
            .find(|o| o.name.to_lowercase() == "customers")
            .unwrap();
        assert_eq!(customers.properties["entity_name"], "Customer");
    }
}
