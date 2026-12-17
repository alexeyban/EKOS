//! `ekos sql check`, `ekos sql generate` and the `ekos_sql_check` MCP tool (RFC 0242/0243).
//!
//! `check` lints a query against the project's compiled schema (tables, columns, keys and foreign
//! keys from the ledger) and the dialect's documented behaviour; with a database
//! (`--database <name>` from `[[databases]]`, or `--sqlite <file>`) it also runs the probes
//! through that database plugin's read-only session. `generate` is RFC 0242's agent over the same
//! schema, the dialect's generation notes and, with a database, the same probes. Nothing writes:
//! every live probe passes the single-SELECT guard and runs in a read-only session.
//!
//! The drivers are blocking, their sessions are not `Send`, and the PostgreSQL driver panics
//! inside an async runtime, so a database session lives on its own plain thread
//! ([`ProbeWorker`]): it connects there, answers queries sent over a channel, and is dropped
//! there. The agent's runtime only waits on the channel.

use super::store::open_store_read_only;
use anyhow::{Context, Result, anyhow, bail};
use ekos_compiler_core::EkosConfig;
use ekos_compiler_core::config::{DatabaseConfig, DatabaseKind};
use ekos_ledger::KnowledgeReader;
use ekos_recovery::LlmProvider;
use ekos_sql_dialect_sdk::SqlDialectParser;
use ekos_sqlgen::agent::{AgentConfig, AgentOutcome, Toolbox};
use ekos_sqlgen::lint::lint;
use ekos_sqlgen::probe::Probe;
use ekos_sqlgen::{Finding, Schema};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

/// Most tables a generation prompt shows; the agent's tools reach the rest.
const PROMPT_TABLES: usize = 40;
/// Rows of the result `check` prints.
const SHOWN_ROWS: usize = 5;

/// The dialect a check uses when neither `--dialect` nor a database names one: the project's
/// first SQL dialect rule, else `generic` (no dialect-dependent check fires).
pub fn dialect_name(config: &EkosConfig, asked: Option<&str>) -> String {
    asked
        .map(str::to_string)
        .or_else(|| {
            config
                .recover
                .sql
                .dialect_rules
                .first()
                .map(|r| r.dialect.clone())
        })
        .unwrap_or_else(|| "generic".into())
}

fn kind_dialect(kind: &DatabaseKind) -> &'static str {
    match kind {
        DatabaseKind::Oracle => "oracle",
        DatabaseKind::Postgres => "postgres",
        DatabaseKind::Clickhouse => "clickhouse",
        DatabaseKind::Sqlserver => "mssql",
        // No Informix grammar: the generic one, as the probe's guard uses.
        DatabaseKind::Informix => "generic",
        DatabaseKind::Duckdb => "duckdb",
        DatabaseKind::Mysql => "mysql",
    }
}

/// The schema the ledger holds (through the store, so a read scope applies), with what the
/// project's current Apache Ossie models state about it (RFC 0246): synonyms, keys, declared
/// joins, metrics. `ossie_files` is the `ossie/current.json` list.
pub fn schema_of(
    store: &dyn KnowledgeReader,
    ossie_files: Option<&std::collections::BTreeSet<String>>,
) -> Result<Schema> {
    let objects = store.all_objects()?;
    let relationships = store.all_relationships()?;
    let knowledge = ekos_ossie::knowledge::resolve(&objects, &relationships, ossie_files);
    Ok(Schema::from_ledger(&objects, &relationships).with_ossie(&knowledge))
}

/// [`schema_of`] for a workspace: its own Ossie file list; examples (RFC 0276) only from the
/// latest compile, so a deleted query file is never offered; and what people stated — shared,
/// approved annotations and confirmed code meanings.
pub(crate) fn schema_for(
    config: &EkosConfig,
    cwd: &Path,
    store: &dyn KnowledgeReader,
) -> Result<Schema> {
    let mut schema = schema_of(
        store,
        super::export::current_ossie_files(config, cwd).as_ref(),
    )?;
    let model = config.ekos_dir(cwd).join("ckm").join("model.json");
    if let Some(ids) = super::interaction::compiled_ids(&model) {
        schema.examples.retain(|e| {
            e.id.parse::<ekos_kir::KirId>()
                .is_ok_and(|id| ids.contains(&id))
        });
    }
    let objects = store.all_objects()?;
    let semantics = super::semantics::items_in(config, cwd, store).unwrap_or_default();
    ekos_sqlgen::knowledge::add_stated_knowledge(&mut schema, &objects, &semantics);
    // RFC 0277: what `ekos profile run` measured on the live databases, and numbered columns.
    schema.add_measured(&super::profile::load_conventions(config, cwd));
    schema.add_repeated_group_notes();
    Ok(schema)
}

