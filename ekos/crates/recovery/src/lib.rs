//! Knowledge Recovery — compiler passes that lift raw observations into KIR.
//!
//! Phase 6. Requires RFC 0003 (KIR) and RFC 0008 (LLM policy).

pub mod anthropic;
pub mod app_model;
pub mod architecture_diff;
pub mod architecture_drift;
pub mod architecture_evaluator;
pub mod architecture_reasoning;
pub mod cache;
pub mod cicd_analyzer;
pub mod clickhouse_analyzer;
pub mod column_mentions;
pub mod confluence_analyzer;
pub mod crate_topology_analyzer;
pub mod crypto_analyzer;
pub mod dbt_analyzer;
pub mod dependency_analyzer;
pub mod document_semantics_analyzer;
pub mod elixir_analyzer;
pub mod embed;
pub mod git_analyzer;
pub mod github_analyzer;
pub mod glossary;
pub mod governance_analyzer;
pub mod java_analyzer;
pub mod java_po;
pub mod java_sql;
pub mod java_syntax;
pub mod javascript_analyzer;
pub mod llm;
pub mod llm_description;
pub mod llm_json;
pub mod local_docs_analyzer;
pub mod mysql_analyzer;
pub mod mysql_footprint;
pub mod mysql_routines;
pub mod ollama;
pub mod openai;
pub mod openai_responses;
pub mod oracle_catalog_analyzer;
pub mod ossie_analyzer;
pub mod package_json_analyzer;
pub mod pentaho_analyzer;
pub mod perl_analyzer;
pub mod perl_sql;
pub mod php_analyzer;
pub mod php_syntax;
pub mod plpgsql_analyzer;
pub mod plpgsql_footprint;
pub mod plsql_analyzer;
pub mod pricing;
pub mod python_analyzer;
pub mod requirements_analyzer;
pub mod route;
pub mod rust_analyzer;
pub mod schema_history;
pub mod semantics_llm;
mod source_evidence;
pub mod spl_routines;
pub mod sql_analyzer;
pub mod sql_comments;
pub mod sql_dialect_registry;
pub mod sql_objects;
pub mod sql_predicates;
pub mod sql_transform_analyzer;
mod statement_repair;
pub mod talend_analyzer;
pub mod talend_ir;
pub mod talend_lineage;
pub mod treasury_analyzer;
pub mod trigger_analyzer;
pub mod tsql_analyzer;
pub mod tsql_footprint;
pub mod tsql_routines;
pub mod usage;
pub mod verified_query_analyzer;
pub mod view_analyzer;

