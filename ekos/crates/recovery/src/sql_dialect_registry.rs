//! SQL dialect registry (RFC 0031) — resolves which `SqlDialectParser` a given `.sql` file
//! should be parsed with, and holds the compiled-in set of dialect crates.
//!
//! A new dialect is added the same way a new `Observer` plugin is added elsewhere in this
//! codebase: write a crate implementing `SqlDialectParser`, add it as a workspace member +
//! dependency, add one line to [`build_dialect_registry`]. This is a compile-time registry, not
//! a dynamic-loading mechanism — see RFC 0031's Non-goals.

use std::collections::HashMap;

use ekos_plugin_sql_dialect_clickhouse::ClickHouseDialectParser;
use ekos_plugin_sql_dialect_databricks::DatabricksDialectParser;
use ekos_plugin_sql_dialect_duckdb::DuckDbDialectParser;
use ekos_plugin_sql_dialect_mssql::MsSqlDialectParser;
use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;
use ekos_plugin_sql_dialect_oracle::OracleDialectParser;
use ekos_plugin_sql_dialect_postgres::PostgresDialectParser;
use ekos_plugin_sql_dialect_snowflake::SnowflakeDialectParser;
use ekos_plugin_sql_dialect_sqlite::SqliteDialectParser;
use ekos_plugin_sql_dialect_trino::TrinoDialectParser;
use ekos_sql_dialect_sdk::SqlDialectParser;
use sqlparser::dialect::{Dialect, GenericDialect};

/// The ANSI-SQL baseline — "first, follow generic ANSI SQL rules." This is the same
/// `GenericDialect` `SqlAnalyzerPass`/`SqlTransformAnalyzerPass` always used before RFC 0031,
/// now made an explicit, named, registry entry rather than an unconditional hardcoded default.
pub struct GenericDialectParser;

impl SqlDialectParser for GenericDialectParser {
    fn name(&self) -> &str {
        "generic"
    }

    fn sqlparser_dialect(&self) -> Box<dyn Dialect + Send + Sync> {
        Box::new(GenericDialect {})
    }

    /// RFC 0243: the engine is not known, so only standard SQL is safe.
    fn generation_notes(&self) -> &'static [&'static str] {
        &[
            "The engine is not known: write standard SQL — FETCH FIRST n ROWS ONLY, CAST(x AS DECIMAL(18, 4)) / y for a ratio, || to concatenate, double quotes for names — and name the dialect for engine-specific checks.",
        ]
    }
}

/// One `[[recover.sql.dialect-rules]]` entry from `ekos.toml`: files whose path matches
/// `path_glob` are parsed with `dialect` (a registry key). Rules are checked in order; the
/// first match wins.
#[derive(Debug, Clone)]
pub struct DialectRule {
    pub path_glob: String,
    pub dialect: String,
}

/// Dialect name → its parser, as [`build_dialect_registry`] returns it.
pub type DialectRegistry = HashMap<String, Box<dyn SqlDialectParser>>;

/// Builds the compiled-in dialect registry. Registering a new dialect crate means adding one
/// line here (plus the workspace member + dependency) — see this module's top-level doc.
pub fn build_dialect_registry() -> HashMap<String, Box<dyn SqlDialectParser>> {
    let mut registry: HashMap<String, Box<dyn SqlDialectParser>> = HashMap::new();
    registry.insert("generic".to_string(), Box::new(GenericDialectParser));
    registry.insert("mysql".to_string(), Box::new(MySqlDialectParser::MYSQL));
    registry.insert("mariadb".to_string(), Box::new(MySqlDialectParser::MARIADB));
    registry.insert("postgres".to_string(), Box::new(PostgresDialectParser));
    // Alias preserved from `sql_transform_analyzer.rs`'s old private `dialect_for`, same
    // rationale as the mssql aliases below.
    registry.insert("postgresql".to_string(), Box::new(PostgresDialectParser));
    registry.insert("snowflake".to_string(), Box::new(SnowflakeDialectParser));
    registry.insert("databricks".to_string(), Box::new(DatabricksDialectParser));
    // RFC 0056: registered here for consistency with every other dialect (and for file-based
    // `.sql` recovery against ClickHouse), but Stage 2's live query gate constructs
    // `ClickHouseDialectParser` directly rather than looking it up here.
    registry.insert("clickhouse".to_string(), Box::new(ClickHouseDialectParser));
    // RFC 0190: the SQL dbt-trino models and EKOS Lakehouse pipelines are written in.
    registry.insert("trino".to_string(), Box::new(TrinoDialectParser));
    // RFC 0259: DuckDB, the engine gold marts are served from (dbt-duckdb models, `ekos sql
    // check --duckdb`).
    registry.insert("duckdb".to_string(), Box::new(DuckDbDialectParser));
    // RFC 0210: Oracle schemas and SQL*Plus scripts. `init --detect` has scored Oracle markers
    // since RFC 0152; this is the parser that name now resolves to.
    registry.insert("oracle".to_string(), Box::new(OracleDialectParser));
    registry.insert("plsql".to_string(), Box::new(OracleDialectParser));
    // RFC 0242: SQLite, for the text-to-SQL checks (BIRD's databases are SQLite files).
    registry.insert("sqlite".to_string(), Box::new(SqliteDialectParser));
    // Same alias set `sql_transform_analyzer.rs`'s old private `dialect_for` recognized —
    // preserved exactly so unifying both passes on this registry doesn't regress existing
    // `dialect = "mssql"`/`"tsql"`/`"synapse"` workspace configs.
    registry.insert(
        "mssql".to_string(),
        Box::new(MsSqlDialectParser::new("mssql")),
    );
    registry.insert(
        "tsql".to_string(),
        Box::new(MsSqlDialectParser::new("tsql")),
    );
    registry.insert(
        "synapse".to_string(),
        Box::new(MsSqlDialectParser::new("synapse")),
    );
    registry
}