fn parser_for(dialect: &str) -> Result<Box<dyn SqlDialectParser>> {
    let mut registry = ekos_recovery::build_dialect_registry();
    if let Some(p) = registry.remove(dialect) {
        return Ok(p);
    }
    let mut known: Vec<&String> = registry.keys().collect();
    known.sort();
    bail!(
        "unknown dialect {dialect:?}; known: {}",
        known
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The dialect's rules for writing SQL, for whoever is about to write some.
pub fn notes(dialect: &str) -> Result<Vec<&'static str>> {
    Ok(parser_for(dialect)?.generation_notes().to_vec())
}

/// The static check's result as one JSON document.
pub fn check(schema: &Schema, sql: &str, dialect: &str) -> Result<Value> {
    let parser = parser_for(dialect)?;
    let sql = parser.preprocess(sql);
    let sqlparser_dialect = parser.sqlparser_dialect();
    let (parse_error, findings): (Option<String>, Vec<Finding>) =
        match lint(&sql, sqlparser_dialect.as_ref(), &parser.facts(), schema) {
            Ok((a, mut f)) => {
                if let Some(r) = parser.reference() {
                    f.extend(ekos_sqlgen::lint::unknown_functions(&a, r));
                }
                (None, f)
            }
            Err((e, f)) => (Some(e), f),
        };
    Ok(report(schema, dialect, parse_error, findings, None, None))
}

fn report(
    schema: &Schema,
    dialect: &str,
    parse_error: Option<String>,
    findings: Vec<Finding>,
    probed: Option<Result<String, String>>,
    preview: Option<&ekos_sqlgen::probe::Preview>,
) -> Value {
    let notes = parser_for(dialect)
        .map(|p| p.generation_notes().to_vec())
        .unwrap_or_default();
    let note = match (&probed, schema.tables.is_empty()) {
        (_, true) => "the ledger holds no tables: nothing to check names against".to_string(),
        (Some(Ok(label)), _) => format!("checked against {label}, read-only"),
        (Some(Err(why)), _) => format!("static checks only — the database was not queried: {why}"),
        (None, _) => "static checks only: value spellings, row counts and results need a \
                      database (--database, --sqlite or --duckdb)"
            .into(),
    };
    let preview = preview.map(|p| {
        json!({
            "columns": p.columns,
            "rows": p.rows.iter().take(SHOWN_ROWS).collect::<Vec<_>>(),
            "more": p.truncated || p.rows.len() > SHOWN_ROWS,
        })
    });
    json!({
        "dialect": dialect,
        "tables_known": schema.tables.len(),
        "foreign_keys_known": schema.foreign_keys.len(),
        "parse_error": parse_error,
        "findings": findings,
        "result": preview,
        "note": note,
        "dialect_notes": notes,
    })
}

/// `ekos_sql_check {sql?, dialect?}`: findings for `sql`, and the dialect's notes; with no `sql`,
/// the notes alone (for an agent about to write a query).
pub fn agent_check(
    config: &EkosConfig,
    workspace: &Path,
    store: &dyn KnowledgeReader,
    args: &Value,
) -> Result<Value> {
    let dialect = dialect_name(config, args.get("dialect").and_then(Value::as_str));
    let mut out = match args.get("sql").and_then(Value::as_str) {
        Some(sql) => check(&schema_for(config, workspace, store)?, sql, &dialect)?,
        None => json!({ "dialect": dialect, "dialect_notes": notes(&dialect)? }),
    };
    add_reference(&mut out, &dialect, args)?;
    Ok(out)
}

/// [`agent_check`] over a schema already built (the MCP server keeps one per store state).
pub fn agent_check_schema(config: &EkosConfig, schema: &Schema, args: &Value) -> Result<Value> {
    let dialect = dialect_name(config, args.get("dialect").and_then(Value::as_str));
    let mut out = match args.get("sql").and_then(Value::as_str) {
        Some(sql) => check(schema, sql, &dialect)?,
        None => json!({ "dialect": dialect, "dialect_notes": notes(&dialect)? }),
    };
    add_reference(&mut out, &dialect, args)?;
    Ok(out)
}

/// RFC 0277: the `topics` argument — the dialect reference's entries on those topics (`all` for
/// every one), each with the form to write, what it means and the official page. Added as
/// `reference` to the answer; an unknown topic is named with the ones there are.
fn add_reference(out: &mut Value, dialect: &str, args: &Value) -> Result<()> {
    let Some(asked) = args.get("topics") else {
        return Ok(());
    };
    let topics: Vec<String> = match asked {
        Value::String(s) => s.split(',').map(|t| t.trim().to_lowercase()).collect(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .map(|t| t.trim().to_lowercase())
            .collect(),
        _ => bail!("topics must be a list of topic names (or \"all\")"),
    };
    out["reference"] = reference_json(parser_for(dialect)?.reference(), &topics);
    Ok(())
}

/// The entries of `reference` on `topics`, as JSON. Pure.
pub fn reference_json(
    reference: Option<&'static ekos_sql_dialect_sdk::DialectReference>,
    topics: &[String],
) -> Value {
    let Some(r) = reference else {
        return json!({
            "entries": [],
            "note": "no sourced reference for this dialect yet (sqlite, postgres and mysql have one)",
        });
    };
    let mut available: Vec<&str> = r.entries.iter().map(|e| e.topic).collect();
    available.sort_unstable();
    available.dedup();
    let all = topics.iter().any(|t| t == "all");
    let entries: Vec<Value> = r
        .entries
        .iter()
        .filter(|e| all || topics.iter().any(|t| t == e.topic))
        .map(|e| {
            json!({
                "id": e.id, "topic": e.topic, "write": e.write, "meaning": e.meaning,
                "instead_of": e.instead_of, "url": e.url,
            })
        })
        .collect();
    let unknown: Vec<&String> = topics
        .iter()
        .filter(|t| *t != "all" && !available.contains(&t.as_str()))
        .collect();
    let mut v = json!({
        "engine": r.engine, "version": r.version, "entries": entries, "topics": available,
    });
    if !unknown.is_empty() {
        v["topics_unknown"] = json!(unknown);
    }
    v
}

/// Where probe queries may go.
#[derive(Debug, Clone)]
pub enum Target {
    None,
    Database(DatabaseConfig),
    Sqlite(PathBuf),
    /// RFC 0259 D4: a DuckDB file, opened read-only with external access off and the
    /// configuration locked.
    Duckdb(PathBuf),
}

/// A local database file to probe instead of a `[[databases]]` entry.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalFiles<'a> {
    pub sqlite: Option<&'a Path>,
    pub duckdb: Option<&'a Path>,
}

/// A connected probe and its label.
type Connected = (Box<dyn Probe>, String);

impl Target {
    pub fn pick(
        config: &EkosConfig,
        database: Option<&str>,
        files: LocalFiles<'_>,
    ) -> Result<Self> {
        let file = match (files.sqlite, files.duckdb) {
            (Some(_), Some(_)) => bail!("give --sqlite or --duckdb, not both"),
            (Some(p), None) => Some(Target::Sqlite(p.to_path_buf())),
            (None, Some(p)) => Some(Target::Duckdb(p.to_path_buf())),
            (None, None) => None,
        };
        match (database, file) {
            (Some(_), Some(_)) => bail!("give --database or a database file, not both"),
            (Some(name), None) => config
                .databases
                .iter()
                .find(|d| d.name == name)
                .cloned()
                .map(Target::Database)
                .ok_or_else(|| {
                    anyhow!("no database {name:?} in this project (ekos database list)")
                }),
            (None, Some(file)) => Ok(file),
            (None, None) => Ok(Target::None),
        }
    }

    /// The schema as this target sees it: a database's own live tables when it has any.
    fn narrow(&self, schema: Schema) -> Schema {
        match self {
            Target::Database(d) => schema.for_database(&d.name),
            _ => schema,
        }
    }

    /// The dialect the target implies, if any.
    fn dialect(&self) -> Option<&'static str> {
        match self {
            Target::None => None,
            Target::Database(d) => Some(kind_dialect(&d.kind)),
            Target::Sqlite(_) => Some("sqlite"),
            Target::Duckdb(_) => Some("duckdb"),
        }
    }

    /// Connects (on the calling thread). `Ok(None)` without a target; `Err` says why the
    /// database will not be queried.
    fn connect(&self, allow_writable_role: bool) -> Result<Option<Connected>, String> {
        let run_id = format!("sql-{}", chrono::Utc::now().format("%Y%m%dT%H%M%S"));
        Ok(Some(match self {
            Target::None => return Ok(None),
            Target::Sqlite(path) => {
                let db = ekos_evals::bench::sqlexec::Db::open(path).map_err(|e| e.to_string())?;
                (
                    Box::new(SqliteFile(db)) as Box<dyn Probe>,
                    format!("sqlite:{}", path.display()),
                )
            }
            Target::Duckdb(path) => {
                let p = ekos_plugin_duckdb::probe::DuckDbProbe::open(
                    path,
                    ekos_plugin_duckdb::probe::DEFAULT_DEADLINE,
                )?;
                let label = p.label().to_string();
                (Box::new(p) as Box<dyn Probe>, label)
            }
            Target::Database(d) => connect_database(d, &run_id, allow_writable_role)?,
        }))
    }
}

