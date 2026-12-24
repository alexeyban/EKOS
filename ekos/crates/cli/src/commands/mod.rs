pub mod annotate;
pub mod architecture;
pub mod artifact;
pub mod ask;
pub mod branch;
pub mod build;
pub mod catalogue;
pub mod check;
pub mod clean;
pub mod clickhouse;
pub mod cluster;
pub mod commit;
pub mod compile;
pub mod config;
pub mod conflicts;
pub mod console;
pub mod coverage;
pub mod database;
pub mod dbt;
pub mod diagnostics_log;
pub mod diff;
pub mod docs;
pub mod docs_check;
pub mod docs_estate;
pub mod docs_narrate;
pub mod docs_project;
pub mod docs_twin;
pub mod doctor;
pub mod ekl;
pub mod eval;
pub mod eval_bench;
pub mod eval_critic;
pub mod export;
pub mod export_rdf;
pub mod extension_pages;
pub mod freshness;
pub mod govern;
pub mod govern_access;
pub mod graph;
pub mod home_backup;
pub mod home_remote;
pub mod identity;
pub mod import;
pub mod inbox;
pub mod init;
pub mod interaction;
pub mod ledger;
pub mod llm;
pub mod marketing;
pub mod mcp;
pub mod migrate;
pub mod migrate_logic;
pub mod openlineage;
pub mod probe;
pub mod profile;
pub mod project;
pub mod query;
pub mod query_log;
pub mod questionnaire;
pub mod questions;
pub mod recover;
pub mod relationships;
pub mod replay;
pub mod resolve;
pub mod review;
pub mod semantics;
pub mod session;
pub mod setup;
pub mod setup_server;
#[cfg(test)]
mod setup_tests;
pub mod simulate;
pub mod source;
pub mod sparql;
pub mod sql_check;
pub mod store;
pub mod studio;
pub mod studio_deploy;
pub mod studio_upgrade;
pub mod talend;
pub mod testimony;
pub mod transformation;
pub mod treasury;
pub mod uninstall_server;
pub mod workflow;

use ekos_compiler_core::EkosConfig;

/// Default log filter: the workspace's level for EKOS, but tantivy quieted to `warn`.
///
/// RFC 0142 — at `info` (the default), tantivy logs a line per segment file it creates or garbage-
/// collects, so a real `commit` buries its own output under dozens of `Deleted "52274…fieldnorm"`
/// lines about index bookkeeping the user did not ask about. Warnings and errors still come
/// through, and `EKOS_LOG` overrides the whole filter — `EKOS_LOG=info,tantivy=info` restores the
/// old behaviour for anyone debugging the index itself.
///
/// RFC 0252 §3.5: the SQL Server driver (`tiberius`) is quieted to `error` too — it warns on every
/// connection whose `connect` asked to trust the server's certificate, which the person already
/// chose explicitly, and the line on stdout would break `ekos database test --json`.
fn default_filter(level: &str) -> String {
    // RFC 0220: run-log events go to the run log, not the terminal (stdout has its own summary).
    format!("{level},tantivy=warn,tiberius=error,ekos_run_log=off,ekos_model_call=off")
}

pub fn init_logging(config: &EkosConfig) {
    init_logging_with(config, None);
}

/// [`init_logging`], plus the command's run log when it has one (RFC 0220).
pub fn init_logging_with(config: &EkosConfig, run_log: Option<&crate::run_log::RunLog>) {
    use tracing_subscriber::prelude::*;
    let level = &config.workspace.log_level;
    let format =
        std::env::var("EKOS_LOG_FORMAT").unwrap_or_else(|_| config.workspace.log_format.clone());
    let filter = tracing_subscriber::EnvFilter::try_from_env("EKOS_LOG")
        .unwrap_or_else(|_| default_filter(level).into());
    let terminal = if format == "json" {
        tracing_subscriber::fmt::layer()
            .json()
            .with_writer(crate::ascii::stdout)
            .with_filter(filter)
            .boxed()
    } else {
        tracing_subscriber::fmt::layer()
            .with_writer(crate::ascii::stdout)
            .with_filter(filter)
            .boxed()
    };
    tracing_subscriber::registry()
        .with(terminal)
        .with(run_log.map(|log| log.layer()))
        .init();
}

/// Logging for the MCP server: stdout carries JSON-RPC frames only, so all
/// diagnostics must go to stderr.
pub fn init_logging_stderr(config: &EkosConfig) {
    init_logging_stderr_with(config, None);
}

/// [`init_logging_stderr`], plus the command's run log when it has one (RFC 0218).
pub fn init_logging_stderr_with(config: &EkosConfig, run_log: Option<&crate::run_log::RunLog>) {
    use tracing_subscriber::prelude::*;
    let level = &config.workspace.log_level;
    let filter = tracing_subscriber::EnvFilter::try_from_env("EKOS_LOG")
        .unwrap_or_else(|_| default_filter(level).into());
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(crate::ascii::stderr)
                .with_filter(filter),
        )
        .with(run_log.map(|log| log.layer()))
        .init();
}

#[cfg(test)]
mod tests {
    use super::default_filter;

    /// RFC 0142 — the directive must actually *parse*, not just look right.
    ///
    /// `EnvFilter::from(&str)` (what `init_logging` reaches via `.into()`) is lossy: an
    /// unparseable directive is dropped silently, which here would mean the tantivy noise quietly
    /// coming back with nothing to indicate why. Parsing strictly in a test is the only thing that
    /// rules that out.
    #[test]
    fn the_default_filter_is_a_valid_directive_that_quiets_tantivy() {
        for level in ["info", "debug", "warn"] {
            let f = default_filter(level);
            assert_eq!(
                f,
                format!("{level},tantivy=warn,tiberius=error,ekos_run_log=off,ekos_model_call=off")
            );
            tracing_subscriber::EnvFilter::builder()
                .parse(&f)
                .unwrap_or_else(|e| panic!("default filter {f:?} must parse strictly: {e}"));
        }
    }
}
#[cfg(test)]
mod review_guard;