/// Resolves the dialect for one file: the first `rule` whose `path_glob` matches `rel_path`
/// wins; otherwise falls back to `default_dialect`. Returns `None` only if the resolved name
/// isn't in `registry` (a config error — an unknown dialect name was configured), in which case
/// callers should fall back to `"generic"` explicitly rather than silently guessing.
pub fn resolve_dialect_name<'a>(
    rules: &'a [DialectRule],
    default_dialect: &'a str,
    rel_path: &str,
) -> &'a str {
    for rule in rules {
        match glob::Pattern::new(&rule.path_glob) {
            Ok(pattern) if pattern.matches(rel_path) => return rule.dialect.as_str(),
            Ok(_) => continue,
            Err(_) => continue, // malformed glob — skip rather than fail the whole recover run
        }
    }
    default_dialect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_contains_generic_mysql_and_postgres() {
        let registry = build_dialect_registry();
        assert!(registry.contains_key("generic"));
        assert!(registry.contains_key("mysql"));
        assert!(registry.contains_key("postgres"));
        assert_eq!(registry.get("mysql").unwrap().name(), "mysql");
        assert_eq!(registry.get("postgres").unwrap().name(), "postgres");
        assert_eq!(registry.get("generic").unwrap().name(), "generic");
    }

    /// RFC 0039: snowflake/databricks are real registry entries now, not only reachable via
    /// `sql_transform_analyzer.rs`'s formerly-private `dialect_for`.
    #[test]
    fn registry_contains_snowflake_and_databricks() {
        let registry = build_dialect_registry();
        assert!(registry.contains_key("snowflake"));
        assert!(registry.contains_key("databricks"));
        assert_eq!(registry.get("snowflake").unwrap().name(), "snowflake");
        assert_eq!(registry.get("databricks").unwrap().name(), "databricks");
    }

    /// RFC 0039: mssql/tsql/synapse must be real registry entries, not only reachable via
    /// `sql_transform_analyzer.rs`'s formerly-private `dialect_for` — regression guard for the
    /// exact alias set that pass used to recognize.
    #[test]
    fn registry_contains_trino() {
        let registry = build_dialect_registry();
        assert_eq!(registry.get("trino").unwrap().name(), "trino");
        assert_eq!(registry.get("duckdb").unwrap().name(), "duckdb");
        assert_eq!(registry.get("oracle").unwrap().name(), "oracle");
        assert_eq!(registry.get("plsql").unwrap().name(), "oracle");
    }

    #[test]
    fn registry_contains_mssql_aliases() {
        let registry = build_dialect_registry();
        for alias in ["mssql", "tsql", "synapse"] {
            assert!(registry.contains_key(alias), "missing alias: {alias}");
            assert_eq!(registry.get(alias).unwrap().name(), alias);
        }
    }

    #[test]
    fn resolve_dialect_name_falls_back_to_default_with_no_rules() {
        let resolved = resolve_dialect_name(&[], "generic", "DB Scripts/anything.sql");
        assert_eq!(resolved, "generic");
    }

    #[test]
    fn resolve_dialect_name_matches_first_rule_by_path_glob() {
        let rules = vec![
            DialectRule {
                path_glob: "**/mysql/**/*.sql".to_string(),
                dialect: "mysql".to_string(),
            },
            DialectRule {
                path_glob: "**/postgres/**/*.sql".to_string(),
                dialect: "postgres".to_string(),
            },
        ];

        assert_eq!(
            resolve_dialect_name(&rules, "generic", "db/mysql/create.sql"),
            "mysql"
        );
        assert_eq!(
            resolve_dialect_name(&rules, "generic", "db/postgres/create.sql"),
            "postgres"
        );
        assert_eq!(
            resolve_dialect_name(&rules, "generic", "db/other/create.sql"),
            "generic"
        );
    }

    /// The real, motivating case from this session's testing: a single workspace with
    /// dialect-mixed folders (AdventureWorks' "Destination MySQL" vs "Source MSSQL").
    #[test]
    fn resolve_dialect_name_handles_mixed_dialect_workspace() {
        let rules = vec![
            DialectRule {
                path_glob: "*MySQL*/*.sql".to_string(),
                dialect: "mysql".to_string(),
            },
            DialectRule {
                path_glob: "*MSSQL*/*.sql".to_string(),
                dialect: "generic".to_string(),
            },
        ];
        assert_eq!(
            resolve_dialect_name(
                &rules,
                "generic",
                "Destination MySQL/create.eae_data_management_mmjja.sql"
            ),
            "mysql"
        );
        assert_eq!(
            resolve_dialect_name(
                &rules,
                "generic",
                "Source MSSQL/transactional.testing.scenarios.sql"
            ),
            "generic"
        );
    }
    /// RFC 0243: every registered dialect says how to write SQL for it.
    #[test]
    fn every_registered_dialect_has_generation_notes() {
        for (name, parser) in build_dialect_registry() {
            assert!(
                !parser.generation_notes().is_empty(),
                "dialect {name} has no generation notes"
            );
            if name != "generic" {
                assert_ne!(
                    parser.facts().row_limit,
                    ekos_sql_dialect_sdk::RowLimit::Unknown,
                    "dialect {name} states no row-limit form"
                );
            }
        }
    }
}