fn connect_database(
    d: &DatabaseConfig,
    run_id: &str,
    allow_writable_role: bool,
) -> Result<Connected, String> {
    Ok(match d.kind {
        DatabaseKind::Postgres => {
            let c =
                ekos_plugin_postgres::PgConnection::parse(&d.connect, &d.user, &d.password_env)?;
            let p = ekos_plugin_postgres::probe::PgProbe::connect(&c, run_id, allow_writable_role)?;
            (Box::new(p), c.label())
        }
        DatabaseKind::Clickhouse => {
            let c = ekos_plugin_clickhouse::catalog::ChConnection::parse(
                &d.connect,
                &d.user,
                &d.password_env,
            )?;
            let label = c.label();
            (
                Box::new(ekos_plugin_clickhouse::probe::ChProbe::new(c)?),
                label,
            )
        }
        DatabaseKind::Sqlserver => {
            let c = ekos_plugin_sqlserver::SqlServerConnection::parse(
                &d.connect,
                &d.user,
                &d.password_env,
            )?;
            let p = ekos_plugin_sqlserver::probe::SqlServerProbe::connect(
                &c,
                &d.owners,
                run_id,
                allow_writable_role,
            )?;
            (Box::new(p), c.label())
        }
        // RFC 0323.
        DatabaseKind::Mysql => {
            let c =
                ekos_plugin_mysql::MySqlConnection::parse(&d.connect, &d.user, &d.password_env)?;
            let p =
                ekos_plugin_mysql::probe::MySqlProbe::connect(&c, &d.owners, allow_writable_role)?;
            (Box::new(p), c.label())
        }
        DatabaseKind::Informix => {
            let c = ekos_plugin_informix::InformixConnection::parse(
                &d.connect,
                &d.user,
                &d.password_env,
            )?;
            let p = ekos_plugin_informix::probe::InformixProbe::connect(
                &c,
                &d.owners,
                run_id,
                allow_writable_role,
            )?;
            (Box::new(p), c.label())
        }
        // RFC 0259 D5: the file, through the same locked session as `--duckdb`. Relative to the
        // workspace root, which is the working directory once a project is selected.
        DatabaseKind::Duckdb => {
            let cwd = std::env::current_dir().map_err(error_text)?;
            let path = super::database::duckdb_file(d, &cwd).map_err(error_text)?;
            let p = ekos_plugin_duckdb::probe::DuckDbProbe::open(
                &path,
                ekos_plugin_duckdb::probe::DEFAULT_DEADLINE,
            )?;
            let label = p.label().to_string();
            (Box::new(p), label)
        }
        DatabaseKind::Oracle => {
            let c = ekos_plugin_oracle::OraConnection {
                connect_string: d.connect.clone(),
                user: d.user.clone(),
                password_env: d.password_env.clone(),
            };
            let label = c.label();
            (
                Box::new(ekos_plugin_oracle::probe::OraProbe::connect(&c, run_id)?),
                label,
            )
        }
    })
}

/// An error as the text a probe reports.
fn error_text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// A local SQLite file, opened read-only (the bench's probe, with a 30-second deadline).
struct SqliteFile(ekos_evals::bench::sqlexec::Db);

impl Probe for SqliteFile {
    fn preview(&self, sql: &str, max_rows: usize) -> Result<ekos_sqlgen::probe::Preview, String> {
        ekos_sqlgen::guard::single_select(sql, &sqlparser::dialect::SQLiteDialect {})?;
        ekos_evals::bench::sqlexec::DbProbe {
            db: &self.0,
            timeout: std::time::Duration::from_secs(30),
        }
        .preview(sql, max_rows)
    }
}

/// Lint plus, with a target, the probes on it.
pub fn check_on(
    schema: &Schema,
    sql: &str,
    dialect: &str,
    target: &Target,
    allow_writable_role: bool,
) -> Result<Value> {
    if matches!(target, Target::None) {
        return check(schema, sql, dialect);
    }
    let parser = parser_for(dialect)?;
    let sql = parser.preprocess(sql);
    let sqlparser_dialect = parser.sqlparser_dialect();
    let parse_error = lint(&sql, sqlparser_dialect.as_ref(), &parser.facts(), schema)
        .err()
        .map(|(e, _)| e);
    let (worker, probed) = ProbeWorker::start(target, allow_writable_role);
    let tb = Toolbox {
        schema,
        dialect: sqlparser_dialect.as_ref(),
        facts: parser.facts(),
        probe: worker.as_ref().map(|w| w as &dyn Probe),
        checks: None,
        reference: parser.reference(),
    };
    let (preview, findings) = tb.check(&sql);
    Ok(report(
        schema,
        dialect,
        parse_error,
        findings,
        probed,
        preview.as_ref(),
    ))
}

/// A connection attempt as (the probe, what to report about it).
#[allow(clippy::type_complexity)]
fn split(
    connected: Result<Option<Connected>, String>,
) -> (Option<Box<dyn Probe>>, Option<Result<String, String>>) {
    match connected {
        Ok(Some((p, label))) => (Some(p), Some(Ok(label))),
        Ok(None) => (None, None),
        Err(why) => (None, Some(Err(why))),
    }
}

type Request = (
    String,
    usize,
    mpsc::Sender<Result<ekos_sqlgen::probe::Preview, String>>,
);

/// A database session on its own thread, queried over a channel.
pub(crate) struct ProbeWorker {
    tx: mpsc::Sender<Request>,
}

impl ProbeWorker {
    /// Connects on a new thread. The probe is `None` without a target or when the database will
    /// not be queried; the second value says which, for the report.
    pub(crate) fn start(
        target: &Target,
        allow_writable_role: bool,
    ) -> (Option<ProbeWorker>, Option<Result<String, String>>) {
        if matches!(target, Target::None) {
            return (None, None);
        }
        let target = target.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            let (probe, status) = split(target.connect(allow_writable_role));
            let _ = ready_tx.send(status);
            if let Some(p) = probe {
                // Ends when the worker's sender is dropped.
                for (sql, max_rows, reply) in rx {
                    let _ = reply.send(p.preview(&sql, max_rows));
                }
            }
        });
        match ready_rx.recv() {
            Ok(Some(Ok(label))) => (Some(ProbeWorker { tx }), Some(Ok(label))),
            Ok(status) => (None, status),
            Err(_) => (None, Some(Err("the database thread stopped".into()))),
        }
    }
}

impl Probe for ProbeWorker {
    fn preview(&self, sql: &str, max_rows: usize) -> Result<ekos_sqlgen::probe::Preview, String> {
        let (reply, answer) = mpsc::channel();
        self.tx
            .send((sql.to_string(), max_rows, reply))
            .map_err(|_| "the database thread stopped".to_string())?;
        answer
            .recv()
            .map_err(|_| "the database thread stopped".to_string())?
    }
}

