//! `VerifiedQueryAnalyzerPass` — RFC 0276: a query a person checked, kept with the question it
//! answers, becomes a `Custom("VerifiedQuery")` object. Text-to-SQL offers it as an example for
//! a similar question.
//!
//! A verified query is a `.sql` file under a `queries/` directory of an observed source. Its
//! leading comment lines carry the question and optional tags and author:
//!
//! ```sql
//! -- question: Monthly revenue per region in 2024
//! -- tags: revenue, region, monthly
//! -- verified-by: finance analytics team
//! SELECT r.name, strftime('%Y-%m', o.ordered_at) AS month, SUM(o.amount)
//! FROM orders o JOIN regions r ON r.id = o.region_id
//! WHERE o.ordered_at >= '2024-01-01' AND o.ordered_at < '2025-01-01'
//! GROUP BY 1, 2
//! ```
//!
//! The file is the review: a person wrote it and put their name on the `-- verified-by:` line.
//! A file without that line (a draft, such as one `ekos sql generate --save-as` writes) is not
//! read. No MCP tool writes one.
//! Deterministic, no LLM. The text has been redacted by `recover` before it reaches this pass,
//! as every SQL file's has.
//!
//! The tables the query reads come from `plpgsql_footprint` (the walk views and routines use).
//! `procedure_lineage` links them by unique name at commit (`ReadsFrom`). Keyed by source path:
//! one file is one query.

use crate::plpgsql_footprint::query_footprint;
use crate::sql_objects::{clip, file_kir_id};
use async_trait::async_trait;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{
    KirEvidence, KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind,
    SourceLocation,
};
use serde_json::json;
use sqlparser::ast::Statement;
use sqlparser::dialect::Dialect;
use sqlparser::parser::Parser;
use uuid::Uuid;

/// Bumped whenever this pass's output changes for the same input.
pub(crate) const LOGIC_VERSION: &str = "verified-query-analyzer/1";

/// The kind name of the objects this pass writes.
pub const KIND: &str = "VerifiedQuery";

/// The most SQL text an object carries.
const MAX_SQL: usize = 8192;

/// What a verified query's header says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    pub question: String,
    pub tags: Vec<String>,
    pub verified_by: Option<String>,
}

/// The header of a verified query and the SQL after it; `None` when the file has no
/// `-- question:` line before its first statement line.
pub fn split_header(text: &str) -> Option<(Header, String)> {
    let mut header = Header::default();
    let mut body = Vec::new();
    let mut in_header = true;
    for line in text.lines() {
        let t = line.trim();
        if in_header {
            if t.is_empty() {
                continue;
            }
            if let Some(c) = t.strip_prefix("--") {
                let c = c.trim();
                if let Some((key, value)) = c.split_once(':') {
                    let value = value.trim();
                    match key.trim().to_ascii_lowercase().as_str() {
                        "question" => {
                            if !header.question.is_empty() {
                                header.question.push(' ');
                            }
                            header.question.push_str(value);
                        }
                        "tags" => header.tags.extend(
                            value
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty()),
                        ),
                        "verified-by" | "verified_by" => {
                            header.verified_by = Some(value.to_string()).filter(|v| !v.is_empty());
                        }
                        _ => {}
                    }
                }
                continue;
            }
            in_header = false;
        }
        body.push(line);
    }
    let sql = body
        .join("\n")
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_string();
    (!header.question.is_empty() && !sql.is_empty()).then_some((header, sql))
}

/// A file is a verified query when it sits under a `queries/` directory, its header asks a
/// question, and a person signed it (`-- verified-by:`).
pub fn applies_to(source_path: &str, text: &str) -> bool {
    let under_queries = source_path
        .split(['/', '\\'])
        .rev()
        .skip(1)
        .any(|d| d.eq_ignore_ascii_case("queries"));
    under_queries && split_header(text).is_some_and(|(h, _)| h.verified_by.is_some())
}