pub use anthropic::AnthropicProvider;
pub use architecture_diff::{ArchitectureDiff, RoleChange, diff_architecture};
pub use architecture_drift::{DriftFinding, drift_from_history};
pub use architecture_evaluator::{
    EvaluationIssue, EvaluationIssueType, EvaluationReport, IssueSeverity,
    crates_missing_classification, evaluate_architecture,
};
pub use architecture_reasoning::{
    ArchitectureReasoningPass, ArchitectureReasoningStats, read_crate_doc_comment,
    role_claim_kir_id,
};
pub use cache::CachedLlmProvider;
pub use cicd_analyzer::CicdAnalyzerPass;
pub use clickhouse_analyzer::ClickHouseAnalyzerPass;
pub use confluence_analyzer::ConfluenceAnalyzerPass;
pub use crate_topology_analyzer::CrateTopologyAnalyzerPass;
pub use crypto_analyzer::CryptoAnalyzerPass;
pub use dbt_analyzer::DbtAnalyzerPass;
pub use dependency_analyzer::DependencyAnalyzerPass;
pub use document_semantics_analyzer::{DocumentSemanticsAnalyzerPass, DocumentSemanticsStats};
/// The dialect trait the registry holds (RFC 0031), for callers that pass a resolved parser on.
pub use ekos_sql_dialect_sdk::SqlDialectParser;
pub use elixir_analyzer::{ElixirAnalyzerPass, ElixirStats};
pub use embed::{
    CachedEmbeddingProvider, EmbedStats, EmbeddingProvider, MockEmbeddingProvider,
    OllamaEmbeddingProvider, OpenAiEmbeddingProvider, cosine, embed_objects, l2_normalize,
};
pub use git_analyzer::GitAnalyzerPass;
pub use github_analyzer::GitHubAnalyzerPass;
pub use governance_analyzer::GovernanceAnalyzerPass;
pub use java_analyzer::{JavaAnalyzerPass, JavaStats};
pub use javascript_analyzer::{JavaScriptAnalyzerPass, JavaScriptStats};
pub use llm::{
    LlmError, LlmProvider, LlmRequest, LlmResponse, MOCK_MODEL_NAME, MockLlmProvider, Task,
};
pub use llm_description::{
    DescriptionProgress, DescriptionScope, DescriptionStats, describe_objects,
    describe_objects_with_progress, describe_project, estimate_call_counts,
};
pub use llm_json::strip_json_fences;
pub use local_docs_analyzer::LocalDocAnalyzerPass;
pub use mysql_analyzer::{MySqlAnalyzerPass, MySqlStats};
pub use ollama::OllamaProvider;
pub use openai::OpenAiProvider;
pub use openai_responses::OpenAiResponsesProvider;
pub use oracle_catalog_analyzer::{CatalogDialect, OracleCatalogPass, OracleCatalogStats};
pub use ossie_analyzer::OssieAnalyzerPass;
pub use package_json_analyzer::PackageJsonAnalyzerPass;
pub use pentaho_analyzer::{PentahoAnalyzerPass, PentahoStats};
pub use perl_analyzer::{PerlAnalyzerPass, PerlStats};
pub use php_analyzer::{PhpAnalyzerPass, PhpStats};
pub use plpgsql_analyzer::{PlPgSqlAnalyzerPass, PlPgSqlStats};
pub use plsql_analyzer::{PlSqlAnalyzerPass, PlSqlStats};
pub use python_analyzer::{PythonAnalyzerPass, PythonStats};
pub use requirements_analyzer::RequirementsAnalyzerPass;
pub use route::{LlmRouter, RouteInfo, Wire};
pub use rust_analyzer::{RustAnalyzerPass, RustStats};
pub use schema_history::{SchemaHistoryPass, SchemaHistoryStats};
pub use sql_analyzer::{SqlAnalyzerPass, parse_ddl_structural};
pub use sql_dialect_registry::{
    DialectRegistry, DialectRule, GenericDialectParser, build_dialect_registry,
    resolve_dialect_name,
};
pub use sql_transform_analyzer::{
    SqlTransformAnalyzerPass, SqlTransformStats, StatementGraph, StatementOwner,
    parse_sql_to_statement_graphs, parse_sql_to_transform_graphs,
};
pub use talend_analyzer::{TalendAnalyzerPass, TalendStats};
pub use treasury_analyzer::TreasuryAnalyzerPass;
pub use trigger_analyzer::{TriggerAnalyzerPass, TriggerStats};
pub use tsql_analyzer::{TSqlAnalyzerPass, TSqlStats};
pub use verified_query_analyzer::VerifiedQueryAnalyzerPass;
pub use view_analyzer::{ViewAnalyzerPass, ViewStats};

#[cfg(test)]
mod relationship_determinism_guard {
    //! RFC 0135 Part C — every persisted `KirRelationship` an analyzer emits must get a
    //! deterministic id (`KirRelationship::deterministic`, or a `rel.id = <helper>` right after
    //! `KirRelationship::new`). A random id lets logically-identical relationships pile up as
    //! duplicate rows across `recover`/`commit` cycles (RFC 0070/0072). This test fails if a new
    //! bare `KirRelationship::new(` slips into production code in this crate.

    /// Remove `#[cfg(test)] mod … { … }` blocks (brace-matched) so only production code is scanned.
    pub(crate) fn strip_test_modules(src: &str) -> String {
        let mut out = String::new();
        let mut rest = src;
        while let Some(pos) = rest.find("#[cfg(test)]") {
            let (before, after) = rest.split_at(pos);
            out.push_str(before);
            // find the opening brace of the following `mod … {`
            let Some(brace) = after.find('{') else {
                out.push_str(after);
                return out;
            };
            let mut depth = 1usize;
            let mut idx = brace + 1;
            let bytes = after.as_bytes();
            while idx < bytes.len() && depth > 0 {
                match bytes[idx] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                idx += 1;
            }
            rest = &after[idx..];
        }
        out.push_str(rest);
        out
    }

    pub(crate) fn offenders(dir: &std::path::Path) -> Vec<String> {
        let mut bad = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("rs") {
                continue;
            }
            let src = strip_test_modules(&std::fs::read_to_string(&path).unwrap());
            let mut from = 0;
            while let Some(rel) = src[from..].find("KirRelationship::new(") {
                let at = from + rel;
                let window = &src[at..(at + 600).min(src.len())];
                if !window.contains(".id =") && !window.contains(".id=") {
                    let line = src[..at].matches('\n').count() + 1;
                    bad.push(format!(
                        "{}:{}",
                        path.file_name().unwrap().to_string_lossy(),
                        line
                    ));
                }
                from = at + 1;
            }
        }
        bad
    }

    #[test]
    fn no_bare_relationship_new_in_production_code() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let bad = offenders(&dir);
        assert!(
            bad.is_empty(),
            "bare `KirRelationship::new(` in production code — use `KirRelationship::deterministic` \
             (RFC 0135 Part C), or assign `rel.id = <deterministic helper>` right after: {bad:?}"
        );
    }
}