pub struct CheckOpts<'a> {
    pub file: Option<&'a PathBuf>,
    pub dialect: Option<&'a str>,
    pub database: Option<&'a str>,
    pub files: LocalFiles<'a>,
    pub allow_writable_role: bool,
    pub json: bool,
}

fn read_sql(file: Option<&PathBuf>) -> Result<String> {
    match file {
        Some(p) if p.as_os_str() != "-" => {
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))
        }
        _ => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            Ok(s)
        }
    }
}

fn pick_dialect(config: &EkosConfig, asked: Option<&str>, target: &Target) -> String {
    asked
        .map(str::to_string)
        .or_else(|| target.dialect().map(str::to_string))
        .unwrap_or_else(|| dialect_name(config, None))
}

/// `ekos sql check [FILE|-] [--dialect D] [--database NAME | --sqlite FILE | --duckdb FILE]
/// [--json]`.
pub fn run(config: &EkosConfig, cwd: &Path, o: CheckOpts<'_>) -> Result<()> {
    let sql = read_sql(o.file)?;
    let target = Target::pick(config, o.database, o.files)?;
    let store = open_store_read_only(config, cwd)?;
    let schema = target.narrow(schema_for(config, cwd, store.as_ref())?);
    let dialect = pick_dialect(config, o.dialect, &target);
    let v = check_on(&schema, &sql, &dialect, &target, o.allow_writable_role)?;
    if o.json {
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        print_check(&v);
    }
    Ok(())
}

fn print_check(v: &Value) {
    println!(
        "Checked against {} tables and {} foreign keys ({} dialect).",
        v["tables_known"],
        v["foreign_keys_known"],
        v["dialect"].as_str().unwrap_or("")
    );
    let findings = v["findings"].as_array().cloned().unwrap_or_default();
    if findings.is_empty() {
        println!("No problems found.");
    }
    for f in findings {
        println!(
            "{} {}: {}",
            f["severity"].as_str().unwrap_or(""),
            f["code"].as_str().unwrap_or(""),
            f["message"].as_str().unwrap_or("")
        );
    }
    if let Some(r) = v["result"].as_object() {
        print_result(r);
    }
    println!("{}", v["note"].as_str().unwrap_or(""));
}

fn print_result(r: &serde_json::Map<String, Value>) {
    println!("\nResult:");
    let cols: Vec<&str> = r["columns"]
        .as_array()
        .map(|c| c.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    println!("  {}", cols.join(" | "));
    for row in r["rows"].as_array().cloned().unwrap_or_default() {
        let cells: Vec<String> = row
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|c| c.as_str().map_or("NULL".to_string(), str::to_string))
            .collect();
        println!("  {}", cells.join(" | "));
    }
    if r["more"] == true {
        println!("  …");
    }
}

pub struct GenerateOpts<'a> {
    pub question: &'a str,
    pub dialect: Option<&'a str>,
    pub database: Option<&'a str>,
    pub files: LocalFiles<'a>,
    pub max_turns: usize,
    pub max_tokens: u32,
    pub allow_metered: bool,
    pub allow_writable_role: bool,
    pub json: bool,
    /// RFC 0276: write the final SQL as a draft verified query (no `verified-by` yet).
    pub save_as: Option<&'a Path>,
}

/// The task prompt for one question.
pub fn generation_prompt(schema: &Schema, dialect: &str, question: &str) -> Result<String> {
    let tables = schema.relevant(question, PROMPT_TABLES);
    let shown = if tables.len() < schema.tables.len() {
        format!(
            " — {} of its {} tables, picked for the question; search_schema and describe_table \
             reach the rest",
            tables.len(),
            schema.tables.len()
        )
    } else {
        String::new()
    };
    let notes: String = notes(dialect)?.iter().map(|n| format!("- {n}\n")).collect();
    // RFC 0276: verified queries and estate SQL like the question, after the schema.
    let parser = parser_for(dialect)?;
    let found = ekos_sqlgen::examples::similar(
        question,
        schema,
        parser.sqlparser_dialect().as_ref(),
        ekos_sqlgen::examples::MAX_EXAMPLES,
    );
    let examples = ekos_sqlgen::examples::render(&found);
    Ok(format!(
        "Task:\nWrite one SQL query for the {dialect} database described below that answers the \
         question.\n\nDatabase schema (compiled by EKOS from the project's sources{shown}):\n\
         {}{examples}\nHow to write SQL for {dialect}:\n{notes}\nQuestion:\n{question}\n\nInstructions:\n\
         - Use only the tables and columns shown, or ones the tools find; never invent a name.\n\
         - Return exactly the columns the question asks for, in the order it asks for them.\n\
         - Before counting or averaging, check each table's grain: when an entity appears in \
         several rows, count DISTINCT entities if the question is about entities.\n\
         - Join on the foreign keys listed (`joins:`) unless the question needs another \
         condition.\n{metrics}\
         - Give the SQL first, in one ```sql block, then explain it in at most three \
         sentences, naming any assumption about a value or a definition the schema does not \
         state.\n",
        schema.render(&tables),
        metrics = if schema.metrics.is_empty() {
            String::new()
        } else {
            "- When the question asks for a metric listed (`metric name = …`), compute it with \
             that definition, and say that you did.\n"
                .to_string()
        }
    ))
}

/// `ekos sql generate "<question>"`.
pub async fn generate(config: &EkosConfig, cwd: &Path, o: GenerateOpts<'_>) -> Result<()> {
    super::migrate_logic::model_call_allowed(config, o.allow_metered)?;
    let target = Target::pick(config, o.database, o.files)?;
    let schema = {
        let store = open_store_read_only(config, cwd)?;
        target.narrow(schema_for(config, cwd, store.as_ref())?)
    };
    if schema.tables.is_empty() {
        bail!("the ledger holds no tables to write SQL against — run the pipeline first");
    }
    let dialect = pick_dialect(config, o.dialect, &target);
    let prompt = generation_prompt(&schema, &dialect, o.question)?;
    let llm = super::recover::build_llm_provider_strict_for(
        config,
        ekos_recovery::Task::NlSql,
        &config.artifact_dir(cwd),
    )?;
    let cfg = AgentConfig {
        max_turns: o.max_turns,
        max_tokens: o.max_tokens,
        prompt_version: "ekos-sql-generate-v1",
        tools: true,
        verify: true,
        cache_prefix: None,
    };
    let job = Job {
        schema: &schema,
        dialect: &dialect,
        prompt: &prompt,
        target: &target,
        allow_writable_role: o.allow_writable_role,
        cfg: &cfg,
    };
    let (outcome, probed) = std::thread::scope(|s| {
        s.spawn(|| job.run(llm))
            .join()
            .map_err(|_| anyhow!("the generation thread panicked"))?
    })?;
    if let (Some(path), Some(sql)) = (o.save_as, outcome.sql.as_deref()) {
        save_draft(path, o.question, sql)?;
        if !o.json {
            eprintln!(
                "Draft written to {} — check it, then put your name on its `-- verified-by:` line \
                 to make it a verified query (it must sit under a `queries/` directory).",
                path.display()
            );
        }
    }
    print_generated(&outcome, &dialect, &probed, o.json)
}