/// The object for one verified-query file, with its evidence and its `Contains` edge from the
/// file. Pure: same input, same graph.
pub fn recover_verified_query(
    source_path: &str,
    text: &str,
    dialect_name: &str,
    dialect: &dyn Dialect,
    file_key: Option<&str>,
) -> KirGraph {
    let mut graph = KirGraph::new();
    let Some((header, sql)) = split_header(text).filter(|(h, _)| h.verified_by.is_some()) else {
        return graph;
    };
    let (reads, parsed) = match Parser::parse_sql(dialect, &sql) {
        Ok(stmts) => match stmts.as_slice() {
            [Statement::Query(q)] => (query_footprint(q).reads, true),
            _ => (Default::default(), false),
        },
        Err(_) => (Default::default(), false),
    };
    let mut evidence = KirEvidence::new(
        SourceLocation {
            path: source_path.to_string(),
            line: Some(1),
            column: None,
        },
        clip(text, MAX_SQL),
    );
    evidence.id = KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("verified-query-evidence:{source_path}").as_bytes(),
    ));
    let evidence_id = graph.add_evidence(evidence);

    let name = source_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(source_path)
        .trim_end_matches(".sql")
        .to_string();
    let mut obj = KirObject::new(name, ObjectKind::Custom(KIND.into()));
    obj.id = KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("verified-query:{source_path}").as_bytes(),
    ));
    for (k, v) in [
        ("question", json!(header.question)),
        ("sql", json!(clip(&sql, MAX_SQL))),
        ("tags", json!(header.tags)),
        ("reads", json!(reads)),
        ("parsed", json!(parsed)),
        ("dialect", json!(dialect_name)),
        ("source_path", json!(source_path)),
        ("status", json!("stated")),
    ] {
        obj.properties.insert(k.into(), v);
    }
    if let Some(by) = &header.verified_by {
        obj.properties.insert("verified_by".into(), json!(by));
    }
    obj.evidence.push(evidence_id);
    if let Some(file_id) = file_key.map(file_kir_id) {
        let mut contains =
            KirRelationship::deterministic(RelationshipKind::Contains, file_id, obj.id, "");
        contains.evidence.push(evidence_id);
        graph.add_relationship(contains);
    }
    graph.add_object(obj);
    graph
}

pub struct VerifiedQueryAnalyzerPass {
    pass_id: String,
    source_path: String,
    text: String,
    dialect_name: String,
    dialect: Box<dyn Dialect + Send + Sync>,
    file_key: Option<String>,
}

impl VerifiedQueryAnalyzerPass {
    pub fn new(
        source_path: impl Into<String>,
        text: impl Into<String>,
        dialect_name: impl Into<String>,
        dialect: Box<dyn Dialect + Send + Sync>,
    ) -> Self {
        let source_path = source_path.into();
        Self {
            pass_id: format!("verified-query-analyzer:{source_path}"),
            text: text.into(),
            source_path,
            dialect_name: dialect_name.into(),
            dialect,
            file_key: None,
        }
    }

    /// Attach the query to its `File` object (`Contains`), whose id is the v5 UUID of `file_key`.
    pub fn with_file(mut self, file_key: impl Into<String>) -> Self {
        self.file_key = Some(file_key.into());
        self
    }
}

#[async_trait]
impl CompilerPass for VerifiedQueryAnalyzerPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    fn cache_inputs(&self) -> Vec<String> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(LOGIC_VERSION.as_bytes());
        hasher.update(self.source_path.as_bytes());
        hasher.update(self.dialect_name.as_bytes());
        hasher.update(self.file_key.as_deref().unwrap_or_default().as_bytes());
        hasher.update(self.text.as_bytes());
        vec![hex::encode(hasher.finalize())]
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        let graph = recover_verified_query(
            &self.source_path,
            &self.text,
            &self.dialect_name,
            self.dialect.as_ref(),
            self.file_key.as_deref(),
        );
        if graph.objects.is_empty() {
            return Ok(());
        }
        let knowledge = ekos_artifact::KnowledgeArtifact::new(&self.pass_id, vec![], graph);
        let json = serde_json::to_value(&knowledge)
            .map_err(|e| PassError::failed(format!("serialize KnowledgeArtifact: {e}")))?;
        ctx.artifact_store
            .write(&knowledge.id, &json)
            .map_err(|e| PassError::failed(format!("write artifact: {e}")))?;
        tracing::info!(pass = %self.pass_id, "verified-query-analyzer complete");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlparser::dialect::SQLiteDialect;

    const FILE: &str = "-- question: Revenue per region in 2024
-- tags: revenue, region
-- verified-by: finance team
SELECT r.name, SUM(o.amount)
FROM orders o JOIN regions r ON r.id = o.region_id
WHERE o.ordered_at >= '2024-01-01'
GROUP BY r.name;
";

    #[test]
    fn the_header_is_read_and_the_sql_kept_without_it() {
        let (h, sql) = split_header(FILE).unwrap();
        assert_eq!(h.question, "Revenue per region in 2024");
        assert_eq!(h.tags, vec!["revenue", "region"]);
        assert_eq!(h.verified_by.as_deref(), Some("finance team"));
        assert!(
            sql.starts_with("SELECT r.name") && !sql.ends_with(';'),
            "{sql}"
        );
        // A comment inside the query stays in the query.
        let (_, sql) = split_header("-- question: q\nSELECT 1 -- one\n-- trailing\n").unwrap();
        assert!(
            sql.contains("-- one") && sql.contains("-- trailing"),
            "{sql}"
        );
    }

    #[test]
    fn only_files_under_queries_with_a_question_apply() {
        assert!(applies_to("analytics/queries/revenue.sql", FILE));
        assert!(applies_to("queries/sub/revenue.sql", FILE));
        assert!(!applies_to("analytics/revenue.sql", FILE));
        assert!(!applies_to("queries/plain.sql", "SELECT 1"));
        // A draft nobody signed is not a verified query.
        assert!(!applies_to(
            "queries/draft.sql",
            "-- question: q\n-- verified-by:\nSELECT 1"
        ));
        // A file named `queries.sql` is not under a `queries/` directory.
        assert!(!applies_to("db/queries.sql", FILE));
    }

    #[test]
    fn one_object_per_file_with_the_tables_it_reads() {
        let g = recover_verified_query(
            "q/queries/revenue.sql",
            FILE,
            "sqlite",
            &SQLiteDialect {},
            Some("file:q/queries/revenue.sql"),
        );
        assert_eq!(g.objects.len(), 1);
        let o = &g.objects[0];
        assert_eq!(o.kind, ObjectKind::Custom(KIND.into()));
        assert_eq!(o.name, "revenue");
        assert_eq!(o.properties["reads"], json!(["orders", "regions"]));
        assert_eq!(o.properties["parsed"], json!(true));
        assert_eq!(o.properties["status"], json!("stated"));
        assert_eq!(g.relationships.len(), 1);
        // Pure: the same input gives the same ids.
        let again = recover_verified_query(
            "q/queries/revenue.sql",
            FILE,
            "sqlite",
            &SQLiteDialect {},
            Some("file:q/queries/revenue.sql"),
        );
        assert_eq!(again.objects[0].id, o.id);
    }

    #[test]
    fn a_query_that_does_not_parse_is_kept_without_tables() {
        let g = recover_verified_query(
            "queries/odd.sql",
            "-- question: odd\n-- verified-by: ana\nSELECT FROM WHERE",
            "sqlite",
            &SQLiteDialect {},
            None,
        );
        assert_eq!(g.objects[0].properties["parsed"], json!(false));
        assert_eq!(g.objects[0].properties["reads"], json!([]));
    }
}