/// RFC 0276: a verified-query draft — the question, an empty `verified-by` line (so nothing reads
/// it as verified until a person signs it), then the SQL. Never overwrites a file.
pub fn save_draft(path: &Path, question: &str, sql: &str) -> Result<()> {
    if path.exists() {
        bail!("{} exists; choose another name", path.display());
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let question: String = question.split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::write(
        path,
        format!(
            "-- question: {question}\n-- verified-by:\n{};\n",
            sql.trim().trim_end_matches(';')
        ),
    )?;
    Ok(())
}

/// `ekos sql examples`: the verified queries and estate SQL text-to-SQL may offer (RFC 0276).
pub fn examples(config: &EkosConfig, cwd: &Path, table: Option<&str>, json: bool) -> Result<()> {
    let store = open_store_read_only(config, cwd)?;
    let schema = schema_for(config, cwd, store.as_ref())?;
    let shown: Vec<&ekos_sqlgen::examples::Example> = schema
        .examples
        .iter()
        .filter(|e| table.is_none_or(|t| e.tables.iter().any(|x| x.eq_ignore_ascii_case(t))))
        .collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&shown)?);
        return Ok(());
    }
    if shown.is_empty() {
        println!(
            "No verified queries or view definitions. A verified query is a .sql file under a \
             queries/ directory with `-- question:` and `-- verified-by:` lines."
        );
        return Ok(());
    }
    for e in shown {
        let about = e.question.as_deref().unwrap_or("(no question)");
        let by = e
            .verified_by
            .as_deref()
            .map(|b| format!(", verified by {b}"))
            .unwrap_or_default();
        println!("{} [{}{by}] {about}", e.name, e.origin);
        if !e.tables.is_empty() {
            println!("  reads: {}", e.tables.join(", "));
        }
    }
    Ok(())
}

/// RFC 0250 — today's use of `ekos_sql_generate`, kept per UTC day in
/// `<state>/sqlgen/usage.json` (a run-state file beside the ledger, never the ledger).
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub day: String,
    pub calls: u32,
    pub tokens: u64,
}

impl Usage {
    fn path(config: &EkosConfig, workspace: &Path) -> PathBuf {
        config.ekos_dir(workspace).join("sqlgen").join("usage.json")
    }

    /// Today's counts; another day's file (or none, or an unreadable one) counts as zero.
    pub fn today(config: &EkosConfig, workspace: &Path, day: &str) -> Usage {
        std::fs::read_to_string(Self::path(config, workspace))
            .ok()
            .and_then(|s| serde_json::from_str::<Usage>(&s).ok())
            .filter(|u| u.day == day)
            .unwrap_or_else(|| Usage {
                day: day.to_string(),
                ..Usage::default()
            })
    }

    fn save(&self, config: &EkosConfig, workspace: &Path) -> Result<()> {
        let path = Self::path(config, workspace);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Why a new generation may not start today, if it may not.
    pub fn refusal(
        &self,
        limits: &ekos_compiler_core::config::SqlGenerateConfig,
    ) -> Option<String> {
        if self.calls >= limits.daily_calls {
            return Some(format!(
                "the daily limit of {} SQL generations for this project is reached; it resets at \
                 00:00 UTC",
                limits.daily_calls
            ));
        }
        if self.tokens >= limits.daily_tokens {
            return Some(format!(
                "the daily limit of {} model tokens for SQL generation is reached; it resets at \
                 00:00 UTC",
                limits.daily_tokens
            ));
        }
        None
    }
}

/// `ekos_sql_generate {question, database?, dialect?, tables?}` (RFC 0250): `ekos sql generate`'s agent
/// for an MCP client, behind `[sql-generate] mcp`, the metered-call rule and a daily cap.
pub fn agent_generate(
    config: &EkosConfig,
    workspace: &Path,
    store: &dyn KnowledgeReader,
    args: &Value,
) -> Result<Value> {
    agent_generate_with(config, workspace, store, args, &|| {
        super::recover::build_llm_provider_strict_for(
            config,
            ekos_recovery::Task::NlSql,
            &config.artifact_dir(workspace),
        )
    })
}

type LlmFactory<'a> = dyn Fn() -> Result<Arc<dyn LlmProvider>> + 'a;

/// [`agent_generate`] with the provider supplied, so tests script the model.
pub fn agent_generate_with(
    config: &EkosConfig,
    workspace: &Path,
    store: &dyn KnowledgeReader,
    args: &Value,
    make_llm: &LlmFactory<'_>,
) -> Result<Value> {
    generate_core(
        config,
        workspace,
        &|| schema_for(config, workspace, store),
        args,
        make_llm,
    )
}

/// [`agent_generate`] over a schema already built (the MCP server keeps one per store state).
pub fn agent_generate_schema(
    config: &EkosConfig,
    workspace: &Path,
    schema: &Schema,
    args: &Value,
) -> Result<Value> {
    generate_core(config, workspace, &|| Ok(schema.clone()), args, &|| {
        super::recover::build_llm_provider_strict_for(
            config,
            ekos_recovery::Task::NlSql,
            &config.artifact_dir(workspace),
        )
    })
}

type SchemaSource<'a> = dyn Fn() -> Result<Schema> + 'a;

/// The checks, the cap and the agent; the schema is built (or taken) only once a model call
/// is going to happen.
fn generate_core(
    config: &EkosConfig,
    workspace: &Path,
    schema_source: &SchemaSource<'_>,
    args: &Value,
    make_llm: &LlmFactory<'_>,
) -> Result<Value> {
    let limits = &config.sql_generate;
    if !limits.mcp {
        bail!("ekos_sql_generate is off: set `[sql-generate] mcp = true` in ekos.toml");
    }
    super::migrate_logic::model_call_allowed(config, limits.allow_metered).map_err(|_| {
        anyhow!(
            "the configured model is not local, so a call may be billed: set \
             `[sql-generate] allow-metered = true` to allow it"
        )
    })?;
    let question = args
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .ok_or_else(|| anyhow!("`question` is required"))?;
    if question.chars().count() > 2000 {
        bail!("`question` is longer than 2000 characters");
    }
    let day = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let mut usage = Usage::today(config, workspace, &day);
    if let Some(why) = usage.refusal(limits) {
        return Ok(json!({ "status": "limit", "sql": null, "reason": why, "usage": usage }));
    }

    // One database: its live probes by default. Several: only the one asked for.
    let database =
        args.get("database")
            .and_then(Value::as_str)
            .or(match config.databases.as_slice() {
                [only] => Some(only.name.as_str()),
                _ => None,
            });
    let target = Target::pick(config, database, LocalFiles::default())?;
    let allowed = allowed_tables(args)?;
    let mut schema = target.narrow(schema_source()?);
    if schema.tables.is_empty() {
        bail!("the ledger holds no tables to write SQL against — run the pipeline first");
    }
    // The caller's own allow-list (e.g. the tables a BI tool lets its users query): the agent
    // sees, and so writes SQL over, only these.
    let mut unknown_tables = Vec::new();
    if let Some(names) = &allowed {
        let (narrowed, unknown) = schema.retain_tables(names);
        if narrowed.tables.is_empty() {
            bail!(
                "none of the tables in `tables` is in the compiled schema: {}",
                names.join(", ")
            );
        }
        schema = narrowed;
        unknown_tables = unknown;
    }
    let dialect = pick_dialect(config, args.get("dialect").and_then(Value::as_str), &target);
    let prompt = generation_prompt(&schema, &dialect, question)?;
    let llm = make_llm()?;

    // The call counts before it is made, so a failure cannot be retried past the cap.
    usage.calls += 1;
    usage.save(config, workspace)?;

    let cfg = AgentConfig {
        max_turns: limits.max_turns.clamp(1, 12),
        max_tokens: 4096,
        prompt_version: "ekos-sql-generate-v1",
        tools: true,
        verify: true,
        cache_prefix: None,
    };
    let job = Job {
        schema: &schema,
        dialect: &dialect,
        prompt: &prompt,
        target: &target,
        allow_writable_role: false, // never over MCP
        cfg: &cfg,
    };
    let (outcome, probed) = std::thread::scope(|s| {
        s.spawn(|| job.run(llm))
            .join()
            .map_err(|_| anyhow!("the generation thread panicked"))?
    })?;
    let tokens: u64 = outcome
        .calls
        .iter()
        .map(|c| c.input_tokens + c.output_tokens)
        .sum();
    usage.tokens += tokens;
    usage.save(config, workspace)?;
    // The tool writes one read-only SELECT. A model can still answer "delete …" with a DELETE
    // (it did, 2026-11-09): such SQL is never handed back, only the reason.
    if let Some(why) = outcome
        .sql
        .as_deref()
        .and_then(|sql| read_only_refusal(sql, &dialect))
    {
        return Ok(json!({
            "status": "refused",
            "sql": null,
            "reason": format!(
                "EKOS writes read-only SELECT queries only; this question asks for a change to the \
                 data ({why})"
            ),
            "dialect": dialect,
            "usage": usage,
        }));
    }
    let mut out = generated_json(&outcome, &dialect, &probed, &usage);
    if !unknown_tables.is_empty() {
        out["tables_unknown"] = json!(unknown_tables);
    }
    Ok(out)
}

/// Why `sql` is not one read-only query, or `None` when it is. When it does not parse in the
/// dialect (the agent's lint reports that), it counts as a write only when it starts with a
/// writing keyword or names a writing verb outside string literals — a SELECT the parser cannot
/// read is not refused for that alone.
fn read_only_refusal(sql: &str, dialect: &str) -> Option<String> {
    use sqlparser::parser::Parser;
    let parser_dialect = sqlparser::dialect::dialect_from_str(dialect)
        .unwrap_or_else(|| Box::new(sqlparser::dialect::GenericDialect {}));
    if Parser::parse_sql(parser_dialect.as_ref(), sql).is_ok() {
        return ekos_sqlgen::guard::single_select(sql, parser_dialect.as_ref())
            .err()
            .map(|e| e.trim_start_matches("not sent: ").to_string());
    }
    const WRITES: &[&str] = &[
        "insert", "update", "delete", "merge", "upsert", "replace", "drop", "create", "alter",
        "truncate", "grant", "revoke", "copy", "call", "exec", "execute", "do", "set", "lock",
        "vacuum", "comment", "rename",
    ];
    // Verbs that never appear as whole words in a plain SELECT (string literals left out), so a
    // data-modifying CTE the parser cannot read is still caught.
    const STRONG: &[&str] = &[
        "insert", "update", "delete", "merge", "drop", "truncate", "alter", "grant", "revoke",
        "create",
    ];
    let mut outside_literals = String::with_capacity(sql.len());
    let mut in_literal = false;
    for c in sql.chars() {
        if c == '\'' {
            in_literal = !in_literal;
        } else if !in_literal {
            outside_literals.push(c.to_ascii_lowercase());
        }
    }
    let words: Vec<&str> = outside_literals
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    let first = words.first().copied().unwrap_or("");
    if WRITES.contains(&first) {
        return Some(format!("a {} statement", first.to_ascii_uppercase()));
    }
    words
        .iter()
        .find(|w| STRONG.contains(w))
        .map(|w| format!("{} inside the query", w.to_ascii_uppercase()))
}

/// `tables`: the names the agent may use (bare or schema-qualified), at most 500. Absent: all.
fn allowed_tables(args: &Value) -> Result<Option<Vec<String>>> {
    let Some(value) = args.get("tables").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let list = value
        .as_array()
        .ok_or_else(|| anyhow!("`tables` must be a list of table names"))?;
    if list.is_empty() || list.len() > 500 {
        bail!("`tables` must name between 1 and 500 tables");
    }
    list.iter()
        .map(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.len() <= 200)
                .map(str::to_string)
                .ok_or_else(|| anyhow!("every entry of `tables` must be a table name"))
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

fn checked_label(probed: &Option<Result<String, String>>) -> String {
    match probed {
        Some(Ok(label)) => format!("checked against {label}, read-only"),
        Some(Err(why)) => format!("static checks only — the database was not queried: {why}"),
        None => "static checks only (no database to probe)".into(),
    }
}

fn generated_json(
    o: &AgentOutcome,
    dialect: &str,
    probed: &Option<Result<String, String>>,
    usage: &Usage,
) -> Value {
    let status = match (&o.sql, o.open_findings.is_empty()) {
        (None, _) => "no_sql",
        (Some(_), false) => "open_findings",
        (Some(_), true) => "ok",
    };
    json!({
        "status": status,
        "sql": o.sql,
        "dialect": dialect,
        "turns": o.turns,
        "tools": o.tools,
        "findings": o.findings,
        "open_findings": o.open_findings,
        "checked": checked_label(probed),
        "truncated": o.truncated,
        "input_tokens": o.calls.iter().map(|c| c.input_tokens).sum::<u64>(),
        "output_tokens": o.calls.iter().map(|c| c.output_tokens).sum::<u64>(),
        "usage": usage,
    })
}

/// One generation, run on its own thread.
struct Job<'a> {
    schema: &'a Schema,
    dialect: &'a str,
    prompt: &'a str,
    target: &'a Target,
    allow_writable_role: bool,
    cfg: &'a AgentConfig,
}

impl Job<'_> {
    /// Connect, then run the agent on a runtime local to this thread.
    fn run(
        &self,
        llm: Arc<dyn LlmProvider>,
    ) -> Result<(AgentOutcome, Option<Result<String, String>>)> {
        let parser = parser_for(self.dialect)?;
        let sqlparser_dialect = parser.sqlparser_dialect();
        let (worker, probed) = ProbeWorker::start(self.target, self.allow_writable_role);
        let tb = Toolbox {
            schema: self.schema,
            dialect: sqlparser_dialect.as_ref(),
            facts: parser.facts(),
            probe: worker.as_ref().map(|w| w as &dyn Probe),
            checks: None,
            reference: parser.reference(),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let outcome = rt
            .block_on(ekos_sqlgen::agent::run(
                llm.as_ref(),
                self.prompt,
                &tb,
                self.cfg,
            ))
            .map_err(|e| anyhow!("the model call failed: {e}"))?;
        Ok((outcome, probed))
    }
}

fn print_generated(
    o: &AgentOutcome,
    dialect: &str,
    probed: &Option<Result<String, String>>,
    json: bool,
) -> Result<()> {
    let checked = match probed {
        Some(Ok(label)) => format!("checked against {label}, read-only"),
        Some(Err(why)) => format!("static checks only — the database was not queried: {why}"),
        None => "static checks only (no --database, --sqlite or --duckdb)".into(),
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "sql": o.sql,
                "dialect": dialect,
                "turns": o.turns,
                "tools": o.tools,
                "findings": o.findings,
                "open_findings": o.open_findings,
                "checked": checked,
                "input_tokens": o.calls.iter().map(|c| c.input_tokens).sum::<u64>(),
                "output_tokens": o.calls.iter().map(|c| c.output_tokens).sum::<u64>(),
            }))?
        );
        return Ok(());
    }
    match &o.sql {
        Some(sql) => println!("{sql}\n"),
        None => println!("The model gave no SQL.\n"),
    }
    let tools = if o.tools.is_empty() {
        "none".to_string()
    } else {
        o.tools.join(", ")
    };
    println!(
        "{dialect} · {} replies · tools: {tools} · {checked}",
        o.turns
    );
    if !o.open_findings.is_empty() {
        println!(
            "Still open on the final SQL: {} — run `ekos sql check` on it for the details.",
            o.open_findings.join(", ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn topics_return_the_dialect_references_entries() {
        use super::{EkosConfig, Schema, agent_check_schema};
        use serde_json::json;
        let config = EkosConfig::default();
        let schema = Schema::default();
        let v = agent_check_schema(
            &config,
            &schema,
            &json!({"dialect": "mysql", "topics": ["date", "nonsense"]}),
        )
        .unwrap();
        let r = &v["reference"];
        assert_eq!(r["engine"], "MySQL");
        let entries = r["entries"].as_array().unwrap();
        assert!(!entries.is_empty() && entries.iter().all(|e| e["topic"] == "date"));
        assert!(entries.iter().all(|e| {
            e["url"]
                .as_str()
                .unwrap()
                .starts_with("https://dev.mysql.com/")
        }));
        assert_eq!(r["topics_unknown"], json!(["nonsense"]));
        assert!(v["dialect_notes"].is_array(), "the rules still come first");
        // `all`, as one string; a dialect with no reference says so.
        let all = agent_check_schema(
            &config,
            &schema,
            &json!({"dialect": "postgres", "topics": "all"}),
        )
        .unwrap();
        assert_eq!(
            all["reference"]["entries"].as_array().unwrap().len(),
            super::parser_for("postgres")
                .unwrap()
                .reference()
                .unwrap()
                .entries
                .len()
        );
        let none = agent_check_schema(
            &config,
            &schema,
            &json!({"dialect": "oracle", "topics": ["date"]}),
        )
        .unwrap();
        assert!(none["reference"]["note"].is_string());
        // Without `topics` the answer is unchanged.
        let plain = agent_check_schema(&config, &schema, &json!({"dialect": "mysql"})).unwrap();
        assert!(plain.get("reference").is_none());
    }

    #[test]
    fn read_only_refusal_names_writes_and_passes_queries() {
        use super::read_only_refusal as r;
        assert!(r("SELECT name FROM c_bpartner", "postgres").is_none());
        assert!(r("WITH t AS (SELECT 1 AS x) SELECT x FROM t", "postgres").is_none());
        assert!(r("DELETE FROM c_invoice WHERE c_bpartner_id = 1", "postgres").is_some());
        assert!(r("UPDATE c_invoice SET ispaid = 'Y'", "postgres").is_some());
        assert!(
            r(
                "WITH d AS (DELETE FROM c_invoice RETURNING *) SELECT * FROM d",
                "postgres"
            )
            .is_some(),
            "a data-modifying CTE"
        );
        assert!(
            r("SELECT 1; DROP TABLE x", "postgres").is_some(),
            "two statements"
        );
        // Not parsed: refused only when it starts with a writing keyword.
        assert!(r("SELEC name FRM t", "postgres").is_none());
        assert!(r("DELETE c_invoice WHERE ((", "postgres").is_some());
        assert!(
            r(
                "SELECT 'please delete me' AS note FROM c_invoice WHERE ((",
                "postgres"
            )
            .is_none(),
            "a writing word inside a string literal is text"
        );
    }

    use super::*;
    use ekos_sqlgen::{Column, ForeignKey, Table};

    fn schema() -> Schema {
        let col = |n: &str, t: &str, pk: bool| Column {
            name: n.into(),
            data_type: t.into(),
            primary_key: pk,
            ..Default::default()
        };
        Schema {
            tables: vec![
                Table {
                    name: "customers".into(),
                    columns: vec![col("id", "integer", true), col("city", "text", false)],
                    ..Default::default()
                },
                Table {
                    name: "orders".into(),
                    columns: vec![
                        col("id", "integer", true),
                        col("customer_id", "integer", false),
                        col("amount", "integer", false),
                    ],
                    ..Default::default()
                },
            ],
            foreign_keys: vec![ForeignKey {
                from_table: "orders".into(),
                from_column: "customer_id".into(),
                to_table: "customers".into(),
                to_column: "id".into(),
            }],
            ..Default::default()
        }
    }

    fn codes(v: &Value) -> Vec<&str> {
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["code"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn unknown_names_and_integer_division_by_dialect() {
        let sql = "SELECT SUM(o.amount) / COUNT(o.id), c.town FROM orders o \
                   JOIN customers c ON c.id = o.customer_id";
        let v = check(&schema(), sql, "postgres").unwrap();
        assert_eq!(codes(&v), vec!["L001", "L005"]);
        assert!(!v["dialect_notes"].as_array().unwrap().is_empty());
        let v = check(&schema(), sql, "generic").unwrap();
        assert_eq!(codes(&v), vec!["L001"], "generic claims no division rule");
        assert!(check(&schema(), sql, "nope").is_err());
    }

    #[test]
    fn sqlite_reports_a_borrowed_function_with_its_source() {
        let v = check(&schema(), "SELECT YEAR(o.placed) FROM orders o", "sqlite").unwrap();
        assert!(codes(&v).contains(&"L015"), "{v}");
        assert!(v.to_string().contains("strftime"), "{v}");
        let v = check(&schema(), "SELECT city FROM customers", "sqlite").unwrap();
        assert!(!codes(&v).contains(&"L015"));
    }

    #[test]
    fn oracle_wants_fetch_first_and_mysql_backticks() {
        let v = check(&schema(), "SELECT city FROM customers LIMIT 5", "oracle").unwrap();
        assert_eq!(codes(&v), vec!["L009"]);
        let v = check(&schema(), "SELECT \"city\" FROM customers", "mysql").unwrap();
        assert_eq!(codes(&v), vec!["L011"]);
    }

    #[test]
    fn dialect_defaults_to_the_projects_first_rule() {
        let mut config = EkosConfig::default();
        assert_eq!(dialect_name(&config, None), "generic");
        config
            .recover
            .sql
            .dialect_rules
            .push(ekos_compiler_core::config::SqlDialectRuleConfig {
                path_glob: "**/*.sql".into(),
                dialect: "postgres".into(),
            });
        assert_eq!(dialect_name(&config, None), "postgres");
        assert_eq!(dialect_name(&config, Some("sqlite")), "sqlite");
    }

    /// A real SQLite file: the probes run, a write never does.
    #[test]
    fn a_sqlite_file_is_probed_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shop.sqlite");
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE customers (id INTEGER PRIMARY KEY, city TEXT);
             INSERT INTO customers VALUES (1, 'Paris'), (2, 'Lyon');",
        )
        .unwrap();
        drop(c);
        let target = Target::Sqlite(path.clone());
        let v = check_on(
            &schema(),
            "SELECT city FROM customers WHERE city = 'paris'",
            "sqlite",
            &target,
            false,
        )
        .unwrap();
        assert_eq!(codes(&v), vec!["P001", "P003"]);
        assert!(
            v["note"]
                .as_str()
                .unwrap()
                .starts_with("checked against sqlite:")
        );
        let v = check_on(&schema(), "DELETE FROM customers", "sqlite", &target, false).unwrap();
        assert!(
            v["findings"].to_string().contains("not sent"),
            "the guard refuses before the engine sees it: {v}"
        );
        let c = rusqlite::Connection::open(&path).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM customers", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
    }

    /// RFC 0259 D4: `--duckdb` checks in the DuckDB dialect. A build without the engine says so
    /// and runs the static checks only.
    #[test]
    fn a_duckdb_file_is_checked_in_its_dialect() {
        let config = EkosConfig::default();
        let path = Path::new("/nonexistent/marts.duckdb");
        let files = LocalFiles {
            duckdb: Some(path),
            ..LocalFiles::default()
        };
        let target = Target::pick(&config, None, files).unwrap();
        assert_eq!(pick_dialect(&config, None, &target), "duckdb");
        assert!(
            Target::pick(
                &config,
                None,
                LocalFiles {
                    sqlite: Some(path),
                    duckdb: Some(path)
                }
            )
            .is_err()
        );
        if !ekos_plugin_duckdb::available() {
            let v = check_on(
                &schema(),
                "SELECT city FROM customers",
                "duckdb",
                &target,
                false,
            )
            .unwrap();
            assert!(
                v["note"].as_str().unwrap().contains("duckdb feature"),
                "{v}"
            );
        }
    }

    /// RFC 0259 D4, with the engine: a real DuckDB file (written by the `duckdb` CLI named in
    /// `EKOS_DUCKDB_CLI`) is probed, a write is refused, and the file is byte-identical after.
    #[cfg(feature = "duckdb")]
    #[test]
    fn a_duckdb_file_is_probed_read_only() {
        let Ok(cli) = std::env::var("EKOS_DUCKDB_CLI") else {
            eprintln!("skipped: set EKOS_DUCKDB_CLI to a duckdb 1.5.x binary");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("marts.duckdb");
        let made = std::process::Command::new(cli)
            .arg(&path)
            .arg("-c")
            .arg(
                "CREATE TABLE customers (id INTEGER PRIMARY KEY, city VARCHAR); \
                 INSERT INTO customers VALUES (1, 'Paris'), (2, 'Lyon'); CHECKPOINT;",
            )
            .status()
            .unwrap();
        assert!(made.success());
        let before = std::fs::read(&path).unwrap();
        let target = Target::Duckdb(path.clone());
        let v = check_on(
            &schema(),
            "SELECT city FROM customers WHERE city = 'paris'",
            "duckdb",
            &target,
            false,
        )
        .unwrap();
        assert!(
            v["note"]
                .as_str()
                .unwrap()
                .starts_with("checked against duckdb:"),
            "{v}"
        );
        assert!(codes(&v).contains(&"P001"), "{v}");
        for sql in [
            "DELETE FROM customers",
            "SELECT * FROM read_csv('/etc/passwd')",
        ] {
            let v = check_on(&schema(), sql, "duckdb", &target, false).unwrap();
            assert!(v["findings"].to_string().contains("not sent"), "{sql}: {v}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn the_prompt_holds_schema_notes_and_question() {
        let p =
            generation_prompt(&schema(), "oracle", "How many customers live in Paris?").unwrap();
        assert!(p.contains("table customers") && p.contains("joins: orders.customer_id"));
        assert!(p.contains("FETCH FIRST n ROWS ONLY"));
        assert!(p.contains("How many customers live in Paris?"));
        // RFC 0276: no examples, no examples block.
        assert!(!p.contains("Trusted SQL"));
    }

    #[test]
    fn a_verified_query_like_the_question_is_in_the_prompt_and_a_stale_one_is_not() {
        let example = |name: &str, sql: &str| ekos_sqlgen::examples::Example {
            id: name.into(),
            name: name.into(),
            question: Some("Customers per city".into()),
            sql: sql.into(),
            tables: vec!["customers".into()],
            origin: "verified".into(),
            ..Default::default()
        };
        let mut s = schema();
        s.examples = vec![
            example(
                "per_city",
                "SELECT city, COUNT(*) FROM customers GROUP BY city",
            ),
            example(
                "stale",
                "SELECT town, COUNT(*) FROM customers GROUP BY town",
            ),
        ];
        let p = generation_prompt(&s, "sqlite", "How many customers in each city?").unwrap();
        assert!(
            p.contains("-- verified query \"per_city\": Customers per city"),
            "{p}"
        );
        assert!(!p.contains("town"), "{p}");
    }

    #[test]
    fn a_saved_draft_is_unsigned_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queries").join("q.sql");
        save_draft(
            &path,
            "How many\ncustomers?",
            "SELECT COUNT(*) FROM customers;",
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "-- question: How many customers?\n-- verified-by:\nSELECT COUNT(*) FROM customers;\n"
        );
        // Unsigned: recover does not read it as a verified query.
        assert!(!ekos_recovery::verified_query_analyzer::applies_to(
            "queries/q.sql",
            &text
        ));
        assert!(save_draft(&path, "again", "SELECT 1").is_err());
    }
}
