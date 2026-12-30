use crate::extension::Extensions;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use std::ffi::OsString;
use std::path::PathBuf;

/// The whole command tree, for `ekos commands --json` (RFC 0186).
pub fn cli_command() -> clap::Command {
    Cli::command()
}

#[derive(Parser)]
#[command(
    name = "ekos",
    about = "Enterprise Knowledge Operating System",
    version,
    propagate_version = true
)]
struct Cli {
    /// Path to ekos.toml (default: ./ekos.toml)
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,

    /// The EKOS home holding projects and their compiled data (default: $EKOS_HOME, then
    /// ~/.ekos) — RFC 0178
    #[arg(long, global = true, value_name = "DIR")]
    home: Option<PathBuf>,

    /// Run against a project in the EKOS home instead of the current directory: its config,
    /// its sources, its own ledger (also $EKOS_PROJECT) — RFC 0178
    #[arg(long, global = true, value_name = "NAME")]
    project: Option<String>,

    /// The tenant the project belongs to (default: `default`; also $EKOS_TENANT)
    #[arg(long, global = true, value_name = "NAME")]
    tenant: Option<String>,

    /// Show only what this read scope allows: a JSON file of allow / deny rules by source, path
    /// or object (also $EKOS_READ_SCOPE). For `mcp serve`, `ekl` and `query` — RFC 0181
    #[arg(long, global = true, value_name = "FILE")]
    read_scope: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,

    /// The command's path (`review approve`, `lakehouse marts build`), for its catalogue class
    /// (RFC 0218). Filled by `parse_cli`.
    #[arg(skip)]
    command_path: Vec<String>,
}

#[derive(Subcommand)]
enum Commands {
    /// RFC 0191: a command an extension added. Never produced by the derive; `parse_cli` builds
    /// it from the matches.
    #[command(skip)]
    Extension {
        name: String,
        matches: clap::ArgMatches,
    },
    /// Initialize .ekos/ workspace directory
    Init {
        /// Scan the workspace and write an ekos.toml that reflects what is actually in it —
        /// SQL dialect, exclusions for third-party/generated directories, detected inputs
        /// (RFC 0152)
        #[arg(long)]
        detect: bool,
        /// Print the config that would be written and write nothing
        #[arg(long)]
        dry_run: bool,
        /// Overwrite an existing ekos.toml
        #[arg(long)]
        force: bool,
    },
    /// Projects in the EKOS home: config and compiled data kept outside the sources (RFC 0178)
    Project {
        #[command(subcommand)]
        subcommand: ProjectCommands,
    },
    /// The EKOS home as a whole: back it up, restore it (RFC 0183)
    Home {
        #[command(subcommand)]
        subcommand: HomeCommands,
    },
    /// Install or reconfigure EKOS: where it goes, the web console, agents, start at login
    /// (RFC 0185). Opens a wizard in the browser, or applies `--answers` without one
    Setup {
        /// Apply these answers (TOML) instead of opening the wizard
        #[arg(long, value_name = "FILE")]
        answers: Option<PathBuf>,
        /// With --answers: print what would be done, do nothing
        #[arg(long)]
        dry_run: bool,
        /// Print the wizard's address instead of opening a browser
        #[arg(long)]
        no_browser: bool,
        /// Port for the wizard (default: any free one)
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
    /// Remove what `ekos setup` installed. The home (projects, the console's database) stays
    /// unless --purge
    Uninstall {
        /// Also delete the EKOS home: every project and its compiled knowledge
        #[arg(long, conflicts_with = "ui")]
        purge: bool,
        /// Confirm --purge
        #[arg(long, conflicts_with = "ui")]
        yes: bool,
        /// Show what will be removed on a page in the browser and confirm there (RFC 0188)
        #[arg(long)]
        ui: bool,
        /// With --ui: print the page's address instead of opening a browser
        #[arg(long, requires = "ui")]
        no_browser: bool,
        /// With --ui: port for the page (default: any free one)
        #[arg(long, default_value_t = 0, requires = "ui")]
        port: u16,
        /// With --ui: serve the page from a new background process, print its address and
        /// return (what the web console uses)
        #[arg(long, requires = "ui")]
        detach: bool,
    },
    /// Every command, its arguments and what kind of command it is, as JSON: what the web
    /// console builds its run forms from (RFC 0186)
    #[command(name = "commands")]
    Catalogue {
        /// Print JSON (the only format)
        #[arg(long)]
        json: bool,
    },
    /// Every extension's console pages as JSON, checked against the command catalogue: what the
    /// web console draws extension tabs from (RFC 0198)
    Extensions {
        /// Accepted for symmetry with other commands; the output is always JSON
        #[arg(long)]
        json: bool,
    },
    /// The web console of this home: start, stop, open it (RFC 0185)
    Console {
        #[command(subcommand)]
        subcommand: ConsoleCommands,
    },
    /// EKOS Studio: the set of components this home follows, its modules and their health (RFC 0320)
    Studio {
        #[command(subcommand)]
        subcommand: StudioCommands,
    },
    /// The named inputs of a project: repositories and directories compiled into one ledger
    /// (RFC 0178)
    Source {
        #[command(subcommand)]
        subcommand: SourceCommands,
    },
    /// Live databases whose catalog `ekos build` reads: add, list, test, remove (RFC 0211/0223)
    Database {
        #[command(subcommand)]
        subcommand: DatabaseCommands,
    },
    /// One aggregates-only probe of a live table, from a closed set of templates (RFC 0254)
    Probe {
        /// The probe as JSON: {"database","table","template", …} — templates distribution,
        /// cooccurrence, null_by, orphans, over_time, count; `where` is [{column, op, value}]
        #[arg(long)]
        spec: String,
        /// Who is asking (audited with the template, never with results)
        #[arg(long = "as", default_value = "cli")]
        by: String,
    },
    /// What the live data says about the code: value usage, dead codes, grain (RFC 0252)
    Profile {
        #[command(subcommand)]
        subcommand: ProfileCommands,
    },
    /// What people send: files and links, compiled as the source `inbox` once accepted (RFC 0253)
    Inbox {
        #[command(subcommand)]
        subcommand: InboxCommands,
    },
    /// What people told EKOS, recorded with who, where and when (RFC 0253)
    Testimony {
        #[command(subcommand)]
        subcommand: TestimonyCommands,
    },
    /// What nobody can explain yet, as questions for the people who may know (RFC 0254)
    Questions {
        #[command(subcommand)]
        subcommand: QuestionsCommands,
    },
    /// References the data shows, beside the ones code joins: discover, list (RFC 0252)
    Relationships {
        #[command(subcommand)]
        subcommand: RelationshipsCommands,
    },
    /// Who reads and writes each table, declared and observed: matrix, findings (RFC 0256)
    Interaction {
        #[command(subcommand)]
        subcommand: InteractionCommands,
    },
    /// Run observation passes and write knowledge to the ledger
    Build {
        /// Re-observe one named source only; the others keep what the last build recorded
        #[arg(long, value_name = "NAME")]
        source: Option<String>,
    },
    /// Run knowledge-recovery compiler passes (SQL + Git analysis)
    Recover {
        /// Run DAG-independent passes concurrently instead of sequentially
        #[arg(long)]
        parallel: bool,
    },
    /// Resolve synonymous concepts across sources into canonical identities
    Resolve {
        /// Print conflicts as diagnostics but don't fail the pipeline on them
        #[arg(long)]
        force: bool,
    },
    /// Run the semantic compiler: KIR → Canonical Knowledge Model
    Compile,
    /// Commit the CKM to the append-only knowledge ledger
    Commit {
        /// Skip the LLM-spend confirmation prompt (RFC 0088's `[llm-description]`, only relevant
        /// when that's enabled in `ekos.toml`) and proceed automatically.
        #[arg(long)]
        yes: bool,
    },
    /// Ledger management subcommands
    Ledger {
        #[command(subcommand)]
        subcommand: LedgerCommands,
    },
    /// Clear the artifact cache (.ekos/artifacts/)
    Clean,
    /// Report which input kinds compiled into objects — and which silently produced nothing
    /// (RFC 0152)
    Coverage {
        /// Emit one machine-readable JSON object instead of the text table
        #[arg(long)]
        json: bool,
        /// Exit non-zero when any input kind produced zero objects
        #[arg(long)]
        strict: bool,
        /// Include kinds with no inputs in this workspace
        #[arg(long)]
        all: bool,
        /// Instead: how much of the observed source can be read back through the ledger (RFC 0329).
        /// Reads every observed file
        #[arg(long, conflicts_with_all = ["strict", "all"])]
        loss: bool,
        /// With --loss: exit non-zero when anything observed can no longer be read back
        #[arg(long, requires = "loss")]
        fail_on_loss: bool,
    },
    /// LLM routes per task, recorded usage and cost, and which models a key reaches (RFC 0197)
    Llm {
        #[command(subcommand)]
        subcommand: LlmCommands,
    },
    /// Integrity checks over the compiled ledger (RFC 0233)
    Check {
        #[command(subcommand)]
        subcommand: CheckCommands,
    },
    /// Checks for SQL written against the compiled schema (RFC 0242)
    Sql {
        #[command(subcommand)]
        subcommand: SqlCommands,
    },
    /// The governance catalog's assets (RFC 0315): search them, read one asset's page
    Govern {
        #[command(subcommand)]
        subcommand: GovernCommands,
    },
    /// Talend projects in the ledger (RFC 0262–0265)
    Talend {
        #[command(subcommand)]
        subcommand: TalendCommands,
    },
    /// Which source files changed since the ledger was committed, and which compiled objects
    /// cite them (RFC 0171)
    Freshness {
        /// Emit one machine-readable JSON object instead of the text report
        #[arg(long)]
        json: bool,
        /// Paths listed per category (changed / added / removed)
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Check the environment and configuration
    Doctor {
        /// Emit one machine-readable JSON object instead of the text checklist (RFC 0129 R5)
        #[arg(long)]
        json: bool,
    },
    /// Inspect `ekos.toml` — validate it, or preview what `ekos build` would observe (RFC 0130)
    Config {
        #[command(subcommand)]
        subcommand: ConfigCommands,
    },
    /// Show ledger entry count and object count (top-level alias for `ekos ledger status`)
    Status {
        /// Also report per-component storage sizes (RFC 0015)
        #[arg(long)]
        storage: bool,
        /// Emit a single machine-readable JSON object instead of the text report (RFC 0127 R2)
        #[arg(long)]
        json: bool,
    },
    /// Query the knowledge ledger
    Query {
        #[command(subcommand)]
        subcommand: QueryCommands,
    },
    /// Ask a natural-language question, answered from grounded, evidenced knowledge
    Ask {
        question: String,
        #[arg(long)]
        json: bool,
        /// Print the answer as it's generated instead of waiting for the full
        /// response (RFC 0098). Not compatible with --json, which needs the
        /// complete structured result.
        #[arg(long)]
        stream: bool,
        /// Continue a named multi-turn conversation (RFC 0099) — prior
        /// question/answer pairs from `.ekos/ask-sessions/<name>.json` are
        /// sent as real conversation history, and this turn is appended
        /// back to it. Letters, digits, '_', and '-' only.
        #[arg(long)]
        session: Option<String>,
        /// Use the pre-RFC-0123 retrieval path (BM25 → whole-object JSON → LLM)
        /// instead of the REASON planner + typed evidence set. Implied by
        /// --stream.
        #[arg(long)]
        classic: bool,
        /// Print the compiled query plan and the typed evidence set alongside
        /// the answer (RFC 0124). Not compatible with --classic.
        #[arg(long)]
        explain: bool,
    },
    /// Live NL-to-SQL query engine over a compiled ClickHouse schema (RFC 0056)
    #[command(name = "clickhouse")]
    ClickHouse {
        #[command(subcommand)]
        subcommand: ClickHouseCommands,
    },
    /// Run an Enterprise Knowledge Language query against the ledger
    Ekl {
        query: String,
        #[arg(long)]
        json: bool,
    },
    /// A SPARQL 1.1 query over the ledger (RFC 0270): the data `ekos export rdf` writes, loaded
    /// in memory and answered by Oxigraph's engine. Read-only; a plain pattern matches accepted
    /// facts, evidence and claims are reached with `GRAPH`
    Sparql {
        /// The query, or `-` to read it from stdin. The prefixes `ekos:`, `ekosr:`, `ekosp:`,
        /// `ekosc:`, `rdf:`, `rdfs:`, `xsd:` and `prov:` need no PREFIX line
        query: Option<String>,
        /// Read the query from this file
        #[arg(long, value_name = "FILE")]
        file: Option<PathBuf>,
        /// table (default), json, csv, tsv or xml for SELECT / ASK; turtle or ntriples for
        /// CONSTRUCT / DESCRIBE. Taken from the extension of --out when not given
        #[arg(long, value_name = "FORMAT")]
        format: Option<String>,
        /// Write the answer here instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
        /// Query the ledger as it stood at this RFC 3339 instant. Default: now
        #[arg(long = "as-of", value_name = "RFC3339")]
        as_of: Option<String>,
        /// The optional graphs to load, comma-separated: `provenance`, `claims`, or `none`.
        /// Default: `[rdf] include`, else `provenance`
        #[arg(long, value_delimiter = ',', value_name = "GRAPHS")]
        include: Option<Vec<String>>,
        /// Name things under this IRI instead of `urn:uuid:<id>`. Default: `[rdf] base-iri`
        #[arg(long = "base-iri", value_name = "IRI")]
        base_iri: Option<String>,
        /// Stop the query after this many seconds; 0 for no limit
        #[arg(long, value_name = "SECONDS", default_value_t = 60)]
        timeout: u64,
        /// Keep at most this many rows. Default: all
        #[arg(long = "max-rows", value_name = "N")]
        max_rows: Option<usize>,
    },
    /// Show what changed in the ledger between two points in time
    Diff {
        #[arg(long)]
        from: DateTime<Utc>,
        #[arg(long)]
        to: DateTime<Utc>,
    },
    /// Business-semantics hypotheses recovered from code traces (RFC 0170)
    Semantics {
        #[command(subcommand)]
        subcommand: SemanticsCommands,
    },
    /// Where sources disagree about one fact — both claims kept, for a person to decide (RFC 0172)
    Conflicts {
        #[command(subcommand)]
        subcommand: ConflictsCommands,
    },
    /// A recovered transformation as a chain of steps (RFC 0257)
    Transformation {
        #[command(subcommand)]
        subcommand: TransformationCommands,
    },
    /// Comments, instructions and synonyms on any entity; stale when the entity changes (RFC 0247)
    Annotate {
        #[command(subcommand)]
        subcommand: AnnotateCommands,
    },
    /// The source-model review: scope, PII, conflicts, identity, write behaviour, glossary (RFC 0213)
    Review {
        #[command(subcommand)]
        subcommand: ReviewCommands,
    },
    /// Sign a review subject off on the digest you were shown; stale when a signed fact changes (RFC 0213)
    Signoff {
        #[command(subcommand)]
        subcommand: SignoffCommands,
    },
    /// The seven-step operator workflow: where the project is and what is signed off (RFC 0213)
    Workflow {
        #[command(subcommand)]
        subcommand: WorkflowCommands,
    },
    /// Export compiled knowledge to other formats (RFC 0170: LinkML)
    Export {
        #[command(subcommand)]
        subcommand: ExportCommands,
    },
    /// Import an expert's edits back as review decisions (RFC 0170: LinkML round trip)
    Import {
        #[command(subcommand)]
        subcommand: ImportCommands,
    },
    /// Cross-system identity resolution subcommands (RFC 0029)
    Identity {
        #[command(subcommand)]
        subcommand: IdentityCommands,
    },
    /// DAO treasury compliance: match on-chain payments to governance approvals (RFC 0032)
    Treasury {
        #[command(subcommand)]
        subcommand: TreasuryCommands,
    },
    /// Manage ledger branches
    Branch {
        #[command(subcommand)]
        subcommand: BranchCommands,
    },
    /// Model Context Protocol server (RFC 0013)
    Mcp {
        #[command(subcommand)]
        subcommand: McpCommands,
    },
    /// Artifact store management (RFC 0015)
    Artifact {
        #[command(subcommand)]
        subcommand: ArtifactCommands,
    },
    /// Distributed-mode metadata coordinator (RFC 0113 B3)
    Coordinator {
        #[command(subcommand)]
        subcommand: CoordinatorCommands,
    },
    /// Distributed-mode compile worker — Service A (RFC 0113 B3)
    CompileWorker {
        #[command(subcommand)]
        subcommand: CompileWorkerCommands,
    },
    /// Distributed-mode query worker — Service B (RFC 0113 B4)
    QueryWorker {
        #[command(subcommand)]
        subcommand: QueryWorkerCommands,
    },
    /// Marketing agent: devlog -> tweet draft -> approval -> X publish (RFC 0030)
    Marketing {
        #[command(subcommand)]
        subcommand: MarketingCommands,
    },
    /// Generated documentation from the compiled ledger (RFC 0035)
    Docs {
        #[command(subcommand)]
        subcommand: DocsCommands,
    },
    /// Bulk graph extraction from the compiled ledger (RFC 0127)
    Graph {
        #[command(subcommand)]
        subcommand: GraphCommands,
    },
    /// Pentaho -> dbt model export from the compiled Transformation IR (RFC 0036)
    Dbt {
        #[command(subcommand)]
        subcommand: DbtCommands,
    },
    /// Architecture Knowledge Model reasoning + investigation loop (RFC 0065/0066)
    Architecture {
        #[command(subcommand)]
        subcommand: ArchitectureCommands,
    },
    /// Load and run a World Engine scenario (RFC 0051)
    Simulate {
        /// Path to the scenario YAML file
        scenario: PathBuf,
        /// Override the scenario's own simulation.rounds
        #[arg(long)]
        rounds: Option<u32>,
        /// Write to this ledger instead of the default scenario-scoped one
        /// at .ekos/simulations/<scenario-id>/ledger.db — WARNING: passing
        /// the real workspace ledger here permanently commingles fictional
        /// simulation entities with real compiled knowledge (no delete/
        /// tombstone mechanism exists anywhere in this codebase, RFC 0043).
        #[arg(long)]
        ledger: Option<PathBuf>,
        /// Override the scenario's own simulation.seed (RFC 0052) — governs
        /// reproducible priority tie-breaking and resource-contention
        /// ordering, never what an agent decides to do.
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Read back a previously recorded simulation (RFC 0054) — read-only,
    /// does not run any new rounds
    Replay {
        /// Path to the scenario YAML file (used only to resolve the
        /// scenario-scoped ledger path and names, never re-run)
        scenario: PathBuf,
        /// Show only this round instead of every recorded round
        #[arg(long)]
        round: Option<u32>,
        /// Read from this ledger instead of the default scenario-scoped one
        #[arg(long)]
        ledger: Option<PathBuf>,
    },
    /// End-to-end agent/answer evaluation harness (RFC 0138)
    Eval {
        #[command(subcommand)]
        subcommand: EvalCommands,
    },
    /// Evidence-backed migration to an analytical target (RFC 0154) — needs `[migrate] enabled = true`
    Migrate {
        #[command(subcommand)]
        subcommand: MigrateCommands,
    },
    /// Agent session memory inbox (RFC 0151) — needs `[session-memory] enabled = true`
    Session {
        #[command(subcommand)]
        subcommand: SessionCommands,
    },
}

#[derive(Subcommand)]
enum MigrateCommands {
    /// Create a migration project and its connection references (no credentials are ever stored)
    Init {
        /// Project name
        #[arg(long)]
        name: String,
        /// Source, as `postgres://<alias>/<database>` — a DSN carrying a password is refused
        #[arg(long)]
        source: String,
        /// Target, as `clickhouse://<alias>/<database>` or `delta://<alias>/<catalog>`
        #[arg(long)]
        target: String,
        /// Name of the environment variable holding the source password
        #[arg(long)]
        source_secret_env: Option<String>,
        /// Name of the environment variable holding the target password
        #[arg(long)]
        target_secret_env: Option<String>,
    },
    /// Read the live catalog, create a unit per table, and record live-vs-repo drift
    Discover {
        #[arg(long)]
        project: Option<String>,
        /// Restrict to these schemas (default: every non-system schema)
        #[arg(long = "schema")]
        schemas: Vec<String>,
    },
    /// Profile discovered units (p0: catalog only, p1: bounded sample, p2: exact, budgeted)
    Profile {
        #[arg(long)]
        project: Option<String>,
        #[arg(long, default_value = "p1")]
        tier: String,
        /// One unit only (default: all)
        #[arg(long)]
        unit: Option<String>,
    },
    /// Run the data-quality and target-compatibility rules against the live source
    Assess {
        #[arg(long)]
        project: Option<String>,
        /// One unit only (default: all)
        #[arg(long)]
        unit: Option<String>,
        /// Skip the affected-row measurements (rules only, no scans)
        #[arg(long)]
        no_measure: bool,
    },
    /// Choose target types and a table design for each unit, and emit DDL
    Map {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        unit: Option<String>,
        /// Write the generated DDL to this path
        #[arg(long)]
        emit: Option<std::path::PathBuf>,
    },
    /// Create the target table and copy the data, chunk by chunk
    Load {
        #[arg(long)]
        project: Option<String>,
        /// The unit to load
        #[arg(long)]
        unit: String,
        #[arg(long, default_value = "sandbox")]
        env: String,
        /// Key-range width per chunk
        #[arg(long, default_value_t = 100_000)]
        chunk_rows: i64,
        /// Gate every statement and print it, executing nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Run the RFC 0156 validation tiers over a loaded unit
    Validate {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        unit: String,
        /// v1 | v2 | v3
        #[arg(long, default_value = "v3")]
        tier: String,
    },
    /// List approval requests, or raise one for a unit
    Review {
        #[arg(long)]
        project: Option<String>,
        /// Raise a request for this unit (omit to list)
        #[arg(long)]
        unit: Option<String>,
        #[arg(long, default_value = "staging")]
        env: String,
    },
    /// Approve a request (human-only; there is deliberately no MCP equivalent)
    Approve {
        request: String,
        #[arg(long)]
        project: Option<String>,
        /// Who is approving; pass twice for an R4 action
        #[arg(long = "as")]
        subjects: Vec<String>,
        /// The object name, typed exactly, for an R4 action
        #[arg(long)]
        confirm: Option<String>,
        /// Record that the evidence was rendered and reviewed (required at R3+)
        #[arg(long)]
        show_evidence: bool,
    },
    /// Reject a request
    Reject {
        request: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long = "as")]
        subjects: Vec<String>,
        #[arg(long)]
        reason: String,
    },
    /// Compile the migration report from ledger facts
    Report {
        #[arg(long)]
        project: Option<String>,
        /// Groundedness the report must reach to be signable
        #[arg(long, default_value_t = 0.95)]
        threshold: f64,
        /// Write to this path instead of stdout
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// RFC 0164: lower every recovered view to the target, propose a redesign per trigger, and
    /// say which routines may be reconstructed. Reads the ledger and source files only
    Lower {
        /// Target database the migrated tables live in; replaces a source schema qualifier
        #[arg(long)]
        database: Option<String>,
        /// Print the lowered statement under each view
        #[arg(long)]
        sql: bool,
        /// Save each lowering and trigger proposal as a `MigrationProposal`, status `proposed`
        #[arg(long)]
        record: bool,
        #[arg(long)]
        json: bool,
    },
    /// RFC 0164 V5: run each lowered view against its source on two sandbox engines, over a
    /// fixture built from the view's own comparisons. Both connections must be `sandbox = true`
    V5 {
        /// PostgreSQL sandbox, as `postgres://<alias>/<database>`
        #[arg(long)]
        source_sandbox: String,
        /// ClickHouse sandbox, as `clickhouse://<alias>/<database>`
        #[arg(long)]
        target_sandbox: String,
        /// Save each proposal together with its V5 result
        #[arg(long)]
        record: bool,
        #[arg(long)]
        json: bool,
    },
    /// RFC 0164: ask the configured model for a ClickHouse implementation of one PL/pgSQL
    /// routine. Refused before any call unless every statement was recovered; the answer is kept
    /// only if it states nothing the routine does not
    Reconstruct {
        /// The routine: a name, or `<path>:<name>` when several share one
        #[arg(long)]
        source: String,
        /// Allow a model that is not local (and so may be billed) for this run
        #[arg(long)]
        allow_metered: bool,
        /// Save a surviving candidate as a `MigrationProposal` (author `llm`, status `proposed`)
        #[arg(long)]
        record: bool,
        #[arg(long)]
        json: bool,
    },
    /// RFC 0164: check that a candidate target statement states nothing its source does not
    CheckCandidate {
        /// The View or Procedure it replaces: a name, or `<path>:<name>` when several share one
        #[arg(long)]
        source: String,
        /// File holding the candidate ClickHouse statement
        #[arg(long)]
        candidate: std::path::PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Units by state, and what is blocking
    Status {
        /// Project name (default: `[migrate] project` from ekos.toml)
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
enum SessionCommands {
    /// Record a note in the redacted, capped session inbox (never touches the ledger)
    Note {
        /// The note text
        text: String,
        /// finding | decision | dead_end | constraint | todo
        #[arg(long, default_value = "finding")]
        kind: String,
        /// Why — the reasoning behind a decision or dead end
        #[arg(long)]
        rationale: Option<String>,
        /// A real object/path this note is about (repeatable); resolved later, never trusted here
        #[arg(long = "anchor")]
        anchors: Vec<String>,
        /// Session id (default: one per calendar day)
        #[arg(long)]
        session: Option<String>,
    },
    /// Show note counts, dropped notes and how many are pending commit
    Status {
        /// Only this session (default: all)
        #[arg(long)]
        session: Option<String>,
    },
    /// Turn pending inbox notes into unconfirmed, anchored ledger claims (observe → map → commit)
    Commit {
        #[arg(long)]
        session: Option<String>,
    },
    /// Search notes from earlier sessions (explicit refusal when nothing is relevant)
    Recall {
        query: String,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Print a token-budgeted session brief
    Brief {
        /// Object names / paths you are about to work on (repeatable)
        #[arg(long = "scope")]
        scope: Vec<String>,
        /// Derive scope from `git diff --name-only HEAD`
        #[arg(long)]
        scope_from_git: bool,
        #[arg(long, default_value_t = 800)]
        budget: usize,
        /// text | claude-hook (SessionStart hook JSON)
        #[arg(long, default_value = "text")]
        format: String,
    },
    /// Human-only: confirm, reject or supersede a session claim (no MCP equivalent, by design)
    Review {
        claim_id: String,
        /// confirm | reject | supersede
        decision: String,
        /// For `supersede`: the id of the claim that replaces this one
        #[arg(long)]
        by: Option<String>,
    },
    /// Delete inbox files and captured slices; ledger claims already committed are NOT undone
    Purge {
        #[arg(long)]
        session: Option<String>,
        /// Also delete every session whose inbox is older than this many days
        #[arg(long)]
        older_than_days: Option<u64>,
    },
    /// Redact a transcript and store it as content-addressed slices (outside the ledger)
    Capture {
        #[arg(long)]
        session: String,
        /// Transcript file (default: stdin)
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Opt-in LLM extraction of claim proposals from captured slices (needs `[session-memory] extraction = true`)
    Extract {
        #[arg(long)]
        session: String,
    },
    /// Run the deterministic session-continuity proxy eval and print the report
    Eval {
        #[arg(long, default_value_t = 5)]
        runs: usize,
    },
    /// Measure how often anchor fingerprints flip vs raw property changes on this ledger
    FingerprintNoise,
}

#[derive(Subcommand)]
enum EvalCommands {
    /// Run a scenario dataset against a real, already-built workspace and print the report
    Run {
        /// Named dataset from evals/datasets/manifest.yaml, or a bare category file stem
        /// (e.g. "architecture"). Omit to run every *.yaml in --datasets-dir, named
        /// "ekos-<total scenario count>".
        #[arg(long)]
        dataset: Option<String>,
        /// Default: <cwd>/evals/datasets
        #[arg(long, value_name = "DIR")]
        datasets_dir: Option<PathBuf>,
        /// Only run scenarios from this dataset file's `category:`
        #[arg(long)]
        category: Option<String>,
        /// Override config.llm.provider for this run only: claude|ollama|openai
        #[arg(long)]
        agent: Option<String>,
        /// Grade only the first N matching scenarios
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        json: bool,
        /// Save the JSON report here instead of evals/reports/<timestamp>-<dataset>.json
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Persist each answer and the evidence behind it into the report, so failures can be
        /// attributed and the run re-graded offline later (RFC 0139). Adds ~1MB per full run.
        #[arg(long)]
        save_answers: bool,
        /// Measure retrieval only: Recall@10 and whether each scenario's expected facts are in
        /// the evidence a model would be shown. Calls no model (RFC 0177)
        #[arg(long)]
        evidence_only: bool,
        /// Do not leave documents that quote a scenario's question out of search (RFC 0177)
        #[arg(long)]
        keep_question_echoes: bool,
    },
    /// Re-score a saved report under the current evaluators — no LLM calls (RFC 0139)
    Regrade {
        /// The saved report to re-grade (must have been written with --save-answers)
        report: PathBuf,
        /// Default: <cwd>/evals/datasets
        #[arg(long, value_name = "DIR")]
        datasets_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        /// Write the re-graded report here
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// External benchmarks: prepare, run, compare and export (RFC 0240)
    Bench {
        #[command(subcommand)]
        subcommand: BenchCommands,
    },
    /// BIRD-CRITIC: fix the SQL a user reports as broken (RFC 0274)
    Critic {
        #[command(subcommand)]
        subcommand: CriticCommands,
    },
    /// List saved eval runs (evals/reports/*.json) as a trend table
    History {
        /// Default: <cwd>/evals/reports
        #[arg(long, value_name = "DIR")]
        reports_dir: Option<PathBuf>,
        /// Show only the last N runs
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum CriticCommands {
    /// Check (and download) the suite's pinned files and unpack the dumps; with --server, make
    /// the sandbox copies on the evaluation server
    Prepare {
        #[arg(long, default_value = crate::commands::eval_critic::DEFAULT_SUITE)]
        suite: String,
        /// Default: <cwd>/evals/bench
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
        /// Never download; fail on a missing file
        #[arg(long)]
        offline: bool,
        /// Create <db>_ekos_sandbox copies on the server named by the suite's URL variable
        #[arg(long)]
        server: bool,
    },
    /// Ask the cell's model for each task's fix; writes predictions.jsonl in BIRD's format
    Run {
        #[arg(long, default_value = crate::commands::eval_critic::DEFAULT_SUITE)]
        suite: String,
        /// A cell: a file stem under the suite's configs/ or a TOML path
        #[arg(long)]
        cell: String,
        /// Only the first N tasks
        #[arg(long)]
        limit: Option<usize>,
        /// Only these instance ids, comma-separated
        #[arg(long, value_delimiter = ',')]
        ids: Vec<String>,
        /// Continue a run directory: tasks already answered are not asked again
        #[arg(long, value_name = "DIR")]
        resume: Option<PathBuf>,
        /// Replace the cell's [llm] model for this run
        #[arg(long)]
        model: Option<String>,
        /// Allow a route that is not a local Ollama model (it costs money)
        #[arg(long)]
        allow_metered: bool,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
    },
    /// Join BIRD's evaluator output with a run's trace: success rate per category, cost
    Report {
        /// The run directory
        run: PathBuf,
        /// BIRD's *_output_with_status.jsonl (default: the one score.sh writes in the run)
        #[arg(long, value_name = "FILE")]
        status: Option<PathBuf>,
        /// Another scored run to compare with (paired, McNemar)
        #[arg(long, value_name = "DIR")]
        against: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BenchCommands {
    /// Benchmark adapters and the suites under evals/bench/
    List {
        /// Default: <cwd>/evals/bench
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Check archives, extract databases, build one EKOS project per database, scan for leakage
    Prepare {
        /// The suite's directory name under evals/bench/ (e.g. bird-mini-dev)
        #[arg(long)]
        suite: String,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
        /// Fail instead of downloading a missing archive
        #[arg(long)]
        offline: bool,
        /// Rebuild every project and value index even when up to date
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run one experiment cell over a split and save the report
    Run {
        #[arg(long)]
        suite: String,
        /// An experiment cell: a file stem under the suite's configs/ (e.g. c) or a TOML path
        #[arg(long)]
        cell: String,
        /// tune, hold or all
        #[arg(long, default_value = "all")]
        split: String,
        /// Only the first N questions of the split
        #[arg(long)]
        limit: Option<usize>,
        /// A fixed, hash-ordered sample of N questions of the split, spread over its databases
        #[arg(long)]
        sample: Option<usize>,
        /// Only these question ids of the split, comma-separated (a model screen on chosen
        /// questions)
        #[arg(long, value_delimiter = ',')]
        questions: Vec<String>,
        /// Continue an interrupted run from its checkpoint (`<reports>/<stamp>-<cell>-<split>.partial.jsonl`):
        /// answered questions are not asked again (RFC 0244)
        #[arg(long, value_name = "FILE")]
        resume: Option<PathBuf>,
        /// Replace the cell's [llm] model for this run (recorded in the report)
        #[arg(long)]
        model: Option<String>,
        /// Allow a route that is not a local Ollama model (it costs money)
        #[arg(long)]
        allow_metered: bool,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
        /// Default: <cwd>/evals/reports/bench/<suite>
        #[arg(long, value_name = "DIR")]
        reports_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Print the schema text a cell shows the model for one database (from the project's ledger)
    Context {
        #[arg(long)]
        suite: String,
        /// An experiment cell: a file stem under the suite's configs/ or a TOML path
        #[arg(long)]
        cell: String,
        /// The database id, e.g. formula_1
        #[arg(long)]
        db: String,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
    },
    /// Paired comparison of two reports: difference, bootstrap interval, flipped questions
    Compare {
        report_a: PathBuf,
        report_b: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Replay the text-to-SQL checks over a report's SQL (no model calls): how often each
    /// finding code fires on answers scored right and wrong (RFC 0242)
    Checks {
        report: PathBuf,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Write a report's predictions in a benchmark's submission format
    Export {
        report: PathBuf,
        /// bird-submission
        #[arg(long)]
        target: String,
        /// Default: <suite>/data/export
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        #[arg(long, value_name = "DIR")]
        bench_dir: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum CoordinatorCommands {
    /// Run the coordinator over newline-delimited JSON-RPC on TCP until killed
    Serve {
        /// Address to bind, e.g. 0.0.0.0:7333 or 127.0.0.1:0
        #[arg(long, default_value = "127.0.0.1:7333")]
        listen: String,
        /// JSON state file to load/persist (catalog + watermarks + entity index).
        /// Omit for an ephemeral, non-persisting coordinator.
        #[arg(long)]
        state: Option<PathBuf>,
        /// Write-lease TTL in seconds (default 30)
        #[arg(long)]
        ttl_seconds: Option<i64>,
    },
    /// Connect to a running coordinator and print its catalog + watermarks
    Status {
        #[arg(long, default_value = "127.0.0.1:7333")]
        coordinator: String,
    },
}

#[derive(Subcommand)]
enum CompileWorkerCommands {
    /// Under a coordinator write-lease, run the real build→recover→resolve→compile→commit
    /// pipeline against a local partitioned workspace, register its partitions, and commit the
    /// new manifest generation (fenced). RFC 0113 Service A.
    Run {
        #[arg(long, default_value = "127.0.0.1:7333")]
        coordinator: String,
        /// Lease name for this compile run (one writer per shard). With entity-kind partitioning
        /// there is effectively one shard for the workspace, e.g. "main".
        #[arg(long, default_value = "main")]
        shard: String,
        /// Workspace directory (must hold an ekos.toml with [storage.partition], not
        /// [storage.distributed])
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        /// Recover connectors in parallel
        #[arg(long)]
        parallel: bool,
        /// Print identity conflicts as diagnostics but don't fail the pipeline on them — the
        /// Service A equivalent of `ekos resolve --force` (a co-located `ekos resolve` has this
        /// flag; without it here, any conflict aborts every compile-worker run).
        #[arg(long)]
        force: bool,
        /// Seconds to keep retrying if the shard's lease is already held by another worker,
        /// before giving up — 0 (default) preserves the original fail-fast behavior. Only retries
        /// an "already leased" conflict; every other error (bad coordinator address, invalid
        /// workspace, …) still fails immediately regardless of this flag.
        #[arg(long, default_value_t = 0)]
        retry_lease_seconds: u64,
    },
}

#[derive(Subcommand)]
enum QueryWorkerCommands {
    /// Serve `KnowledgeStore` reads for coordinator-assigned partitions over JSON-RPC
    Serve {
        #[arg(long, default_value = "127.0.0.1:7333")]
        coordinator: String,
        #[arg(long, default_value = "127.0.0.1:7334")]
        listen: String,
        /// Local directory partitions are materialised into (object storage → local cache)
        #[arg(long, default_value = ".ekos/query-cache")]
        cache: PathBuf,
    },
}

#[derive(Subcommand)]
enum DbtCommands {
    /// Render dbt SQL models + schema.yml from already-committed Custom("TransformNode")
    /// objects, ref()-chained via real FeedsInto edges. No LLM calls, no cost. Filter/Calculate
    /// expressions and Unmapped nodes render as flagged raw text/stubs, never silently
    /// transpiled.
    Generate {
        /// Output directory (default: <workspace>/dbt-generated)
        #[arg(long, value_name = "DIR")]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ArchitectureCommands {
    /// Run the RFC 0066 MVP investigation loop: broad collection, deterministic crate-topology
    /// extraction, LLM-backed role classification, evaluation, and targeted re-investigation of
    /// any crate the evaluator flagged unclassified — up to --max-iterations, or until
    /// --quality-threshold is reached. Always ends by generating curated docs (RFC 0035/0037).
    Investigate {
        /// Stop after this many iterations even if the quality threshold wasn't reached.
        #[arg(long, default_value_t = 3)]
        max_iterations: u32,
        /// Evaluation score (0.0-1.0) at which the investigation stops early.
        #[arg(long, default_value_t = 0.90)]
        quality_threshold: f32,
        /// Output directory for the generated curated docs (default: <workspace>/doc)
        #[arg(long, value_name = "DIR")]
        output: Option<PathBuf>,
    },
    /// Real architecture-level diff between two points in time (RFC 0068 §55) — technologies,
    /// crate role classifications, risks, and open questions that changed. Distinct from `ekos
    /// diff`'s raw ledger-entry-id report.
    Diff {
        #[arg(long)]
        from: DateTime<Utc>,
        #[arg(long)]
        to: DateTime<Utc>,
    },
}

#[derive(Subcommand)]
enum DocsCommands {
    /// Render deterministic Markdown or HTML pages from already-committed ledger objects,
    /// with Mermaid diagrams. No LLM calls, no cost — unless --prose is given.
    Generate {
        /// Output directory (default: <workspace>/docs-generated)
        #[arg(long, value_name = "DIR")]
        output: Option<PathBuf>,
        /// Output format: "md" (default) or "html"
        #[arg(long, default_value = "md")]
        format: String,
        /// Output layout: "objects" (default, one page per compiled object), "curated"
        /// (README.md/Architecture.md/API.md/SequenceDiagrams.md — RFC 0037, Markdown only), or
        /// "solution-architect" (DependencyRiskReport.md/OnboardingGuide.md/FindingsMemo.md —
        /// RFC 0090, Markdown only), or "estate" (a database estate: areas, tables, glossary,
        /// lifecycles, logic, history, findings — RFC 0214, publishable to a wiki), or
        /// "data-project" (one tree for a data project, mapped onto the standard deliverables,
        /// with a coverage page — RFC 0292)
        #[arg(long, default_value = "objects")]
        layout: String,
        /// --layout data-project: which artifacts are rendered — auto (every Must artifact plus
        /// every other one EKOS fills from evidence), must, should or enterprise
        #[arg(long, default_value = "auto")]
        profile: String,
        /// --layout data-project: another generator's tree to compose in, as <generator>=<dir>
        /// (lakehouse-docs). Repeatable
        #[arg(long = "include", value_name = "GENERATOR=DIR")]
        include: Vec<String>,
        /// Opt-in: add an LLM-written "Overview" to each page, grounded and citation-validated
        /// via the same pipeline `ekos ask` uses. Shows a token-cost estimate and asks for
        /// confirmation first, unless --yes is also given.
        #[arg(long)]
        prose: bool,
        /// Skip the --prose confirmation prompt
        #[arg(long)]
        yes: bool,
        /// --layout data-project: where the machine-readable twin (`_model/`) goes for this run —
        /// repo, wiki, both or none (default: `[docs.twin] publish`; RFC 0297)
        #[arg(long, value_name = "repo|wiki|both|none")]
        twin: Option<String>,
        /// RFC 0298 (--layout data-project): a model rewrites the guide's "what it is"
        /// paragraphs from their facts; every sentence must cite them, or the template text stays.
        /// Answers are cached by their facts
        #[arg(long)]
        narrate: bool,
        /// With --narrate: allow a model that is not local (the call may be billed)
        #[arg(long, requires = "narrate")]
        allow_metered: bool,
    },
    /// RFC 0297: is the generated `--layout data-project` tree still true? Ledger drift (pages
    /// whose tables changed since), twin drift (hand-edited `_model/` files), manual sections
    /// naming columns that are gone, and Must coverage. Exit 1 on any finding.
    Check {
        /// The docs tree (default: the latest generation's output)
        #[arg(long, value_name = "DIR")]
        docs: Option<PathBuf>,
        /// A finding when fewer than this share (%) of the Must artifacts are generated
        #[arg(long, value_name = "PCT")]
        min_must: Option<f64>,
        /// RFC 0298: also run the readability rules R1–R15 (warnings unless
        /// `[docs.readability] severity` says fail); writes `_model/readability.json`. With
        /// --docs, works on a tree no generation of this project recorded
        #[arg(long)]
        readability: bool,
        /// With --readability: every warning is a failure
        #[arg(long, requires = "readability")]
        strict: bool,
        /// RFC 0298: a reader-eval file (`evals/docs-reader/<project>.yaml`) — newcomer
        /// questions, each answered near the top of a named page
        #[arg(long, value_name = "FILE")]
        reader_eval: Option<PathBuf>,
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// RFC 0297: choose where the machine-readable twin goes — repo (it stays in the
    /// repository), wiki (the publishers attach it), both, or none — saved as `[docs.twin]
    /// publish` in the project's ekos.toml
    Twin {
        /// repo, wiki, both or none
        choice: String,
    },
}

#[derive(Subcommand)]
enum GraphCommands {
    /// Export the whole compiled graph as JSON (or NDJSON) — nodes, edges, and the filters and
    /// truncation that produced them. Read-only, deterministic (modulo `generated_at`), no LLM.
    Export {
        /// Workspace directory (default: current directory)
        #[arg(long, value_name = "DIR")]
        workspace: Option<PathBuf>,
        /// "object" (default, one node per compiled object) or "aggregate" (super-nodes)
        #[arg(long, default_value = "object")]
        level: String,
        /// "json" (default, one pretty object) or "ndjson" (header + one record per node/edge)
        #[arg(long, default_value = "json")]
        format: String,
        /// Object-kind include-list (repeatable). Default: every kind.
        #[arg(long = "kind", value_name = "ObjectKind")]
        kinds: Vec<String>,
        /// Relationship-kind include-list (repeatable). Default: every kind.
        #[arg(long = "rel-kind", value_name = "Kind")]
        rel_kinds: Vec<String>,
        /// Relationship kinds to drop, applied after --rel-kind (repeatable)
        #[arg(long = "exclude-rel-kind", value_name = "Kind")]
        exclude_rel_kinds: Vec<String>,
        /// "kind" (default) or "path-prefix" — only used with --level aggregate
        #[arg(long, default_value = "kind")]
        group_by: String,
        /// Path segments to group by for --group-by path-prefix
        #[arg(long, default_value_t = 2)]
        path_prefix_depth: usize,
        /// Cap on returned nodes; excess dropped by degree-descending (reported in `truncated`)
        #[arg(long, default_value_t = 5000)]
        max_nodes: usize,
        /// Cap on returned edges
        #[arg(long, default_value_t = 20000)]
        max_edges: usize,
        /// Drop object-level nodes whose post-filter degree is below this (single pass)
        #[arg(long, default_value_t = 0)]
        min_degree: usize,
        /// Object property keys to carry into each node's `p` (repeatable). Default: none.
        #[arg(long = "include-property", value_name = "KEY")]
        include_properties: Vec<String>,
        /// Reconstruct the graph as it stood at this RFC 3339 instant (RFC 0134). Default: now.
        #[arg(long = "as-of", value_name = "RFC3339")]
        as_of: Option<String>,
        /// Stamp each node/edge with its first-seen time (`fs` in the output) — RFC 0134
        #[arg(long = "first-seen")]
        first_seen: bool,
        /// Write to this file instead of stdout
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum MarketingCommands {
    /// Draft (and, after approval, publish) a tweet for a devlog
    Publish {
        /// Path, bare devlog number (e.g. "28"), or "latest" (default: latest devlog_*.md)
        devlog: Option<String>,
        /// Skip the interactive approval prompt and publish as drafted
        #[arg(long)]
        yes: bool,
        /// Never call the real Publisher or record a posted entry
        #[arg(long)]
        dry_run: bool,
    },
    /// Post a file's text to X exactly as written: no drafting, no 280-character cap
    /// (an X Premium account accepts long posts). Without --confirm it only previews.
    Post {
        /// The text file to post (trailing whitespace is trimmed)
        file: PathBuf,
        /// Really post it; the decision is made per run and ignores the
        /// `[marketing.twitter] enabled` gate, which governs `publish` only
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Subcommand)]
enum ArtifactCommands {
    /// Migrate loose artifact files into packed segments
    Repack,
}

#[derive(Subcommand)]
enum SourceCommands {
    /// Add a directory to the project under a name
    Add {
        /// Source name: lowercase letters, digits, `-` and `_`
        name: String,
        /// The directory; nothing is written into it
        #[arg(long, value_name = "DIR")]
        path: PathBuf,
        /// `git` or `dir` (default: `git` when the directory is a repository)
        #[arg(long, value_name = "KIND")]
        kind: Option<String>,
    },
    /// List the project's sources
    List {
        #[arg(long)]
        json: bool,
    },
    /// Remove a source from the project's config. Compiled objects and the directory stay
    Remove { name: String },
}

/// `ekos inbox …` (RFC 0253 §3.3).
async fn dispatch_inbox(
    subcommand: InboxCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::inbox;
    match subcommand {
        InboxCommands::Add {
            what,
            by,
            channel,
            permalink,
            pending,
            json,
        } => {
            let sender = inbox::Sender {
                by: &by,
                channel: &channel,
                permalink: permalink.as_deref(),
            };
            inbox::add(config, cwd, &what, sender, pending, json).await
        }
        InboxCommands::List { status, json } => inbox::list(config, cwd, status.as_deref(), json),
        InboxCommands::Accept { id, by } => inbox::accept(config, cwd, &id, &by),
        InboxCommands::Purge { id, by } => inbox::purge(config, cwd, &id, &by),
    }
}

/// `ekos testimony …` (RFC 0253 §3.4).
fn dispatch_testimony(
    subcommand: TestimonyCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::testimony;
    match subcommand {
        TestimonyCommands::Add {
            text,
            by,
            about,
            answers,
            meaning,
            channel,
            message_ref,
            permalink,
            on_behalf_of,
            attachments,
            probes,
            json,
        } => testimony::add(
            config,
            cwd,
            testimony::Statement {
                by: &by,
                text: &text,
                channel: &channel,
                message_ref: message_ref.as_deref(),
                permalink: permalink.as_deref(),
                about: &about,
                answers: answers.as_deref(),
                meaning: meaning.as_deref(),
                on_behalf_of: on_behalf_of.as_deref(),
                attachments: &attachments,
                probes: &probes,
            },
            json,
        ),
        TestimonyCommands::List {
            about,
            author,
            all,
            json,
        } => testimony::list(config, cwd, about.as_deref(), author.as_deref(), all, json),
        TestimonyCommands::Show { id } => testimony::show(config, cwd, &id),
        TestimonyCommands::Withdraw { id, by } => testimony::withdraw(config, cwd, &id, &by),
    }
}

/// `ekos questions …` (RFC 0254).
fn dispatch_questions(
    subcommand: QuestionsCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::questions::{self, Filter};
    match subcommand {
        QuestionsCommands::List {
            status,
            qtype,
            table,
            addressee,
            limit,
            json,
        } => {
            let f = Filter {
                status: Some(&status),
                qtype: qtype.as_deref(),
                table: table.as_deref(),
                addressee: addressee.as_deref(),
                limit,
            };
            questions::list(config, cwd, &f, json)
        }
        QuestionsCommands::Show { id, reveal, json } => {
            questions::show(config, cwd, &id, reveal, json)
        }
        QuestionsCommands::Export {
            format,
            status,
            table,
            addressee,
            out,
        } => {
            let f = Filter {
                status: Some(&status),
                table: table.as_deref(),
                addressee: addressee.as_deref(),
                ..Default::default()
            };
            questions::export(config, cwd, &f, &format, out.as_deref())
        }
        QuestionsCommands::Digest { json } => questions::digest(config, cwd, json),
        QuestionsCommands::Reassign { id, to } => questions::reassign(config, cwd, &id, &to),
        QuestionsCommands::Decline { id, by } => questions::decline(config, cwd, &id, &by),
        QuestionsCommands::Mute { pattern, by } => questions::mute(config, cwd, &pattern, &by),
    }
}

/// `ekos interaction …` (RFC 0256).
fn dispatch_interaction(
    subcommand: InteractionCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::interaction;
    match subcommand {
        InteractionCommands::Matrix { table, actor, json } => {
            interaction::matrix(config, cwd, table.as_deref(), actor.as_deref(), json)
        }
        InteractionCommands::Observe {
            database,
            allow_writable_role,
            json,
        } => interaction::observe(config, cwd, database.as_deref(), allow_writable_role, json),
        InteractionCommands::Findings { json } => interaction::findings(config, cwd, json),
    }
}

/// `ekos relationships …` (RFC 0252 §3.3).
async fn dispatch_relationships(
    subcommand: RelationshipsCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::relationships;
    match subcommand {
        RelationshipsCommands::Discover {
            database,
            cross_database,
            min_containment,
            min_parent_distinct,
            max_rows,
            allow_writable_role,
            json,
        } => {
            relationships::discover(
                config,
                cwd,
                relationships::DiscoverOpts {
                    database: database.as_deref(),
                    cross_database,
                    min_containment,
                    min_parent_distinct,
                    max_rows,
                    allow_writable_role,
                    json,
                },
            )
            .await
        }
        RelationshipsCommands::List { json } => relationships::list(config, cwd, json),
    }
}

/// `ekos profile …` (RFC 0252).
async fn dispatch_profile(
    subcommand: ProfileCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ProfileCommands::Run {
            database,
            signals,
            max_rows,
            dead_after,
            allow_writable_role,
            json,
        } => {
            crate::commands::profile::run(
                config,
                cwd,
                crate::commands::profile::RunOpts {
                    database: database.as_deref(),
                    signals,
                    max_rows,
                    dead_after_months: dead_after,
                    min_cell: config.questions.min_cell,
                    allow_writable_role,
                    json,
                },
            )
            .await
        }
        ProfileCommands::Show { table, json } => {
            crate::commands::profile::show(config, cwd, table.as_deref(), json)
        }
    }
}

#[derive(Subcommand)]
enum InboxCommands {
    /// Store a file or fetch a link (an HTML snapshot) for the next build
    Add {
        /// A file path, or an http(s) URL
        what: String,
        /// Who sent it
        #[arg(long = "as")]
        by: String,
        #[arg(long, default_value = "console")]
        channel: String,
        #[arg(long)]
        permalink: Option<String>,
        /// Hold it until a writer accepts it
        #[arg(long)]
        pending: bool,
        #[arg(long)]
        json: bool,
    },
    /// What the inbox holds
    List {
        /// pending or accepted
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Accept pending material for compiling (human-only)
    Accept {
        id: String,
        #[arg(long = "as")]
        by: String,
    },
    /// Delete an original; compiled, redacted text stays in the ledger (human-only)
    Purge {
        id: String,
        #[arg(long = "as")]
        by: String,
    },
}

// Parsed once per process; boxing a clap variant buys nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum TestimonyCommands {
    /// Record what a person said, in their words (human-only)
    Add {
        /// The person's own text
        #[arg(long)]
        text: String,
        /// Who said it (the signed-in person)
        #[arg(long = "as")]
        by: String,
        /// What it is about: entity ids or exact names (repeat)
        #[arg(long)]
        about: Vec<String>,
        /// The open question it answers (id or prefix)
        #[arg(long)]
        answers: Option<String>,
        /// A code value's meaning (with --about naming the code value, e.g. "orders.status = 7")
        #[arg(long)]
        meaning: Option<String>,
        #[arg(long, default_value = "console")]
        channel: String,
        /// The channel's message id
        #[arg(long = "message-ref")]
        message_ref: Option<String>,
        #[arg(long)]
        permalink: Option<String>,
        /// Recorded for someone else (a workshop answer): who said it
        #[arg(long = "on-behalf-of")]
        on_behalf_of: Option<String>,
        /// Inbox items sent with it (repeat)
        #[arg(long = "attach")]
        attachments: Vec<String>,
        /// A probe the proposal cited (JSON spec, repeat): re-run now, its counts stored as evidence
        #[arg(long = "probe")]
        probes: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// The testimonies, newest first
    List {
        #[arg(long)]
        about: Option<String>,
        #[arg(long)]
        author: Option<String>,
        /// Include withdrawn ones
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    Show {
        id: String,
    },
    /// Withdraw your own testimony (a new version; human-only)
    Withdraw {
        id: String,
        #[arg(long = "as")]
        by: String,
    },
}

#[derive(Subcommand)]
enum QuestionsCommands {
    /// The questions, highest priority first (default: open ones)
    List {
        /// open, answered, closed, obsolete or all
        #[arg(long, default_value = "open")]
        status: String,
        /// meaning_of_value, unexplained_values, dead_code, which_is_right, logic_vs_data,
        /// is_this_a_reference, what_is_a_row, still_true
        #[arg(long = "type")]
        qtype: Option<String>,
        #[arg(long)]
        table: Option<String>,
        /// Only questions now with this person
        #[arg(long)]
        addressee: Option<String>,
        #[arg(long, default_value_t = 0)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// One question with its context and answers; `--reveal` shows the unexplained values live
    /// (never stored; counts only for a personal column; small cells hidden)
    Show {
        id: String,
        #[arg(long)]
        reveal: bool,
        #[arg(long)]
        json: bool,
    },
    /// A questionnaire for a workshop, grouped by table: md, csv, json, docx or xlsx (docx and
    /// xlsx are written to --out)
    Export {
        #[arg(long, default_value = "md")]
        format: String,
        #[arg(long, default_value = "open")]
        status: String,
        #[arg(long)]
        table: Option<String>,
        #[arg(long)]
        addressee: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Each person's next questions, at most `[questions] per-person-per-day`
    Digest {
        #[arg(long)]
        json: bool,
    },
    /// Hand a question to someone
    Reassign {
        id: String,
        #[arg(long)]
        to: String,
    },
    /// "Not me": the question moves to the next person who may know
    Decline {
        id: String,
        #[arg(long = "as")]
        by: String,
    },
    /// No questions about tables matching a pattern for this person
    Mute {
        pattern: String,
        #[arg(long = "as")]
        by: String,
    },
}

#[derive(Subcommand)]
enum InteractionCommands {
    /// Tables × actors (routines, application components, ETL jobs, database roles) with the
    /// operations each performs, declared by code and observed in the database
    Matrix {
        /// Only this table
        #[arg(long)]
        table: Option<String>,
        /// Only this actor (`kind:name`, or a name)
        #[arg(long)]
        actor: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// What the matrix shows that needs a person: an unexplained writer, writes no observed
    /// statement explains, several systems writing one table, a declared write never observed
    Findings {
        #[arg(long)]
        json: bool,
    },
    /// Read the database's statement statistics (PostgreSQL `pg_stat_statements`) and record,
    /// per role, table and operation, how many calls ran — aggregates only, no statement text
    Observe {
        /// Only this database
        #[arg(long)]
        database: Option<String>,
        #[arg(long)]
        allow_writable_role: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RelationshipsCommands {
    /// Compare column values by salted MinHash (computed in the database), propose references to
    /// unique columns, add every code join, and check each with an inclusion query
    Discover {
        /// Only this database
        #[arg(long)]
        database: Option<String>,
        /// Also compare key columns across databases (a `value_overlap` on `SameAs` candidates)
        #[arg(long)]
        cross_database: bool,
        /// Estimated share of the child's values found in the parent to propose a pair
        #[arg(long, default_value_t = 0.9)]
        min_containment: f64,
        /// A parent column needs at least this many distinct values
        #[arg(long, default_value_t = 20)]
        min_parent_distinct: i64,
        /// Skip tables with more rows than this, by the catalog's estimate (0: no limit)
        #[arg(long, default_value_t = 5_000_000)]
        max_rows: i64,
        #[arg(long)]
        allow_writable_role: bool,
        #[arg(long)]
        json: bool,
    },
    /// The latest discovery's candidates, best first
    List {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ProfileCommands {
    /// Measure, on every `[[databases]]` entry with profile p1/p2, how often each value code names
    /// occurs and since when, what else the data holds (counts only), and each table's key; then
    /// fold it into the business-semantics items
    Run {
        /// Only this database
        #[arg(long)]
        database: Option<String>,
        /// literal, temporal, monthly, conditional, keys, history, usage, cast, conventions
        /// (comma-separated; default all — conventions only for p2 databases)
        #[arg(long, value_delimiter = ',')]
        signals: Vec<String>,
        /// Skip tables with more rows than this, by the catalog's estimate (0: no limit)
        #[arg(long, default_value_t = 10_000_000)]
        max_rows: i64,
        /// A code not seen for longer than this many months (before the column's latest row) is dead
        #[arg(long, default_value_t = 24)]
        dead_after: i64,
        /// Query with a user that could write (refused by default, as for `ekos sql check`)
        #[arg(long)]
        allow_writable_role: bool,
        #[arg(long)]
        json: bool,
    },
    /// What the latest run measured, for every table or one
    Show {
        table: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Debug)]
enum DatabaseCommands {
    /// Add a database (Oracle, PostgreSQL, ClickHouse, SQL Server, Informix, MySQL / MariaDB, or a
    /// DuckDB file); a server's password stays in an environment variable named here
    Add {
        /// Database name: lowercase letters, digits, `-` and `_`
        name: String,
        /// oracle (default), postgres, clickhouse, sqlserver, informix, mysql (also MariaDB) or duckdb
        #[arg(long)]
        kind: Option<String>,
        /// oracle: host:port/service; postgres: host[:port]/database; clickhouse:
        /// http[s]://host[:port]; sqlserver: host[:port]/database[?trust-server-certificate=true];
        /// informix: host[:port]/database@server or drda://host[:port]/database; mysql:
        /// host[:port]
        #[arg(long, conflicts_with = "path")]
        connect: Option<String>,
        /// A read-only user (EKOS refuses nothing else, but reports a user that can write)
        #[arg(long, conflicts_with = "path")]
        user: Option<String>,
        /// The NAME of the environment variable holding the password, never the password
        #[arg(long, value_name = "VAR", conflicts_with = "path")]
        password_env: Option<String>,
        /// duckdb: the database file (opened read-only), relative to the workspace root
        #[arg(long, value_name = "FILE")]
        path: Option<String>,
        /// A schema (a database, for ClickHouse and MySQL) to read; repeat for several
        #[arg(long = "owner", required = true)]
        owners: Vec<String>,
        /// What `ekos build` may measure: p0 (statistics), p1 (row counts), p2 (one scan per table)
        #[arg(long)]
        profile: Option<String>,
        /// Also read an application dictionary's table flags: idempiere
        #[arg(long)]
        dictionary: Option<String>,
    },
    /// The project's databases (never a password; whether its variable is set)
    List {
        #[arg(long)]
        json: bool,
    },
    /// Connect read-only, read the catalog, check writes are refused, and compare the census with
    /// what was compiled
    Test {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a database from the project's config. Compiled objects stay
    Remove { name: String },
}

#[derive(Subcommand)]
enum ProjectCommands {
    /// Create a project for the sources in a directory
    Add {
        /// Project name: lowercase letters, digits, `-` and `_`
        name: String,
        /// The directory holding the project's sources; nothing is written into it. For a
        /// project of several inputs, repeat it as `<source name>=<dir>`
        #[arg(long, value_name = "DIR | NAME=DIR", required = true)]
        source: Vec<String>,
        /// Scan the sources and write a config that reflects what is in them (RFC 0152)
        #[arg(long)]
        detect: bool,
    },
    /// List every project in the home
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show where a project's sources, config and state are
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a project. Its data is moved to the home's trash unless --purge is given
    Remove {
        name: String,
        /// Delete the ledger and compiled artifacts instead of keeping them in the trash
        #[arg(long)]
        purge: bool,
        /// Confirm --purge
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum HomeCommands {
    /// Write a backup of every project's config and compiled data, and the console's database.
    /// With the global --tenant, that tenant's projects only
    Backup {
        /// Where to write it (default: <home>/backups/ekos-backup-<time>.tar.zst)
        #[arg(long, value_name = "FILE", conflicts_with = "to")]
        out: Option<PathBuf>,
        /// RFC 0232: upload it to object storage under this location (s3://bucket/prefix/,
        /// gs://bucket/prefix/, https://<account>.blob.core.windows.net/<container>/prefix/) and
        /// remove the local copy. Credentials come from the machine's cloud identity
        #[arg(long, value_name = "URL")]
        to: Option<String>,
    },
    /// Restore a backup into the home. Nothing that exists is replaced without --force
    Restore {
        /// The archive `ekos home backup` wrote
        #[arg(required_unless_present = "from", conflicts_with = "from")]
        archive: Option<PathBuf>,
        /// RFC 0232: restore from object storage: one backup's URL, or a location ending in `/`
        /// for the newest backup there
        #[arg(long, value_name = "URL")]
        from: Option<String>,
        /// Replace projects (and the console database) that already exist; each is moved to
        /// the home's trash first
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum ConsoleCommands {
    /// Run the console in the foreground and start it again when it asks to be (what a login
    /// service runs)
    Run,
    /// Start the console in the background and wait until it answers
    Start,
    /// Stop the console. While runs are in progress it refuses and names them (RFC 0261 §2.3)
    Stop {
        /// Wait for the runs in progress to finish, then stop
        #[arg(long, conflicts_with = "force")]
        wait: bool,
        /// Stop now: runs in progress end as interrupted
        #[arg(long)]
        force: bool,
        /// Print `{"stopped": …, "active_runs": […]}` as JSON (the desktop app)
        #[arg(long)]
        json: bool,
    },
    /// Restart the console, e.g. after changing its settings
    Restart,
    /// Whether the console runs, where, and its process ids
    Status {
        /// Print the state as JSON, with the runs in progress (the desktop app, RFC 0261 §2.3)
        #[arg(long)]
        json: bool,
    },
    /// Open the console in the browser; in local mode, signed in with a one-time code
    Open {
        /// Print the address (and code) instead of opening a browser
        #[arg(long)]
        no_browser: bool,
        /// Start the console first when it is not running (the "EKOS Console" shortcut)
        #[arg(long)]
        start: bool,
        /// Print `{"url","code"}` as JSON and open nothing (the desktop app, RFC 0261 §2.3)
        #[arg(long)]
        json: bool,
    },
    /// The end of the console's log
    Logs {
        #[arg(long, default_value_t = 100)]
        lines: usize,
    },
}

#[derive(Subcommand)]
enum StudioCommands {
    /// Choose the set, modules, profile and target; write studio.toml, Superset's configuration and the
    /// console's /bi/ settings, and create the secrets they share. Starts nothing
    Init {
        /// An answers file (TOML: modules, profile, target, bi_port, console_mode, rewrite_superset_config)
        #[arg(long, value_name = "FILE")]
        answers: Option<PathBuf>,
        /// Follow this set file instead of the one the binary was built with
        #[arg(long, value_name = "FILE")]
        set: Option<PathBuf>,
        /// Modules to install, comma-separated (default: every module of the set)
        #[arg(long, value_delimiter = ',')]
        modules: Vec<String>,
        /// The lakehouse engine profile: native or trino
        #[arg(long)]
        profile: Option<String>,
        /// laptop or server (kubernetes and azure come with their packaging)
        #[arg(long)]
        target: Option<String>,
        /// Superset's loopback port
        #[arg(long)]
        bi_port: Option<u16>,
        /// Say what would be written, write nothing
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Start what is not running (the console; Superset as a loopback container, initialised once), wait for
    /// every module's health, print the address
    Up {
        /// Seconds to wait for every module
        #[arg(long, default_value_t = 180)]
        wait: u64,
        #[arg(long)]
        json: bool,
    },
    /// Per module: its component, version from the set, and whether it runs
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Checks before and after: set integrity, ports, memory, disk, the shared secret, Superset not exposed,
    /// cookie names
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Stop the console when no run is in progress, then Superset (what the desktop app does on quit)
    Down {
        #[arg(long)]
        json: bool,
    },
    /// Back up the install: the home (with the install and its secrets) and Superset's metadata, with checksums
    Backup {
        #[arg(long)]
        json: bool,
    },
    /// Put a backup back (checked against its checksums first), then start every module
    Restore {
        /// A directory `ekos studio backup` wrote
        dir: PathBuf,
        #[arg(long, default_value_t = 180)]
        wait: u64,
        #[arg(long)]
        json: bool,
    },
    /// Move to another set: back up, stop writers, migrate each store in order, start and smoke-test; on any
    /// failure restore the backup and start the old set
    Upgrade {
        /// The set to move to (default: the one this binary was built with)
        #[arg(long, value_name = "FILE")]
        to: Option<PathBuf>,
        /// Fail the smoke test on purpose, to exercise the rollback (every set's end-to-end run does once)
        #[arg(long)]
        rehearse_rollback: bool,
        #[arg(long, default_value_t = 180)]
        wait: u64,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum McpCommands {
    /// Serve MCP over stdio (default), or over TCP (`--tcp`) or Streamable HTTP (`--http`)
    Serve {
        /// Workspace directory containing .ekos/ (default: current directory)
        #[arg(long, value_name = "DIR")]
        workspace: Option<PathBuf>,
        /// Serve over raw NDJSON/TCP at this address instead of stdio (RFC 0115),
        /// e.g. 127.0.0.1:7331 — bind loopback / a trusted network only
        #[arg(long, value_name = "ADDR")]
        tcp: Option<String>,
        /// Serve MCP over Streamable HTTP at this address instead of stdio (RFC 0143) — one
        /// `POST /mcp` endpoint, for clients that take a URL (VS Code / Copilot, Visual Studio).
        /// Bind loopback / a trusted network only
        #[arg(long, value_name = "ADDR", conflicts_with = "tcp")]
        http: Option<String>,
        /// Extra `Origin` value to allow on `--http` beyond loopback (repeatable)
        #[arg(long = "http-allow-origin", value_name = "ORIGIN", requires = "http")]
        http_allow_origin: Vec<String>,
        /// Require a bearer token on every `--tcp` / `--http` connection (RFC 0128). For `--tcp`
        /// the first message must be an `initialize` carrying a matching `params._meta.token`;
        /// for `--http` it is an `Authorization: Bearer <token>` header on every request. Read
        /// from this file (whitespace-trimmed) or, if absent, the `EKOS_MCP_TOKEN` env var. No
        /// effect on stdio.
        #[arg(long, value_name = "FILE", alias = "tcp-token-file")]
        token_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ClickHouseCommands {
    /// Ask a natural-language question, answered by an LLM-built SQL query run live against
    /// ClickHouse (SELECT-only, validated before execution — RFC 0056)
    Ask {
        question: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TransformationCommands {
    /// One transformation's Transformation IR graph: steps, data-flow edges, the template
    /// sentence per step, columns, evidence, annotations and the step ↔ source-text map.
    /// Read-only, no model.
    Graph {
        /// A TransformNode, View or Procedure id
        #[arg(long)]
        object: String,
        /// A large routine is drawn collapsed by statement: `all`, or statement numbers to
        /// draw in full (1-based, comma-separated)
        #[arg(long)]
        expand: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// The transformations in the ledger: views, routines and queries with a recovered graph
    List {
        /// Only names containing this text (case-insensitive)
        #[arg(long)]
        filter: Option<String>,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        /// Also list standalone statements recovery understood nothing of
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AnnotateCommands {
    /// Write an annotation (human-only; a model never writes one)
    Add {
        /// An entity id, an exact entity name, or `project`
        target: String,
        /// comment | instruction | synonym
        kind: String,
        /// The text a person reads (a free-text instruction reaches a model only as data)
        text: String,
        /// A machine-applicable rule, as JSON: {"rule":"fiscal_year_start","month":4}
        #[arg(long)]
        rule: Option<String>,
        /// For a synonym: the business word
        #[arg(long)]
        term: Option<String>,
        /// Apply to everyone once approved (default: your own requests only)
        #[arg(long)]
        shared: bool,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Annotations with their state: active, stale or withdrawn
    List {
        /// Only this entity (id, name or `project`)
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One annotation (an id, or at least 8 characters of one)
    Show { id: String },
    /// Withdraw your own annotation
    Withdraw {
        id: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Decide open conflicts by a rule file (JSON). Prints the plan; writes only with --apply
    Resolve {
        /// {"name","rationale","match":{conflict_type|subject_contains|attribute},"decision":{"pick_source":"db"}|"both_valid"}
        #[arg(long)]
        rule: std::path::PathBuf,
        /// Record the decisions (default: dry run)
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        json: bool,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Approve someone else's shared instruction or synonym for everyone
    Approve {
        id: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Re-bind a stale annotation to the entity as it is now (clears an earlier approval)
    Confirm {
        id: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum ReviewCommands {
    /// Every subject with item, decided, outdated and blocking counts and its sign-off state
    List {
        #[arg(long)]
        json: bool,
    },
    /// One subject's items, the facts shown, decisions and the digest a sign-off needs
    Show {
        /// scope, pii, conflicts, identity, write-behaviour or glossary
        subject: String,
        /// Only items without a current decision
        #[arg(long)]
        undecided: bool,
        /// Only what changed since the last sign-off: items added or changed, and the removed
        /// ones named (RFC 0260 X4)
        #[arg(long)]
        changed: bool,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Put tables in or out of scope (human-only; never via MCP)
    Scope {
        /// Table names
        #[arg(required = true)]
        tables: Vec<String>,
        #[arg(long = "in", conflicts_with = "out", required_unless_present = "out")]
        r#in: bool,
        #[arg(long)]
        out: bool,
        #[arg(long)]
        reason: Option<String>,
        /// Who is deciding (default: $USER)
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Confirm or reject PII candidates (human-only; never via MCP)
    Pii {
        /// `table.column` names
        #[arg(required = true)]
        columns: Vec<String>,
        #[arg(long, conflicts_with = "reject", required_unless_present = "reject")]
        confirm: bool,
        #[arg(long)]
        reject: bool,
        /// How a confirmed column is masked downstream: hash, redact (default) or none
        #[arg(long, requires = "confirm")]
        mask: Option<String>,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Confirm or reject identity matches (`SameAs` candidates) by id or `A = B` label (human-only)
    Identity {
        #[arg(required = true)]
        matches: Vec<String>,
        #[arg(long, conflicts_with = "reject", required_unless_present = "reject")]
        confirm: bool,
        #[arg(long)]
        reject: bool,
        /// Why (required to reject)
        #[arg(long)]
        note: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Confirm a table's write behaviour, or override fields with a reason (human-only)
    WriteBehaviour {
        /// Table names
        #[arg(required = true)]
        tables: Vec<String>,
        #[arg(long, conflicts_with = "set", required_unless_present = "set")]
        confirm: bool,
        /// `field=value` (update_class, delete_classes as a comma list, change_log true/false)
        #[arg(long = "set")]
        set: Vec<String>,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Decide inferred references (RFC 0252): confirm, reject, or confirm a real relationship
    /// whose orphans the target must tolerate (human-only)
    Relationships {
        /// Candidate ids or labels (`child.col → parent.col`)
        #[arg(required = true)]
        candidates: Vec<String>,
        #[arg(long, conflicts_with_all = ["reject", "with_orphans"])]
        confirm: bool,
        #[arg(long, conflicts_with = "with_orphans")]
        reject: bool,
        /// Confirm, noting that orphans exist and must be tolerated
        #[arg(long = "confirm-with-orphans")]
        with_orphans: bool,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Database roles seen writing (RFC 0256 §3.3): confirm that a role is accounted for — the
    /// proposed system, or the one you name in --reason — or reject the proposed link
    Interaction {
        /// Role item ids or role names
        #[arg(required = true)]
        roles: Vec<String>,
        #[arg(long, conflicts_with = "reject")]
        confirm: bool,
        #[arg(long)]
        reject: bool,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum WorkflowCommands {
    /// The step bar: each step's state, and every review subject's sign-off
    Status {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SignoffCommands {
    /// A subject's digest and whether its sign-off is valid, stale or missing
    Show {
        subject: String,
        #[arg(long)]
        json: bool,
    },
    /// Sign a subject off on the digest `show` printed (human-only; never via MCP)
    Approve {
        subject: String,
        /// The digest you reviewed; refused if the review changed since
        #[arg(long)]
        digest: String,
        #[arg(long)]
        note: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Withdraw a subject's sign-off (human-only)
    Revoke {
        subject: String,
        #[arg(long)]
        reason: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum SqlCommands {
    /// Check a query against the ledger's tables, columns, keys and foreign keys and the
    /// dialect's rules (unknown names, row-limit form, integer division, quoting, NULL ordering,
    /// …). With --database, --sqlite or --duckdb it also runs read-only probes on that database: the
    /// result, value spellings, rows repeated by joins, ties (RFC 0242/0243)
    Check {
        /// A file holding the query; `-` or nothing reads stdin
        file: Option<PathBuf>,
        /// sqlite, postgres, mysql, mssql, snowflake, databricks, clickhouse, trino, duckdb, oracle
        /// or generic; default: the database's kind, else the project's first
        /// `[[recover.sql.dialect-rules]]` dialect, else generic
        #[arg(long)]
        dialect: Option<String>,
        /// A `[[databases]]` entry to run the probes on (read-only)
        #[arg(long, conflicts_with_all = ["sqlite", "duckdb"])]
        database: Option<String>,
        /// A SQLite file to run the probes on (opened read-only)
        #[arg(long, value_name = "FILE", conflicts_with = "duckdb")]
        sqlite: Option<PathBuf>,
        /// A DuckDB file to run the probes on (opened read-only, external access off, the
        /// configuration locked; needs a build with the `duckdb` feature)
        #[arg(long, value_name = "FILE")]
        duckdb: Option<PathBuf>,
        /// Probe a PostgreSQL database even when its role can write (the session stays read-only)
        #[arg(long)]
        allow_writable_role: bool,
        #[arg(long)]
        json: bool,
    },
    /// Write SQL for a question: an agent over the ledger's schema and the dialect's rules, whose
    /// every draft is checked — and, with --database or --sqlite, run read-only — before it is
    /// final. Calls the `nl-sql` model route (RFC 0243)
    Generate {
        question: String,
        #[arg(long)]
        dialect: Option<String>,
        #[arg(long, conflicts_with_all = ["sqlite", "duckdb"])]
        database: Option<String>,
        #[arg(long, value_name = "FILE", conflicts_with = "duckdb")]
        sqlite: Option<PathBuf>,
        /// A DuckDB file to run the probes on (read-only; needs the `duckdb` feature)
        #[arg(long, value_name = "FILE")]
        duckdb: Option<PathBuf>,
        /// Model replies in total, the first draft included
        #[arg(long, default_value_t = 6)]
        max_turns: usize,
        #[arg(long, default_value_t = 4096)]
        max_tokens: u32,
        /// Allow a model route that is not a local Ollama model (it may be billed)
        #[arg(long)]
        allow_metered: bool,
        #[arg(long)]
        allow_writable_role: bool,
        #[arg(long)]
        json: bool,
        /// Write the final SQL to this file as a draft verified query (RFC 0276): the question
        /// and an empty `-- verified-by:` line, which a person fills in after checking it
        #[arg(long, value_name = "FILE")]
        save_as: Option<PathBuf>,
    },
    /// The verified queries and view definitions text-to-SQL may offer as examples (RFC 0276),
    /// from the latest compile. No model call
    Examples {
        /// Only those reading this table
        #[arg(long)]
        table: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TalendCommands {
    /// The migration assessment (RFC 0265): findings for a person to review (probable defects,
    /// copies, environment ties, unused items), clone clusters, migration order and a target
    /// sketch, from the compiled ledger. No model call
    Assess {
        /// One project (its name or label); all by default
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
        /// Write the report to this file instead of printing it
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// One job, or one of its components, as recovered (RFC 0268): components, links, the
    /// context it uses (and whether a run replaces it), column lineage, findings. The same answer
    /// as the MCP tool `ekos_talend_explain`. No model call
    Explain {
        /// The job's name; or give `--component JOB:COMPONENT`
        #[arg(long)]
        job: Option<String>,
        /// One component, as `JOB:COMPONENT` (its whole configuration)
        #[arg(long)]
        component: Option<String>,
        /// The Talend project, when two hold a job of that name
        #[arg(long = "talend-project")]
        talend_project: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GovernCommands {
    /// Assets, glossary terms and data products ranked together: by name, and by their descriptions, terms,
    /// synonyms and labels (BM25), fused by reciprocal rank. The same answer as the MCP tool `ekos_govern_search`.
    /// No model call
    Search {
        /// Text to find (empty: every entry)
        q: Option<String>,
        /// system, table, view, column, routine, mart, code, term, product
        #[arg(long = "type")]
        asset_type: Option<String>,
        /// A sensitivity label (`ekos govern label taxonomy`)
        #[arg(long)]
        label: Option<String>,
        /// An owner: a domain's, a term's or a product's
        #[arg(long)]
        owner: Option<String>,
        /// good, warning, failing, unverified
        #[arg(long)]
        quality: Option<String>,
        /// An approval state: a term's (draft, approved, changed, deprecated) or a product's (proposal, draft,
        /// published, changed)
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        system: Option<String>,
        /// source, script, bronze, silver, gold, application, platform
        #[arg(long)]
        layer: Option<String>,
        /// A domain's name, or `unassigned`
        #[arg(long)]
        domain: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u64,
        #[arg(long)]
        json: bool,
    },
    /// The catalog home in one read: assets by type and layer, domains, quality per domain and the worst tables,
    /// products, the glossary by status, labels by class. No model call
    Home {
        #[arg(long)]
        json: bool,
    },
    /// An asset's lineage (RFC 0317 §2): up to where its data comes from and down to what uses it, at table or
    /// column level, each node with its sensitivity labels and quality band; the same answer as the MCP tool
    /// `ekos_govern_lineage`. No model call
    Lineage {
        /// A qualified name or an asset id
        name: String,
        /// `up`, `down` or `both`
        #[arg(long, default_value = "both")]
        direction: String,
        /// Steps to follow, 1 to 8
        #[arg(long, default_value_t = 3)]
        depth: u64,
        /// `table` or `column`
        #[arg(long, default_value = "table")]
        level: String,
        #[arg(long)]
        json: bool,
    },
    /// Quality scores (RFC 0318 §3), computed from the last results of the checks the pipeline runs: tables worst
    /// first, unverified where a reconciliation failed or its planted control did not fire, and per domain. No model call
    Quality {
        #[arg(long)]
        domain: Option<String>,
        /// scored, unverified, no_rules
        #[arg(long)]
        state: Option<String>,
        /// good, warning, failing
        #[arg(long)]
        band: Option<String>,
        /// bronze, silver, gold
        #[arg(long)]
        layer: Option<String>,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Estate health (RFC 0318 §7): per domain, coverage and how many assets are unowned, columns undescribed,
    /// tables without rules, failing or unverified, terms in draft and labels unconfirmed; open conflicts and stale
    /// sign-offs for the estate. With --list, that list's items, each with the action that clears it. No model call
    Health {
        /// unowned, undescribed, no_rules, failing, unverified, draft_terms, unconfirmed_labels
        #[arg(long)]
        list: Option<String>,
        /// A domain's name, or `unassigned` (with --list)
        #[arg(long)]
        domain: Option<String>,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Data products (RFC 0318 §4): drafted from approved mart specifications, published by their owner
    Product {
        #[command(subcommand)]
        subcommand: ProductCommands,
    },
    /// Access policies (RFC 0318 §5): written by the target's owner, approved by a second person; not enforced
    /// until P6.17 compiles them for the SQL endpoint
    Policy {
        #[command(subcommand)]
        subcommand: PolicyCommands,
    },
    /// Access requests (RFC 0318 §6): raised with a purpose and a duration, decided by the target's owner
    Request {
        #[command(subcommand)]
        subcommand: RequestCommands,
    },
    /// OpenLineage runs other tools posted (RFC 0317 §5): each dataset with the asset it matched or its external
    /// asset, what was dropped, and how many imported edges they add. No model call
    Openlineage {
        #[arg(long)]
        json: bool,
    },
    /// Who wrote, approved, withdrew, raised and decided which policy or request, newest first. No model call
    Audit {
        /// `policy <name>` or `request <id>`
        #[arg(long)]
        subject: Option<String>,
        #[arg(long, default_value_t = 500)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Sensitivity labels (RFC 0316 §4): where each lives, own or propagated, and a person's confirm or downgrade
    Label {
        #[command(subcommand)]
        subcommand: LabelCommands,
    },
    /// The business glossary (RFC 0316 §2): list, show, propose from business meanings, add, approve, deprecate
    Term {
        #[command(subcommand)]
        subcommand: TermCommands,
    },
    /// Governance domains (RFC 0315 §4): list, suggest from structure, add, remove, confirm
    Domain {
        #[command(subcommand)]
        subcommand: DomainCommands,
    },
    /// One asset's page: description, columns, lineage, review and sign-offs, evidence. By qualified name or id;
    /// the same answer as the MCP tool `ekos_govern_asset`. No model call
    Asset {
        /// A qualified name (`<system>/<schema>.<table>`, `lakehouse/silver/<model>`, …) or an asset id
        name: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ProductCommands {
    /// Every product with its status, quality and what publication still needs; marts with an approved
    /// specification that have no product yet are listed as proposals. No model call
    List {
        #[arg(long)]
        json: bool,
    },
    /// The product page: purpose, terms, contents, quality, what it reads, approvals, freshness, access, versions
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Write the draft, or a new version (an edit of a published product leaves it changed)
    Add {
        name: String,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        domain: Option<String>,
        /// How a consumer gets access, in the owner's words
        #[arg(long)]
        access: Option<String>,
        /// A glossary term, `<domain>/<name>`; repeatable
        #[arg(long = "term")]
        terms: Vec<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Publish (the product's owner only, a person only)
    Publish {
        name: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum PolicyCommands {
    /// Every policy with its status (draft, approved, changed, expired, withdrawn). No model call
    List {
        #[arg(long)]
        json: bool,
    },
    /// RFC 0318 §5 (P6.17): the approved, unexpired policies compiled with the catalog's labels — what each
    /// enforcement point (the SQL endpoint, Superset) applies. Deny by default for labelled columns. No model call
    Compile {
        /// The day expiry is decided against (`YYYY-MM-DD`; default today)
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One policy: as written, status, owners, who may approve it, problems, versions, audit trail
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Write a draft or a new version (an owner of the target): from a YAML file as RFC 0318 §5 writes it, or flags
    Add {
        name: Option<String>,
        #[arg(long)]
        file: Option<std::path::PathBuf>,
        /// `product:<name>`, `asset:<qualified name>`, `label:<name>`, `domain:<name>`
        #[arg(long)]
        on: Option<String>,
        /// `group:<name>`, `role:<viewer|operator|reviewer|admin>`, `person:<identity>`
        #[arg(long)]
        to: Option<String>,
        /// One SQL expression over the target table's columns
        #[arg(long)]
        row_filter: Option<String>,
        /// `<label or column>=<null|hash|partial|none>`; repeatable
        #[arg(long = "mask")]
        masks: Vec<String>,
        #[arg(long)]
        min_group_size: Option<u32>,
        /// `YYYY-MM-DD`
        #[arg(long)]
        expires: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Approve the policy as it is now (a person who wrote no version since the last approval)
    Approve {
        name: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// End a policy, with the reason (an owner of its target, a person)
    Withdraw {
        name: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum RequestCommands {
    /// Ask for read access to a product, an asset or a domain, with the purpose and for how many days
    Raise {
        /// `product:<name>`, `asset:<qualified name>`, `domain:<name>`
        #[arg(long)]
        on: String,
        #[arg(long)]
        purpose: String,
        #[arg(long, default_value_t = 30)]
        days: u32,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Requests, newest first. No model call
    List {
        /// requested, approved, refused, expired
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        requester: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One request with who may decide it and its audit trail
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Approve (the target's owner, a person): writes a time-bound grant policy for the requester
    Approve {
        id: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Refuse, with the reason (the target's owner, a person)
    Refuse {
        id: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum LabelCommands {
    /// Every labelled column: state (applied, confirmed, downgraded), own or propagated with its path, and where
    /// propagation stopped and why. No model call
    List {
        #[arg(long)]
        label: Option<String>,
        /// applied, confirmed, downgraded
        #[arg(long)]
        state: Option<String>,
        /// own, propagated
        #[arg(long)]
        origin: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// The labels and their sensitivity levels
    Taxonomy {
        #[arg(long)]
        json: bool,
    },
    /// Confirm a label on a column (a person only)
    Confirm {
        /// The column: `<table's qualified name>.<column>`
        column: String,
        label: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Take a label off a column, with the reason (a person only); propagation stops there
    Downgrade {
        column: String,
        label: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum TermCommands {
    /// Terms with their status (draft, approved, changed, deprecated). No model call
    List {
        #[arg(long)]
        domain: Option<String>,
        #[arg(long)]
        status: Option<String>,
        /// Text in the name, a synonym or the definition
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One term: definition, links, what a change to it affects, its versions. No model call
    Show {
        /// `<domain>/<name>`
        term: String,
        #[arg(long)]
        json: bool,
    },
    /// Draft terms from business meanings (RFC 0170), for a person to add. No model call
    Propose {
        #[arg(long)]
        json: bool,
    },
    /// A draft term, or a new version of one: definition, synonyms, parent, owner, links to assets
    Add {
        /// `<domain>/<name>`
        term: String,
        #[arg(long)]
        definition: Option<String>,
        #[arg(long = "synonym")]
        synonyms: Vec<String>,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        /// An asset's qualified name; repeatable
        #[arg(long = "link")]
        links: Vec<String>,
        /// A business meaning's id: fills the definition, links and source not given
        #[arg(long = "from-concept")]
        from_concept: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Approve a term as it is now (its owner or a domain owner; a person only)
    Approve {
        term: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Deprecate a term (its owner or a domain owner; a person only)
    Deprecate {
        term: String,
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum DomainCommands {
    /// Every domain with its state (proposed, confirmed, stale), owners, stewards, rules and asset counts, and how
    /// many assets no domain takes. No model call
    List {
        #[arg(long)]
        json: bool,
    },
    /// Domains proposed from structure (code modules, table-name prefixes), for an admin to create. No model call
    Suggest {
        #[arg(long)]
        json: bool,
    },
    /// Create a domain, or add owners, stewards and membership rules to it. Rules: `name:<glob>`,
    /// `qualified:<glob>`, `system:<name>`, `layer:<layer>`
    Add {
        name: String,
        #[arg(long)]
        description: Option<String>,
        /// An identity (OIDC subject or group name); repeatable
        #[arg(long = "owner")]
        owners: Vec<String>,
        #[arg(long = "steward")]
        stewards: Vec<String>,
        #[arg(long = "rule")]
        rules: Vec<String>,
        /// Who makes the change
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Take rules, owners or stewards off a domain
    Remove {
        name: String,
        #[arg(long = "owner")]
        owners: Vec<String>,
        #[arg(long = "steward")]
        stewards: Vec<String>,
        #[arg(long = "rule")]
        rules: Vec<String>,
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// The domain's owner confirms its membership as the rules and owners are now (a person only)
    Confirm {
        name: String,
        /// The owner confirming
        #[arg(long = "as")]
        by: Option<String>,
    },
}

#[derive(Subcommand)]
enum CheckCommands {
    /// Where recovered logic assumes something the data contradicts (RFC 0254 §3.4): CASE
    /// branches that miss values, dead branches, constants outside the data's range, lookups on a
    /// non-unique key, joins that drop NULL rows, conversions that fail on some values.
    /// Recomputed from the ledger and the latest `ekos profile run`
    CodeVsData {
        #[arg(long)]
        json: bool,
        /// Print the expected row-count deltas instead (RFC 0228's reconciliation input): the
        /// decided findings where a person said the code drops those rows on purpose
        #[arg(long)]
        expectations: bool,
    },
    /// References that resolve to nothing or to several objects — code, ETL and dbt into a
    /// schema, SQL routines and views to tables — with evidence, confidence and a fingerprint
    Refs {
        /// Which references: cross-system (code/ETL/dbt → schema), code (within one system), all
        #[arg(long, value_enum, default_value = "all")]
        scope: crate::commands::check::Scope,
        /// Hide findings below this confidence (0–1; default `[xref] min-confidence`)
        #[arg(long)]
        min_confidence: Option<f64>,
        #[arg(long, value_enum, default_value = "table")]
        format: crate::commands::check::Format,
        /// Exit 1 when a shown finding is at or above this severity: error or warning
        #[arg(long, value_parser = parse_fail_on)]
        fail_on: Option<ekos_semantic::xref::Severity>,
        /// Show only findings new since this: an RFC 3339 ledger time, or a `--format json` report file
        #[arg(long)]
        baseline: Option<String>,
        /// Also list the findings `xref-ignore.toml` suppresses, with their reasons
        #[arg(long)]
        show_suppressed: bool,
        /// Also list UnreachableSymbol / DynamicReferenceUnknown findings (always counted in the
        /// metrics; hidden by default because a dynamic estate yields one per routine)
        #[arg(long)]
        reachability: bool,
        /// Report what the last `ekos commit` recorded in the integrity index instead of
        /// recomputing from the ledger (fast; what the console reads)
        #[arg(long)]
        from_index: bool,
    },
    /// Ask the configured model to suggest the target of an ambiguous reference, or the caller of
    /// a routine nothing provably reaches — labelled suggestions, never findings or facts
    Explain {
        /// Only these findings (fingerprint, or a unique prefix); default every eligible one
        #[arg(long)]
        fingerprint: Vec<String>,
        /// At most this many model calls
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// Allow a model that is not a local Ollama one (the call may be billed)
        #[arg(long)]
        allow_metered: bool,
        #[arg(long)]
        json: bool,
    },
}

fn parse_fail_on(s: &str) -> std::result::Result<ekos_semantic::xref::Severity, String> {
    match ekos_semantic::xref::Severity::parse(s) {
        Some(ekos_semantic::xref::Severity::Info) | None => {
            Err(format!("`{s}`: expected error or warning"))
        }
        Some(sev) => Ok(sev),
    }
}

#[derive(Subcommand)]
enum ConflictsCommands {
    /// The current conflicts: duplicate definitions, merge losses, label mismatches, code ↔ database
    List {
        /// Only one status: open, resolved or dismissed
        #[arg(long)]
        status: Option<String>,
        /// Only one type: duplicate_definition, merge_loss, label_mismatch, doc_vs_data, or (RFC 0211)
        /// model_table_missing, table_without_model, model_column_missing, mandatory_but_nullable,
        /// routine_text_differs, or (RFC 0245) ossie_vs_schema
        #[arg(long = "type")]
        conflict_type: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One conflict with every claim's file and line
    Show {
        /// The conflict's name (`subject.attribute`) or id
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// Decide a conflict (human-only; never via MCP): which claim is right, or both are
    Resolve {
        /// The conflict's name (`subject.attribute`) or id
        target: String,
        /// The 1-based number of the right claim, as `show` lists them
        #[arg(
            long,
            conflicts_with = "both_valid",
            required_unless_present = "both_valid"
        )]
        pick: Option<usize>,
        /// Both claims are valid (needs --note)
        #[arg(long)]
        both_valid: bool,
        /// Who is deciding (default: $USER)
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum SemanticsCommands {
    /// List the current concepts, enum meanings, constraints, gaps and rationale links — every one
    /// a hypothesis recovered from code traces, never a confirmed definition
    List {
        /// Only one kind: concept, enum, constraint, gap, conflict or rationale
        #[arg(long)]
        kind: Option<String>,
        /// Only one status: hypothesis, confirmed, rejected or needs_review
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Confirm a hypothesis as a correct business definition (human-only; never via MCP)
    Confirm {
        /// The items' names or ids — several are confirmed together, all or nothing
        #[arg(required = true)]
        targets: Vec<String>,
        /// Who is confirming (default: $USER)
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Reject a hypothesis (a reason is required)
    Reject {
        /// The items' names or ids — several are rejected together (one note), all or nothing
        #[arg(required = true)]
        targets: Vec<String>,
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Confirm with corrections: a better name, a description, or a code's label
    Edit {
        target: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// For a coded value (EnumMeaning)
        #[arg(long)]
        label: Option<String>,
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// One item with its evidence (path:line) and links
    Show {
        /// The item's name or id
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// The gap report: coded values no source explains, concepts nobody documented
    Gaps {
        #[arg(long)]
        json: bool,
    },
    /// A blank gold set for a domain expert — the workspace's tables and columns only, never EKOS's
    /// hypotheses — to be filled in before anyone looks at EKOS's output
    GoldTemplate {
        /// Only these tables (default: all)
        #[arg(long, value_delimiter = ',')]
        tables: Vec<String>,
        /// Write here instead of stdout
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Score the recovered semantics against an expert-written gold set (YAML)
    Eval {
        /// The gold-set file
        #[arg(long)]
        gold: std::path::PathBuf,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ExportCommands {
    /// A draft LinkML schema of the business-semantics items (RFC 0170). Hypotheses are left out
    /// unless asked for: the default is `--status confirmed`
    Linkml {
        #[arg(long, value_enum, default_value = "confirmed")]
        status: crate::commands::export::StatusFilter,
        /// Write here instead of stdout
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Schema name (default: the workspace directory's name)
        #[arg(long)]
        name: Option<String>,
        /// Print the schema as JSON instead of YAML
        #[arg(long)]
        json: bool,
    },
    /// The compiled schema as an Apache Ossie semantic model (RFC 0245): tables and views as
    /// datasets, keys, foreign keys as relationships, business meanings in `ai_context` (by
    /// `--status`), and the metrics of Ossie files ingested from the sources
    Ossie {
        /// Which business meanings to include (tables are observed facts, always included)
        #[arg(long, value_enum, default_value = "confirmed")]
        status: crate::commands::export::StatusFilter,
        /// Write here instead of stdout (`.json` writes JSON)
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Model name (default: the workspace directory's name)
        #[arg(long)]
        name: Option<String>,
        /// JSON instead of YAML
        #[arg(long)]
        json: bool,
        /// Only tables of this `[[databases]]` name
        #[arg(long)]
        database: Option<String>,
        /// Only tables of this `[[sources]]` name
        #[arg(long)]
        source: Option<String>,
    },
    /// The project's Apache Ossie models as a dbt semantic layer (RFC 0246): MetricFlow
    /// `semantic_models:` and `metrics:`, key tests, and what could not be expressed
    DbtSemantic {
        /// The directory to write `semantic_models.yml`, `models.yml` and `skipped.md` to
        #[arg(long)]
        out: std::path::PathBuf,
        /// Also write a daily `metricflow_time_spine` model (MetricFlow needs one; a project
        /// already on the semantic layer has it)
        #[arg(long)]
        with_time_spine: bool,
    },
    /// The ledger as an RDF 1.1 dataset (RFC 0270): objects, relationships and their evidence
    /// as N-Quads, TriG, JSON-LD or Turtle. What is pending review is written only with
    /// `--include claims`, in its own graph and never as a plain edge
    Rdf {
        /// nquads (default), trig, jsonld or turtle; taken from the extension of --out when not
        /// given. Turtle has no named graphs and holds the facts alone
        #[arg(long, value_name = "FORMAT")]
        format: Option<String>,
        /// Write here instead of stdout
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// The ledger as it stood at this RFC 3339 instant. Default: now
        #[arg(long = "as-of", value_name = "RFC3339")]
        as_of: Option<String>,
        /// The optional graphs to write, comma-separated: `provenance` (evidence records),
        /// `claims` (what is pending review), or `none`. Default: `[rdf] include`, else
        /// `provenance`
        #[arg(long, value_delimiter = ',', value_name = "GRAPHS")]
        include: Option<Vec<String>>,
        /// Only objects of these kinds (comma-separated). Default: every kind
        #[arg(long, value_delimiter = ',', value_name = "KINDS")]
        kinds: Vec<String>,
        /// Only relationships of these kinds (comma-separated). Default: every kind
        #[arg(long = "rel-kinds", value_delimiter = ',', value_name = "KINDS")]
        rel_kinds: Vec<String>,
        /// Name things under this IRI (`<base>object/<id>`, …) instead of `urn:uuid:<id>`.
        /// Must end in `/` or `#`. Default: `[rdf] base-iri`
        #[arg(long = "base-iri", value_name = "IRI")]
        base_iri: Option<String>,
        /// Print the vocabulary (`ekos.ttl`) instead of an export; reads no ledger
        #[arg(long)]
        vocabulary: bool,
    },
}

#[derive(Subcommand)]
enum ImportCommands {
    /// Turn edits to an exported LinkML schema into review decisions — renames, descriptions,
    /// labels, `ekos_status: confirmed|rejected`. Human-only; all or nothing
    Linkml {
        /// The edited schema (from `ekos export linkml`)
        file: std::path::PathBuf,
        /// Show the decisions without writing them
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
        /// Who is reviewing (default: $USER)
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Turn edits to an exported Apache Ossie model into review decisions (RFC 0245): the
    /// `status`/`name`/`description`/`label`/`note` of the `concepts` and `enum_meanings` in its
    /// EKOS extensions. Human-only; all or nothing
    Ossie {
        /// The edited model (from `ekos export ossie`)
        file: std::path::PathBuf,
        /// Show the decisions without writing them
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
        /// Who is reviewing (default: $USER)
        #[arg(long = "as")]
        by: Option<String>,
    },
    /// Read OpenLineage run events another tool emitted (RFC 0317 §5): a JSON event, an array, or one per line.
    /// Runs are recorded; their datasets become imported lineage, proposals that never replace compiled edges.
    /// Only names and counts are kept: facets with values are dropped and named
    Openlineage {
        file: std::path::PathBuf,
        /// Show what would be recorded without writing it
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum IdentityCommands {
    /// Scan the ledger for candidate cross-system matches (e.g. Informix
    /// `cust_mstr` vs. Postgres `customers`); written as unconfirmed until
    /// reviewed via the ekos_identity_review MCP tool.
    Scan,
}

#[derive(Subcommand)]
enum TreasuryCommands {
    /// Score committed `TreasuryPayment` objects against `GovernanceProposal` objects and write
    /// each candidate as an `unconfirmed` `AuthorizedBy` relationship, then list the payments with
    /// no candidate approval. Never confirms anything — a person reviews with `ekos treasury
    /// confirm|reject`.
    Scan,
    /// Confirm that a payment was authorized by a proposal (an `AuthorizedBy` candidate).
    /// Human-only: no MCP tool can do this.
    Confirm {
        /// The `AuthorizedBy` relationship id
        relationship_id: String,
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Reject an `AuthorizedBy` candidate (a reason is required). Human-only.
    Reject {
        /// The `AuthorizedBy` relationship id
        relationship_id: String,
        #[arg(long = "as")]
        by: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum BranchCommands {
    /// Create a new branch as a snapshot of the current ledger
    Create { name: String },
    /// List all branches
    List,
    /// Merge a branch's objects/relationships into the main ledger
    Merge { name: String },
    /// Delete a branch
    Delete { name: String },
}

#[derive(Subcommand)]
enum LlmCommands {
    /// Each task's provider, models (fallbacks after the first), wire format and price
    Routes {
        #[arg(long)]
        json: bool,
    },
    /// Calls that reached a model (not disk-cache hits): tokens and cost by task and model
    Usage {
        /// Only calls at or after this time (RFC 3339 or YYYY-MM-DD)
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Send one tiny request per model (a few tokens each, uncached) and report which answer
    Probe {
        /// The task whose route (provider, host, key) to probe through; default `[llm]`
        #[arg(long)]
        task: Option<String>,
        /// Models to try, comma-separated; default every model any route names
        #[arg(long, value_delimiter = ',')]
        models: Vec<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum LedgerCommands {
    /// Show ledger entry count and object count
    Status {
        /// Also report per-component storage sizes (RFC 0015)
        #[arg(long)]
        storage: bool,
        /// Emit a single machine-readable JSON object instead of the text report (RFC 0127 R2)
        #[arg(long)]
        json: bool,
    },
    /// Migrate the ledger: v2 compact format (RFC 0015), or --v3 for the
    /// fact engine (RFC 0016)
    Migrate {
        /// Migrate to the RFC 0016 fact-segment engine
        #[arg(long)]
        v3: bool,
    },
    /// Verify every sealed segment's integrity and self-heal any torn active-segment tail or
    /// stale index runs (RFC 0105 Phase 2). Fact engine (RFC 0016) only.
    Repair,
    /// Cumulative object/relationship counts bucketed over time — the growth timeline behind the
    /// web console dashboard (RFC 0129 R6). Output is always JSON.
    Timeline {
        /// Accepted for parity with `status --json` / `doctor --json`; output is JSON regardless
        #[arg(long)]
        json: bool,
        /// Bucket granularity: `day` (default), `week`, or `month`
        #[arg(long, default_value = "day")]
        bucket: String,
        /// Only include buckets at or after this RFC 3339 timestamp
        #[arg(long)]
        since: Option<String>,
    },
    /// Write history of one object/relationship with per-write provenance — which run and
    /// pipeline stage produced each version, and the artifact it came from (RFC 0135 Part B).
    Audit {
        /// Object or relationship id (UUID) — from `ekos query`, `ekos_search`, or a graph node
        id: String,
        /// Emit JSON instead of the text table
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ConfigCommands {
    /// Parse `ekos.toml` and report syntax errors plus `[observe]` mistakes (RFC 0130 R7)
    Validate {
        /// Emit one machine-readable JSON object instead of the text summary
        #[arg(long)]
        json: bool,
        /// Validate this file instead of the workspace's `ekos.toml` — for editors checking
        /// unsaved text. `[observe]` paths are still resolved against the workspace root.
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Count what `ekos build` would observe under `[observe] paths` / `ignore-patterns`, without
    /// reading or compiling anything (RFC 0130 R8)
    PreviewScan {
        /// Emit one machine-readable JSON object instead of the text summary
        #[arg(long)]
        json: bool,
        /// Stop the walk after this many files and set `truncated: true`
        #[arg(long, default_value_t = 200_000)]
        max_files: usize,
    },
    /// The JSON schema of `ekos.toml`: every section and setting, its type, default and
    /// description — what the web console builds its settings forms from (RFC 0186)
    Schema {
        /// Print JSON (the only format)
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum QueryCommands {
    /// Retrieve an object by ID
    Object {
        id: String,
        #[arg(long, default_value = "pretty")]
        format: String,
    },
    /// Full-text search over object names
    Find {
        query: String,
        /// Print the compiled query plan (RFC 0124) — how the text is classified
        /// and routed — before the results.
        #[arg(long)]
        explain: bool,
        /// Retrieval mode (RFC 0125): `lexical` (BM25, default), `vector`
        /// (semantic only — needs `[embeddings]`), or `hybrid` (both, fused).
        #[arg(long, default_value = "lexical")]
        mode: String,
    },
    /// BFS neighbourhood graph up to --depth hops
    Neighbourhood {
        id: String,
        #[arg(long, default_value = "1")]
        depth: u32,
    },
}

/// Resolve which `ekos.toml` to load. Precedence: explicit `--config`, then `EKOS_CONFIG`, then
/// — for `ekos mcp serve` only — the `--workspace <dir>` flag's or `EKOS_WORKSPACE`'s `ekos.toml`
/// (agent hosts spawn the server from an arbitrary cwd, so the workspace's own config must follow
/// it — otherwise a `[storage.partition]`/`[storage.distributed]` workspace opens with the wrong
/// routing config and every tool call fails), then `./ekos.toml`.
fn resolve_config_path(
    explicit: Option<PathBuf>,
    env_config: Option<PathBuf>,
    is_mcp: bool,
    mcp_workspace: Option<&std::path::Path>,
    env_workspace: Option<&std::path::Path>,
) -> PathBuf {
    explicit
        .or(env_config)
        .or_else(|| {
            is_mcp
                .then(|| mcp_workspace.or(env_workspace).map(|w| w.join("ekos.toml")))
                .flatten()
        })
        .unwrap_or_else(|| PathBuf::from("ekos.toml"))
}

/// RFC 0181: load the read scope the process was started with into the config, from where every
/// store the command opens picks it up.
///
/// Only commands that read knowledge solely through the store accept one. Any other command also
/// reads files beside the ledger (the freshness report, conflict counts, the source tree itself)
/// which no store wrapper filters, so a scope there would be a promise the command cannot keep.
fn with_read_scope(
    mut config: ekos_compiler_core::EkosConfig,
    command: &Commands,
    file: Option<PathBuf>,
    invoked_from: &std::path::Path,
) -> Result<ekos_compiler_core::EkosConfig> {
    let Some(file) = file else {
        return Ok(config);
    };
    if !matches!(
        command,
        Commands::Mcp { .. }
            | Commands::Ekl { .. }
            | Commands::Query { .. }
            | Commands::Sparql { .. }
            | Commands::Export {
                subcommand: ExportCommands::Rdf { .. }
            }
    ) {
        bail!(
            "--read-scope applies to `ekos mcp serve`, `ekos ekl`, `ekos query`, `ekos sparql` \
             and `ekos export rdf` only: other \
             commands read more than the ledger, and a scope could not be enforced on them"
        );
    }
    let path = invoked_from.join(file);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("reading the read scope {}", path.display()))?;
    // Parsed here so a bad scope stops the command before anything is read.
    ekos_ledger::scope::ReadScope::from_json(&text)
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    config.read_scope = Some(text);
    Ok(config)
}

/// RFC 0178: what cannot be combined with `--project`. Each would point the command at a second
/// config or workspace, or write a config into the source tree.
fn refuse_with_project(
    command: &Commands,
    explicit_config: bool,
    mcp_workspace: &Option<PathBuf>,
) -> Result<()> {
    if explicit_config {
        bail!("--config cannot be combined with --project: a project has its own ekos.toml");
    }
    if mcp_workspace.is_some() {
        bail!("--workspace cannot be combined with --project");
    }
    if matches!(command, Commands::Init { .. }) {
        bail!(
            "`ekos init` writes ekos.toml into the current directory. A project's config is \
             created by `ekos project add <name> --source <dir>`"
        );
    }
    Ok(())
}

fn dispatch_source(
    subcommand: SourceCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    config_path: &std::path::Path,
    invoked_from: &std::path::Path,
) -> Result<()> {
    use crate::commands::source;
    match subcommand {
        SourceCommands::Add { name, path, kind } => {
            let kind = kind.as_deref().map(source::parse_kind).transpose()?;
            let objects =
                crate::commands::store::open_store_read_only(config, cwd)?.object_count()?;
            let path = invoked_from.join(path);
            source::add(config_path, config, cwd, objects, &name, &path, kind)
        }
        SourceCommands::List { json } => source::list(config, cwd, json),
        SourceCommands::Remove { name } => source::remove(config_path, &name),
    }
}

fn dispatch_project(
    subcommand: ProjectCommands,
    home_dir: &std::path::Path,
    tenant: Option<String>,
) -> Result<()> {
    use crate::commands::project;
    let tenant = tenant
        .or_else(|| std::env::var("EKOS_TENANT").ok())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| crate::home::DEFAULT_TENANT.to_string());
    let at = |name: &str| crate::home::location(home_dir, &tenant, name);
    match subcommand {
        ProjectCommands::Add {
            name,
            source,
            detect,
        } => {
            let sources = source
                .iter()
                .map(|s| crate::commands::source::parse_spec(s))
                .collect::<Result<Vec<_>>>()?;
            project::add(&at(&name)?, &sources, detect)
        }
        ProjectCommands::List { json } => project::list(home_dir, json),
        ProjectCommands::Show { name, json } => project::show(&at(&name)?, json),
        ProjectCommands::Remove { name, purge, yes } => {
            project::remove(&at(&name)?, purge, yes, chrono::Utc::now()).map(|_| ())
        }
    }
}

/// True for subcommands whose stdout is a single machine-readable document (JSON / NDJSON) that a
/// program parses — their logs must go to stderr so nothing interleaves. Kept in sync with the
/// `--json` flags on these subcommands and with `graph export` (always machine output).
fn emits_machine_output(command: &Commands) -> bool {
    match command {
        Commands::Status { json, .. }
        | Commands::Doctor { json }
        | Commands::Ekl { json, .. }
        | Commands::Coverage { json, .. }
        | Commands::Freshness { json, .. } => *json,
        Commands::Transformation {
            subcommand:
                TransformationCommands::Graph { json, .. } | TransformationCommands::List { json, .. },
        } => *json,
        // RFC 0270: without --out the answer itself goes to stdout.
        Commands::Sparql { out, .. } => out.is_none(),
        // RFC 0270: without --out the dataset itself goes to stdout.
        Commands::Export {
            subcommand: ExportCommands::Rdf { out, .. },
        } => out.is_none(),
        Commands::Check {
            subcommand: CheckCommands::Refs { format, .. },
        } => *format != crate::commands::check::Format::Table,
        Commands::Check {
            subcommand: CheckCommands::Explain { json, .. } | CheckCommands::CodeVsData { json, .. },
        } => *json,
        Commands::Sql {
            subcommand:
                SqlCommands::Check { json, .. }
                | SqlCommands::Generate { json, .. }
                | SqlCommands::Examples { json, .. },
        } => *json,
        Commands::Talend {
            subcommand: TalendCommands::Assess { json, .. } | TalendCommands::Explain { json, .. },
        } => *json,
        Commands::Govern {
            subcommand:
                GovernCommands::Search { json, .. }
                | GovernCommands::Asset { json, .. }
                | GovernCommands::Domain {
                    subcommand: DomainCommands::List { json } | DomainCommands::Suggest { json },
                }
                | GovernCommands::Quality { json, .. }
                | GovernCommands::Health { json, .. }
                | GovernCommands::Audit { json, .. }
                | GovernCommands::Openlineage { json }
                | GovernCommands::Policy {
                    subcommand: PolicyCommands::List { json } | PolicyCommands::Show { json, .. },
                }
                | GovernCommands::Request {
                    subcommand:
                        RequestCommands::List { json, .. } | RequestCommands::Show { json, .. },
                }
                | GovernCommands::Home { json }
                | GovernCommands::Lineage { json, .. }
                | GovernCommands::Product {
                    subcommand: ProductCommands::List { json } | ProductCommands::Show { json, .. },
                }
                | GovernCommands::Label {
                    subcommand: LabelCommands::List { json, .. } | LabelCommands::Taxonomy { json },
                }
                | GovernCommands::Term {
                    subcommand:
                        TermCommands::List { json, .. }
                        | TermCommands::Show { json, .. }
                        | TermCommands::Propose { json },
                },
        } => *json,
        Commands::Llm { subcommand } => match subcommand {
            LlmCommands::Routes { json }
            | LlmCommands::Usage { json, .. }
            | LlmCommands::Probe { json, .. } => *json,
        },
        Commands::Graph {
            subcommand: GraphCommands::Export { .. },
        } => true,
        Commands::Ledger { subcommand } => matches!(
            subcommand,
            LedgerCommands::Status { json: true, .. }
                | LedgerCommands::Timeline { .. }
                | LedgerCommands::Audit { json: true, .. }
        ),
        Commands::Config { subcommand } => match subcommand {
            ConfigCommands::Validate { json, .. } => *json,
            ConfigCommands::PreviewScan { json, .. } => *json,
            ConfigCommands::Schema { .. } => true,
        },
        Commands::Eval { subcommand } => match subcommand {
            EvalCommands::Run { json, .. } => *json,
            EvalCommands::History { json, .. } => *json,
            EvalCommands::Regrade { json, .. } => *json,
            EvalCommands::Bench { subcommand } => match subcommand {
                BenchCommands::List { json, .. }
                | BenchCommands::Prepare { json, .. }
                | BenchCommands::Run { json, .. }
                | BenchCommands::Compare { json, .. }
                | BenchCommands::Checks { json, .. } => *json,
                BenchCommands::Export { .. } | BenchCommands::Context { .. } => false,
            },
            EvalCommands::Critic { subcommand } => match subcommand {
                CriticCommands::Report { json, .. } => *json,
                _ => false,
            },
        },
        _ => false,
    }
}

/// Parses the arguments against the built-in commands plus every extension's (RFC 0191). On a
/// usage error or `--help` it prints and exits, as `Cli::parse` does.
/// What `clap`'s own `exit` does for help, `--version` and usage errors, with the text in ASCII
/// on Windows (`crate::ascii`). Elsewhere it is `clap`'s `exit`, colours and all.
fn exit_for_clap(e: &clap::Error) -> ! {
    if !crate::ascii::active() {
        e.exit();
    }
    let text = e.render().to_string();
    if e.use_stderr() {
        eprint!("{text}");
    } else {
        print!("{text}");
    }
    std::process::exit(e.exit_code());
}

fn parse_cli<I, T>(extensions: &Extensions, args: I) -> Result<Cli>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let root = extensions.extend_cli(cli_command())?;
    let matches = match root.try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(e) => exit_for_clap(&e),
    };
    let mut command_path = Vec::new();
    let mut at = &matches;
    while let Some((name, sub)) = at.subcommand() {
        command_path.push(name.to_string());
        at = sub;
    }
    if let Some((name, sub)) = matches.subcommand()
        && extensions.command_owner(name).is_some()
    {
        return Ok(Cli {
            config: matches.get_one::<PathBuf>("config").cloned(),
            home: matches.get_one::<PathBuf>("home").cloned(),
            project: matches.get_one::<String>("project").cloned(),
            tenant: matches.get_one::<String>("tenant").cloned(),
            read_scope: matches.get_one::<PathBuf>("read_scope").cloned(),
            command: Commands::Extension {
                name: name.to_string(),
                matches: sub.clone(),
            },
            command_path,
        });
    }
    let mut cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    cli.command_path = command_path;
    Ok(cli)
}

/// The workspace's `ekos.toml` for `command`. A file that does not parse stops the command with
/// the file and the error: falling back to the defaults silently ran whole pipelines without the
/// project's databases or dialect rules (the warning went nowhere, logging starts after this).
/// `config validate`, `doctor` and `init` still run on a broken file — they are how it is
/// diagnosed or replaced — after saying so on stderr. Keys nothing reads are listed on stderr.
fn load_config(
    command: &Commands,
    path: &std::path::Path,
) -> Result<ekos_compiler_core::EkosConfig> {
    let tolerant = matches!(
        command,
        Commands::Config { .. } | Commands::Doctor { .. } | Commands::Init { .. }
    );
    match ekos_compiler_core::EkosConfig::load(path) {
        Ok((config, unknown)) => {
            for key in unknown {
                eprintln!(
                    "warning: {}: `{key}` is not a setting EKOS reads (a typo, or another \
                     version's key); ignored",
                    path.display()
                );
            }
            Ok(config)
        }
        Err(e) if tolerant => {
            eprintln!(
                "warning: {e}\nwarning: continuing with the default settings for this command"
            );
            Ok(ekos_compiler_core::EkosConfig::default())
        }
        Err(e) => Err(e),
    }
}

/// The whole `ekos` CLI: parses arguments and dispatches every command. The public binary calls
/// it with [`Extensions::none`]; an RFC 0149 build passes its own extensions, which then take
/// part in `build`/`recover`/`commit`, the MCP server, `architecture investigate` and the
/// cluster compile worker.
pub async fn main_with(extensions: Extensions) -> Result<()> {
    main_with_args(extensions, std::env::args_os()).await
}

/// [`main_with`] with explicit arguments (the first is the program name), for tests.
pub async fn main_with_args<I, T>(extensions: Extensions, args: I) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = parse_cli(&extensions, args)?;

    let env_workspace = std::env::var_os("EKOS_WORKSPACE").map(PathBuf::from);
    let mcp_workspace_flag: Option<PathBuf> = match &cli.command {
        Commands::Mcp {
            subcommand: McpCommands::Serve { workspace, .. },
        } => workspace.clone(),
        _ => None,
    };
    // RFC 0178: the home, and the project a command selected in it, if any.
    let home_dir = crate::home::resolve_home(
        cli.home,
        std::env::var_os("EKOS_HOME").map(PathBuf::from),
        crate::home::user_home_from_env(),
    );
    let tenant_flag = cli.tenant;
    let command = match cli.command {
        Commands::Config {
            subcommand: ConfigCommands::Schema { .. },
        } => {
            let schema = schemars::schema_for!(ekos_compiler_core::EkosConfig);
            println!("{}", serde_json::to_string(&schema)?);
            return Ok(());
        }
        Commands::Project { subcommand } => {
            if cli.project.is_some() {
                bail!("`ekos project` takes the project name as an argument, not --project");
            }
            crate::commands::init_logging(&ekos_compiler_core::EkosConfig::default());
            return dispatch_project(subcommand, &home_dir?, tenant_flag);
        }
        Commands::Extensions { json: _ } => return print_extensions(&extensions),
        Commands::Catalogue { json: _ } => return print_catalogue(&extensions),
        Commands::Setup {
            answers,
            dry_run,
            no_browser,
            port,
        } => {
            return run_setup(home_dir?, answers, dry_run, no_browser, port).await;
        }
        Commands::Uninstall {
            purge,
            yes,
            ui,
            no_browser,
            port,
            detach,
        } => {
            return run_uninstall(home_dir?, purge, yes, ui, no_browser, port, detach).await;
        }
        Commands::Console { subcommand } => {
            if cli.project.is_some() {
                bail!("`ekos console` serves the whole home; --project does not apply");
            }
            return run_console(&home_dir?, subcommand);
        }
        Commands::Studio { subcommand } => {
            return run_studio(&home_dir?, cli.project.is_some(), &extensions, subcommand);
        }
        Commands::Home { subcommand } => {
            if cli.project.is_some() {
                bail!(
                    "`ekos home` works on the whole home; --tenant narrows it, --project does not"
                );
            }
            crate::commands::init_logging(&ekos_compiler_core::EkosConfig::default());
            return run_home(&home_dir?, tenant_flag.as_deref(), subcommand);
        }
        other => other,
    };
    let selected = match (cli.project, std::env::var("EKOS_PROJECT").ok()) {
        (None, None) if tenant_flag.is_none() => None,
        (project, env_project) => crate::home::select_project(
            &home_dir?,
            project,
            env_project,
            tenant_flag,
            std::env::var("EKOS_TENANT").ok(),
        )?,
    };

    // Where the command was typed: a path argument is relative to this, even after a project
    // moves the process into its sources.
    let invoked_from = std::env::current_dir()?;
    let (config, cwd, config_path, env_workspace) = match selected {
        Some(location) => {
            refuse_with_project(&command, cli.config.is_some(), &mcp_workspace_flag)?;
            let (config, root) = crate::home::load_project(&location)?;
            // Every relative path a command or the config names resolves in the sources.
            std::env::set_current_dir(&root)
                .with_context(|| format!("entering {}", root.display()))?;
            (config, root, location.config_path(), None)
        }
        None => {
            let config_path = resolve_config_path(
                cli.config,
                std::env::var_os("EKOS_CONFIG").map(PathBuf::from),
                matches!(command, Commands::Mcp { .. }),
                mcp_workspace_flag.as_deref(),
                env_workspace.as_deref(),
            );
            let config = load_config(&command, &config_path)?;
            (config, std::env::current_dir()?, config_path, env_workspace)
        }
    };

    let config = with_read_scope(
        config,
        &command,
        cli.read_scope
            .or_else(|| std::env::var_os("EKOS_READ_SCOPE").map(PathBuf::from)),
        &invoked_from,
    )?;

    // The MCP server owns stdout for protocol frames; the machine-readable `--json` / graph-export
    // commands own stdout for the document a consumer parses. Both send logs to stderr so nothing
    // interleaves with what a program reads (RFC 0127 R1/R2, RFC 0129 R5/R6).
    // RFC 0220: a pipeline command writes a structured run log; RFC 0218: so does every command
    // that changes something (catalogue class write, review, admin or external).
    let run_log = match pipeline_command_name(&command) {
        Some(name) => crate::run_log::for_command(name, &config, &cwd),
        None => {
            let path = cli.command_path.join(" ");
            let class = crate::commands::catalogue::class_for(&path, &extensions.command_classes());
            crate::run_log::for_class(&cli.command_path, class, &config, &cwd)
        }
    };
    if matches!(command, Commands::Mcp { .. }) {
        crate::commands::init_logging_stderr(&config);
    } else if emits_machine_output(&command) {
        crate::commands::init_logging_stderr_with(&config, run_log.as_ref());
    } else {
        crate::commands::init_logging_with(&config, run_log.as_ref());
    }

    let result = match command {
        Commands::Init {
            detect,
            dry_run,
            force,
        } => crate::commands::init::run_with_options(
            &config,
            &cwd,
            crate::commands::init::InitOptions {
                detect,
                dry_run,
                force,
            },
        ),
        Commands::Coverage {
            json,
            loss: true,
            fail_on_loss,
            ..
        } => crate::commands::coverage::run_loss(&config, &cwd, json, fail_on_loss),
        Commands::Coverage {
            json, strict, all, ..
        } => crate::commands::coverage::run(&config, &cwd, json, strict, all),
        Commands::Govern {
            subcommand:
                GovernCommands::Search {
                    q,
                    asset_type,
                    label,
                    owner,
                    quality,
                    state,
                    system,
                    layer,
                    domain,
                    limit,
                    json,
                },
        } => crate::commands::govern::search(
            &config,
            &cwd,
            serde_json::json!({ "q": q, "type": asset_type, "system": system, "layer": layer, "domain": domain,
                "label": label, "owner": owner, "quality": quality, "state": state, "limit": limit }),
            json,
        ),
        Commands::Govern {
            subcommand: GovernCommands::Asset { name, json },
        } => crate::commands::govern::asset(&config, &cwd, &name, json),
        Commands::Govern {
            subcommand:
                GovernCommands::Lineage {
                    name,
                    direction,
                    depth,
                    level,
                    json,
                },
        } => crate::commands::govern::lineage(
            &config,
            &cwd,
            &name,
            serde_json::json!({ "direction": direction, "depth": depth, "level": level }),
            json,
        ),
        Commands::Govern {
            subcommand: GovernCommands::Domain { subcommand },
        } => govern_domain(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Term { subcommand },
        } => govern_term(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Label { subcommand },
        } => govern_label(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Product { subcommand },
        } => govern_product(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Policy { subcommand },
        } => govern_policy(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Request { subcommand },
        } => govern_request(&config, &cwd, subcommand),
        Commands::Govern {
            subcommand: GovernCommands::Openlineage { json },
        } => crate::commands::openlineage::runs(&config, &cwd, json),
        Commands::Govern {
            subcommand:
                GovernCommands::Audit {
                    subject,
                    limit,
                    json,
                },
        } => crate::commands::govern_access::audit(
            &config,
            &cwd,
            serde_json::json!({ "subject": subject, "limit": limit }),
            json,
        ),
        Commands::Govern {
            subcommand: GovernCommands::Home { json },
        } => crate::commands::govern::home(&config, &cwd, json),
        Commands::Govern {
            subcommand:
                GovernCommands::Quality {
                    domain,
                    state,
                    band,
                    layer,
                    limit,
                    json,
                },
        } => crate::commands::govern::quality(
            &config,
            &cwd,
            serde_json::json!({ "domain": domain, "state": state, "band": band, "layer": layer, "limit": limit }),
            json,
        ),
        Commands::Govern {
            subcommand:
                GovernCommands::Health {
                    list,
                    domain,
                    limit,
                    json,
                },
        } => crate::commands::govern::health(
            &config,
            &cwd,
            serde_json::json!({ "list": list, "domain": domain, "limit": limit }),
            json,
        ),
        Commands::Talend {
            subcommand: TalendCommands::Assess { project, json, out },
        } => crate::commands::talend::assess(&config, &cwd, project.as_deref(), json, out.as_ref()),
        Commands::Talend {
            subcommand:
                TalendCommands::Explain {
                    job,
                    component,
                    talend_project,
                    json,
                },
        } => crate::commands::talend::explain(
            &config,
            &cwd,
            job.as_deref(),
            component.as_deref(),
            talend_project.as_deref(),
            json,
        ),
        Commands::Check { subcommand } => match subcommand {
            CheckCommands::CodeVsData { json, expectations } => {
                crate::commands::questions::check_code_vs_data(&config, &cwd, json, expectations)
            }
            CheckCommands::Explain {
                fingerprint,
                limit,
                allow_metered,
                json,
            } => {
                crate::commands::check::explain(
                    &config,
                    &cwd,
                    &fingerprint,
                    limit,
                    allow_metered,
                    json,
                )
                .await
            }
            CheckCommands::Refs {
                scope,
                min_confidence,
                format,
                fail_on,
                baseline,
                show_suppressed,
                reachability,
                from_index,
            } => crate::commands::check::refs(
                &config,
                &cwd,
                &crate::commands::check::RefsArgs {
                    scope,
                    min_confidence,
                    format,
                    fail_on,
                    baseline,
                    show_suppressed,
                    reachability,
                    from_index,
                },
            ),
        },
        Commands::Sql { subcommand } => match subcommand {
            SqlCommands::Check {
                file,
                dialect,
                database,
                sqlite,
                duckdb,
                allow_writable_role,
                json,
            } => crate::commands::sql_check::run(
                &config,
                &cwd,
                crate::commands::sql_check::CheckOpts {
                    file: file.as_ref(),
                    dialect: dialect.as_deref(),
                    database: database.as_deref(),
                    files: crate::commands::sql_check::LocalFiles {
                        sqlite: sqlite.as_deref(),
                        duckdb: duckdb.as_deref(),
                    },
                    allow_writable_role,
                    json,
                },
            ),
            SqlCommands::Generate {
                question,
                dialect,
                database,
                sqlite,
                duckdb,
                max_turns,
                max_tokens,
                allow_metered,
                allow_writable_role,
                json,
                save_as,
            } => {
                crate::commands::sql_check::generate(
                    &config,
                    &cwd,
                    crate::commands::sql_check::GenerateOpts {
                        question: &question,
                        dialect: dialect.as_deref(),
                        database: database.as_deref(),
                        files: crate::commands::sql_check::LocalFiles {
                            sqlite: sqlite.as_deref(),
                            duckdb: duckdb.as_deref(),
                        },
                        max_turns,
                        max_tokens,
                        allow_metered,
                        allow_writable_role,
                        json,
                        save_as: save_as.as_deref(),
                    },
                )
                .await
            }
            SqlCommands::Examples { table, json } => {
                crate::commands::sql_check::examples(&config, &cwd, table.as_deref(), json)
            }
        },
        Commands::Freshness { json, limit } => {
            crate::commands::freshness::run(&config, &cwd, json, limit)
        }
        Commands::Llm { subcommand } => match subcommand {
            LlmCommands::Routes { json } => crate::commands::llm::routes(&config, &cwd, json),
            LlmCommands::Usage { since, json } => {
                crate::commands::llm::usage(&config, &cwd, since.as_deref(), json)
            }
            LlmCommands::Probe { task, models, json } => {
                crate::commands::llm::probe(&config, &cwd, task.as_deref(), &models, json).await
            }
        },
        Commands::Build { source } => {
            crate::commands::build::run_selected(&config, &cwd, &extensions, source.as_deref())
                .await
        }
        Commands::Source { subcommand } => {
            dispatch_source(subcommand, &config, &cwd, &config_path, &invoked_from)
        }
        Commands::Profile { subcommand } => dispatch_profile(subcommand, &config, &cwd).await,
        Commands::Probe { spec, by } => crate::commands::probe::cli(&config, &cwd, &spec, &by),
        Commands::Questions { subcommand } => dispatch_questions(subcommand, &config, &cwd),
        Commands::Inbox { subcommand } => dispatch_inbox(subcommand, &config, &cwd).await,
        Commands::Testimony { subcommand } => dispatch_testimony(subcommand, &config, &cwd),
        Commands::Relationships { subcommand } => {
            dispatch_relationships(subcommand, &config, &cwd).await
        }
        Commands::Interaction { subcommand } => dispatch_interaction(subcommand, &config, &cwd),
        Commands::Database { subcommand } => {
            use crate::commands::database;
            match subcommand {
                DatabaseCommands::Add {
                    name,
                    kind,
                    connect,
                    user,
                    password_env,
                    path,
                    owners,
                    profile,
                    dictionary,
                } => database::add(
                    &config_path,
                    database::AddArgs {
                        name,
                        kind,
                        connect,
                        user,
                        password_env,
                        path,
                        owners,
                        profile,
                        dictionary,
                    },
                ),
                DatabaseCommands::List { json } => database::list(&config, json),
                DatabaseCommands::Test { name, json } => {
                    database::test(&config, &cwd, &name, json).await
                }
                DatabaseCommands::Remove { name } => database::remove(&config_path, &name),
            }
        }
        Commands::Recover { parallel } => {
            crate::commands::recover::run_with(&config, &cwd, parallel, &extensions).await
        }
        Commands::Resolve { force } => crate::commands::resolve::run(&config, &cwd, force),
        Commands::Conflicts { subcommand } => dispatch_conflicts(subcommand, &config, &cwd),
        Commands::Annotate { subcommand } => dispatch_annotate(subcommand, &config, &cwd),
        Commands::Transformation { subcommand } => {
            dispatch_transformation(subcommand, &config, &cwd)
        }
        Commands::Review { subcommand } => dispatch_review(subcommand, &config, &cwd),
        Commands::Signoff { subcommand } => dispatch_signoff(subcommand, &config, &cwd),
        Commands::Workflow {
            subcommand: WorkflowCommands::Status { json },
        } => crate::commands::workflow::status(&config, &cwd, &extensions, json),
        Commands::Semantics { subcommand } => dispatch_semantics(subcommand, &config, &cwd),
        Commands::Export { subcommand } => dispatch_export(subcommand, &config, &cwd),
        Commands::Import { subcommand } => dispatch_import(subcommand, &config, &cwd),
        Commands::Identity { subcommand } => dispatch_identity(subcommand, &config, &cwd),
        Commands::Treasury { subcommand } => dispatch_treasury(subcommand, &config, &cwd),
        Commands::Compile => crate::commands::compile::run(&config, &cwd).await,
        Commands::Commit { yes } => {
            crate::commands::commit::run_with(&config, &cwd, yes, &extensions).await
        }
        Commands::Ledger { subcommand } => dispatch_ledger(subcommand, &config, &cwd),
        Commands::Clean => crate::commands::clean::run(&config, &cwd),
        Commands::Doctor { json } => {
            crate::commands::doctor::run(&config, &cwd, &config_path, json)
        }
        Commands::Config { subcommand } => match subcommand {
            ConfigCommands::Validate { json, file } => {
                let target = file.as_deref().unwrap_or(&config_path);
                crate::commands::config::validate(&config, &cwd, target, json)
            }
            ConfigCommands::PreviewScan { json, max_files } => {
                crate::commands::config::preview_scan(&config, &cwd, max_files, json)
            }
            ConfigCommands::Schema { .. } => unreachable!("handled before a config is loaded"),
        },
        Commands::Status { storage, json } => {
            crate::commands::ledger::status(&config, &cwd, storage, json)
        }
        Commands::Query { subcommand } => dispatch_query(subcommand, &config, &cwd),
        Commands::Ask {
            question,
            json,
            stream,
            session,
            classic,
            explain,
        } => {
            crate::commands::ask::run(
                &config,
                &cwd,
                &question,
                crate::commands::ask::AskOpts {
                    json,
                    stream,
                    session: session.as_deref(),
                    classic,
                    explain,
                },
            )
            .await
        }
        Commands::ClickHouse { subcommand } => {
            dispatch_click_house(subcommand, &config, &cwd).await
        }
        Commands::Ekl { query, json } => crate::commands::ekl::run(&config, &cwd, &query, json),
        Commands::Sparql {
            query,
            file,
            format,
            out,
            as_of,
            include,
            base_iri,
            timeout,
            max_rows,
        } => crate::commands::sparql::run(
            &config,
            &cwd,
            &crate::commands::sparql::SparqlArgs {
                query,
                file,
                format,
                out,
                as_of,
                include,
                base_iri,
                timeout,
                max_rows,
            },
        ),
        Commands::Diff { from, to } => crate::commands::diff::run(&config, &cwd, from, to),
        Commands::Branch { subcommand } => dispatch_branch(subcommand, &config, &cwd),
        Commands::Mcp { subcommand } => match subcommand {
            McpCommands::Serve {
                workspace,
                tcp,
                http,
                http_allow_origin,
                token_file,
            } => {
                let workspace = workspace.or(env_workspace).unwrap_or_else(|| cwd.clone());
                // RFC 0128 §1.1: `--token-file` wins over `EKOS_MCP_TOKEN`; neither → no auth.
                let token = match token_file {
                    Some(path) => Some(
                        tokio::fs::read_to_string(&path)
                            .await
                            .with_context(|| format!("reading --token-file {}", path.display()))?
                            .trim()
                            .to_string(),
                    ),
                    None => std::env::var("EKOS_MCP_TOKEN")
                        .ok()
                        .filter(|t| !t.is_empty()),
                };
                crate::commands::mcp::run_with(
                    &config,
                    &workspace,
                    tcp.as_deref(),
                    http.as_deref(),
                    &http_allow_origin,
                    token,
                    &extensions,
                )
            }
        },
        Commands::Artifact { subcommand } => dispatch_artifact(subcommand, &config, &cwd),
        Commands::Coordinator { subcommand } => dispatch_coordinator(subcommand).await,
        Commands::CompileWorker { subcommand } => {
            dispatch_compile_worker(subcommand, &extensions).await
        }
        Commands::QueryWorker { subcommand } => dispatch_query_worker(subcommand).await,
        Commands::Marketing { subcommand } => dispatch_marketing(subcommand, &config, &cwd).await,
        Commands::Docs { subcommand } => dispatch_docs(subcommand, &config, &cwd).await,
        Commands::Graph { subcommand } => dispatch_graph(subcommand, &config, &cwd),
        Commands::Dbt { subcommand } => dispatch_dbt(subcommand, &config, &cwd).await,
        Commands::Architecture { subcommand } => {
            dispatch_architecture(subcommand, &config, &cwd, &extensions).await
        }
        Commands::Simulate {
            scenario,
            rounds,
            ledger,
            seed,
        } => crate::commands::simulate::run(&config, &cwd, &scenario, rounds, ledger, seed),
        Commands::Replay {
            scenario,
            round,
            ledger,
        } => crate::commands::replay::run(&config, &cwd, &scenario, round, ledger),
        Commands::Migrate { subcommand } => dispatch_migrate(subcommand, &config, &cwd).await,
        Commands::Session { subcommand } => dispatch_session(subcommand, &config, &cwd),
        Commands::Eval { subcommand } => dispatch_eval(subcommand, &config, &cwd).await,
        Commands::Extension { name, matches } => {
            let owner = extensions
                .command_owner(&name)
                .context("an extension command without its extension")?;
            let ctx = crate::extension::CommandContext {
                config: &config,
                cwd: &cwd,
                config_path: &config_path,
                invoked_from: &invoked_from,
                extensions: &extensions,
            };
            owner.run_command(&name, &matches, &ctx).await
        }
        Commands::Project { .. }
        | Commands::Home { .. }
        | Commands::Console { .. }
        | Commands::Studio { .. }
        | Commands::Setup { .. }
        | Commands::Uninstall { .. }
        | Commands::Catalogue { .. }
        | Commands::Extensions { .. } => {
            unreachable!("handled before a config is loaded")
        }
    };
    crate::run_log::finish(run_log.as_ref(), &result);
    result
}

/// The run-log name of a pipeline command (RFC 0220), `None` for every other command.
fn pipeline_command_name(command: &Commands) -> Option<&'static str> {
    match command {
        Commands::Build { .. } => Some("build"),
        Commands::Recover { .. } => Some("recover"),
        Commands::Resolve { .. } => Some("resolve"),
        Commands::Compile => Some("compile"),
        Commands::Commit { .. } => Some("commit"),
        _ => None,
    }
}

fn print_steps(steps: &[crate::commands::setup::Step]) {
    for s in steps {
        let mark = if s.ok { "ok  " } else { "FAIL" };
        if s.message.is_empty() {
            println!("{mark}  {}", s.action);
        } else {
            println!("{mark}  {} — {}", s.action, s.message);
        }
    }
}

/// `ekos setup`: the wizard, or `--answers` applied without one (RFC 0185 §3).
/// `ekos extensions --json`: every extension's console pages, checked against the catalogue.
fn print_extensions(extensions: &Extensions) -> Result<()> {
    let mut root = extensions.extend_cli(cli_command())?;
    root.build();
    let cat = crate::commands::catalogue::catalogue_with(&root, &extensions.command_classes());
    let out = crate::commands::extension_pages::describe(extensions, &cat)?;
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}

/// `ekos commands --json`: every command, its arguments and its class (RFC 0186).
fn print_catalogue(extensions: &Extensions) -> Result<()> {
    let mut root = extensions.extend_cli(cli_command())?;
    root.build();
    let out = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "commands": crate::commands::catalogue::catalogue_with(
            &root,
            &extensions.command_classes(),
        ),
    });
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}

/// `ekos uninstall` (RFC 0185 §4, RFC 0188): the page in the browser with `--ui`, else the steps
/// in the terminal.
async fn run_uninstall(
    home: std::path::PathBuf,
    purge: bool,
    yes: bool,
    ui: bool,
    no_browser: bool,
    port: u16,
    detach: bool,
) -> Result<()> {
    if ui {
        if detach {
            return crate::commands::console::detach_uninstall_page(&home, port);
        }
        let machine =
            crate::commands::setup::Machine::detect(&crate::commands::console::program_exe()?)?;
        let page = crate::commands::uninstall_server::UninstallPage::new(
            crate::commands::setup_server::new_token(),
            home,
            machine,
            std::sync::Arc::new(crate::commands::setup::RealEffects),
        );
        return crate::commands::uninstall_server::serve(page, port, !no_browser).await;
    }
    if purge && !yes {
        bail!("--purge deletes every project in the home; add --yes to confirm");
    }
    let machine =
        crate::commands::setup::Machine::detect(&crate::commands::console::program_exe()?)?;
    let steps = crate::commands::setup::uninstall(
        &home,
        purge,
        &machine,
        &crate::commands::setup::RealEffects,
    )?;
    print_steps(&steps);
    Ok(())
}

/// `ekos console …` (RFC 0185).
fn run_studio(
    home: &std::path::Path,
    with_project: bool,
    extensions: &crate::extension::Extensions,
    subcommand: StudioCommands,
) -> Result<()> {
    use crate::commands::studio;
    if with_project {
        bail!("`ekos studio` serves the whole home; --project does not apply");
    }
    match subcommand {
        StudioCommands::Init {
            answers,
            set,
            modules,
            profile,
            target,
            bi_port,
            dry_run,
            json,
        } => {
            let mut a: studio::StudioAnswers = match &answers {
                Some(p) => toml::from_str(
                    &std::fs::read_to_string(p)
                        .with_context(|| format!("reading {}", p.display()))?,
                )
                .with_context(|| format!("reading {}", p.display()))?,
                None => studio::StudioAnswers::default(),
            };
            if !modules.is_empty() {
                a.modules = modules;
            }
            if let Some(p) = profile {
                a.profile = p;
            }
            if let Some(t) = target {
                a.target = t;
            }
            if let Some(p) = bi_port {
                a.bi_port = p;
            }
            studio::run_init(home, &a, set.as_deref(), dry_run, json)
        }
        StudioCommands::Up { wait, json } => {
            studio::run_up(home, &studio::served_modules(extensions), wait, json)
        }
        StudioCommands::Status { json } => {
            studio::run_status(home, &studio::served_modules(extensions), json)
        }
        StudioCommands::Doctor { json } => studio::run_doctor(home, json),
        StudioCommands::Down { json } => studio::run_down(home, json),
        StudioCommands::Backup { json } => crate::commands::studio_upgrade::run_backup(home, json),
        StudioCommands::Restore { dir, wait, json } => {
            crate::commands::studio_upgrade::run_restore(
                home,
                &dir,
                &studio::served_modules(extensions),
                wait,
                json,
            )
        }
        StudioCommands::Upgrade {
            to,
            rehearse_rollback,
            wait,
            json,
        } => crate::commands::studio_upgrade::run_upgrade(
            home,
            to.as_deref(),
            &studio::served_modules(extensions),
            rehearse_rollback,
            wait,
            json,
        ),
    }
}

fn run_console(home: &std::path::Path, subcommand: ConsoleCommands) -> Result<()> {
    use crate::commands::console;
    match subcommand {
        ConsoleCommands::Run => console::run(home),
        ConsoleCommands::Start => console::start(home),
        ConsoleCommands::Stop { wait, force, json } => {
            let mode = if force {
                console::StopMode::Force
            } else if wait {
                console::StopMode::Wait
            } else {
                console::StopMode::Ask
            };
            console::stop(home, mode, json)
        }
        ConsoleCommands::Restart => console::restart(home),
        ConsoleCommands::Status { json } => console::status(home, json),
        ConsoleCommands::Open {
            no_browser,
            start,
            json,
        } => {
            if start {
                console::start(home)?;
            }
            console::open(home, no_browser, json)
        }
        ConsoleCommands::Logs { lines } => console::logs(home, lines),
    }
}

/// `ekos home backup|restore` (RFC 0183, RFC 0232).
fn run_home(home: &std::path::Path, tenant: Option<&str>, subcommand: HomeCommands) -> Result<()> {
    use crate::commands::home_backup;
    let invoked_from = std::env::current_dir()?;
    match subcommand {
        HomeCommands::Backup { out, to } => match to {
            Some(url) => home_backup::run_backup_to(home, tenant, &url),
            None => home_backup::run_backup(home, tenant, out.map(|o| invoked_from.join(o))),
        },
        HomeCommands::Restore {
            archive,
            from,
            force,
        } => match (archive, from) {
            (_, Some(url)) => home_backup::run_restore_from(home, &url, tenant, force),
            (Some(archive), None) => {
                home_backup::run_restore(home, &invoked_from.join(archive), tenant, force)
            }
            (None, None) => unreachable!("clap requires an archive or --from"),
        },
    }
}

async fn run_setup(
    home: std::path::PathBuf,
    answers: Option<std::path::PathBuf>,
    dry_run: bool,
    no_browser: bool,
    port: u16,
) -> Result<()> {
    use crate::commands::{setup, setup_server};
    let machine = setup::Machine::detect(&crate::commands::console::program_exe()?)?;
    let Some(file) = answers else {
        let wizard = setup_server::Wizard::new(setup_server::new_token(), machine, home);
        return setup_server::serve(wizard, port, !no_browser).await;
    };
    let text = tokio::fs::read_to_string(&file)
        .await
        .with_context(|| format!("reading {}", file.display()))?;
    let mut a: setup::Answers =
        toml::from_str(&text).with_context(|| format!("reading {}", file.display()))?;
    if a.home.trim().is_empty() {
        a.home = home.display().to_string();
    }
    let actions = setup::plan(&a, &machine)?;
    if dry_run {
        for action in &actions {
            println!("{}", action.describe());
        }
        return Ok(());
    }
    let steps = tokio::task::spawn_blocking(move || {
        setup::apply(&actions, &a, &machine, &setup::RealEffects)
    })
    .await??;
    print_steps(&steps);
    if steps.iter().any(|s| !s.ok) {
        bail!("setup stopped at a step that failed");
    }
    Ok(())
}

/// `ekos conflicts …`
fn dispatch_review(
    subcommand: ReviewCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::review;
    use ekos_semantic::review::Subject;
    use serde_json::json;
    match subcommand {
        ReviewCommands::List { json } => review::list(config, cwd, json),
        ReviewCommands::Show {
            subject,
            undecided,
            changed,
            limit,
            json,
        } => review::show(
            config,
            cwd,
            &subject,
            review::ShowFilter { undecided, changed },
            limit,
            json,
        ),
        ReviewCommands::Scope {
            tables,
            r#in,
            reason,
            by,
            ..
        } => {
            let d = json!({ "scope": if r#in { "in" } else { "out" } });
            review::decide(config, cwd, Subject::Scope, &tables, d, reason, by)
        }
        ReviewCommands::Pii {
            columns,
            confirm,
            mask,
            reason,
            by,
            ..
        } => {
            let d = if confirm {
                json!({ "pii": "confirm", "mask": mask })
            } else {
                json!({ "pii": "reject" })
            };
            review::decide(config, cwd, Subject::Pii, &columns, d, reason, by)
        }
        ReviewCommands::Identity {
            matches,
            confirm,
            reject: _,
            note,
            by,
        } => review::decide_identity(config, cwd, &matches, confirm, note, by),
        ReviewCommands::WriteBehaviour {
            tables,
            confirm,
            set,
            reason,
            by,
        } => {
            let d = if confirm {
                json!({ "behaviour": "confirm" })
            } else {
                json!({ "behaviour": "override", "fields": overrides(&set)? })
            };
            review::decide(config, cwd, Subject::WriteBehaviour, &tables, d, reason, by)
        }
        ReviewCommands::Relationships {
            candidates,
            confirm,
            reject,
            with_orphans,
            reason,
            by,
        } => {
            let v = match (confirm, reject, with_orphans) {
                (true, _, _) => "confirm",
                (_, true, _) => "reject",
                (_, _, true) => "confirm-with-orphans",
                _ => anyhow::bail!("pass --confirm, --reject or --confirm-with-orphans"),
            };
            let d = json!({ "relationship": v });
            review::decide(
                config,
                cwd,
                Subject::Relationships,
                &candidates,
                d,
                reason,
                by,
            )
        }
        ReviewCommands::Interaction {
            roles,
            confirm,
            reject,
            reason,
            by,
        } => {
            let v = match (confirm, reject) {
                (true, _) => "confirm",
                (_, true) => "reject",
                _ => anyhow::bail!("pass --confirm or --reject"),
            };
            review::decide(
                config,
                cwd,
                Subject::Interaction,
                &roles,
                json!({ "link": v }),
                reason,
                by,
            )
        }
    }
}

/// `--set field=value` pairs → the override's fields.
fn overrides(set: &[String]) -> Result<serde_json::Map<String, serde_json::Value>> {
    use serde_json::json;
    let mut out = serde_json::Map::new();
    for s in set {
        let (k, v) = s
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("--set takes field=value, got `{s}`"))?;
        let value = match k {
            "change_log" => json!(
                v.parse::<bool>()
                    .map_err(|_| anyhow::anyhow!("change_log is true or false"))?
            ),
            "delete_classes" => json!(
                v.split(',')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
            ),
            _ => json!(v),
        };
        out.insert(k.to_string(), value);
    }
    Ok(out)
}

fn dispatch_signoff(
    subcommand: SignoffCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::review;
    match subcommand {
        SignoffCommands::Show { subject, json } => {
            review::signoff_show(config, cwd, &subject, json)
        }
        SignoffCommands::Approve {
            subject,
            digest,
            note,
            by,
        } => review::approve(config, cwd, &subject, &digest, note, by),
        SignoffCommands::Revoke {
            subject,
            reason,
            by,
        } => review::revoke(config, cwd, &subject, &reason, by),
    }
}

fn dispatch_transformation(
    subcommand: TransformationCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::transformation;
    match subcommand {
        TransformationCommands::Graph {
            object,
            expand,
            json,
        } => transformation::graph(config, cwd, &object, expand.as_deref(), json),
        TransformationCommands::List {
            filter,
            limit,
            all,
            json,
        } => transformation::list(
            config,
            cwd,
            transformation::ListArgs {
                filter: filter.as_deref(),
                limit,
                all,
                json,
            },
        ),
    }
}

fn dispatch_annotate(
    subcommand: AnnotateCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::annotate;
    match subcommand {
        AnnotateCommands::Add {
            target,
            kind,
            text,
            rule,
            term,
            shared,
            by,
        } => annotate::add(
            config,
            cwd,
            &target,
            &kind,
            &text,
            rule.as_deref(),
            term,
            shared,
            by,
        ),
        AnnotateCommands::List { target, json } => {
            annotate::list(config, cwd, target.as_deref(), json)
        }
        AnnotateCommands::Show { id } => annotate::show(config, cwd, &id),
        AnnotateCommands::Withdraw { id, by } => annotate::withdraw(config, cwd, &id, by),
        AnnotateCommands::Resolve {
            rule,
            apply,
            json,
            by,
        } => annotate::resolve(config, cwd, &rule, apply, json, by),
        AnnotateCommands::Approve { id, by } => annotate::approve(config, cwd, &id, by),
        AnnotateCommands::Confirm { id, by } => annotate::confirm(config, cwd, &id, by),
    }
}

fn dispatch_conflicts(
    subcommand: ConflictsCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ConflictsCommands::List {
            status,
            conflict_type,
            json,
        } => crate::commands::conflicts::list(
            config,
            cwd,
            status.as_deref(),
            conflict_type.as_deref(),
            json,
        ),
        ConflictsCommands::Show { target, json } => {
            crate::commands::conflicts::show(config, cwd, &target, json)
        }
        ConflictsCommands::Resolve {
            target,
            pick,
            both_valid,
            by,
            note,
        } => {
            let decision = match (pick, both_valid) {
                (Some(n), false) => ekos_semantic::conflicts::Resolution::Pick(n),
                _ => ekos_semantic::conflicts::Resolution::BothValid,
            };
            crate::commands::conflicts::resolve(config, cwd, &target, decision, by, note)
        }
    }
}

/// `ekos semantics …`
fn dispatch_semantics(
    subcommand: SemanticsCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        SemanticsCommands::List { kind, status, json } => {
            crate::commands::semantics::list(config, cwd, kind.as_deref(), status.as_deref(), json)
        }
        SemanticsCommands::Confirm { targets, by, note } => {
            crate::commands::semantics::review_many(
                config,
                cwd,
                &targets,
                ekos_semantic::semantics_review::Decision::Confirm,
                by,
                note,
            )
        }
        SemanticsCommands::Reject { targets, by, note } => crate::commands::semantics::review_many(
            config,
            cwd,
            &targets,
            ekos_semantic::semantics_review::Decision::Reject,
            by,
            note,
        ),
        SemanticsCommands::Edit {
            target,
            name,
            description,
            label,
            by,
            note,
        } => crate::commands::semantics::review(
            config,
            cwd,
            &target,
            ekos_semantic::semantics_review::Decision::Edit {
                name,
                description,
                label,
            },
            by,
            note,
        ),
        SemanticsCommands::Show { target, json } => {
            crate::commands::semantics::show(config, cwd, &target, json)
        }
        SemanticsCommands::Gaps { json } => crate::commands::semantics::gaps(config, cwd, json),
        SemanticsCommands::GoldTemplate { tables, out } => {
            crate::commands::semantics::gold_template(config, cwd, &tables, out.as_deref())
        }
        SemanticsCommands::Eval { gold, json } => {
            crate::commands::semantics::eval(config, cwd, &gold, json)
        }
    }
}

/// `ekos export …`
fn dispatch_export(
    subcommand: ExportCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ExportCommands::Linkml {
            status,
            out,
            name,
            json,
        } => crate::commands::export::linkml(
            config,
            cwd,
            &crate::commands::export::LinkmlOptions {
                status,
                out,
                name,
                json,
            },
        ),
        ExportCommands::Ossie {
            status,
            out,
            name,
            json,
            database,
            source,
        } => crate::commands::export::ossie(
            config,
            cwd,
            &crate::commands::export::OssieOptions {
                status,
                out,
                name,
                json,
                database,
                source,
            },
        ),
        ExportCommands::DbtSemantic {
            out,
            with_time_spine,
        } => crate::commands::export::dbt_semantic(config, cwd, &out, with_time_spine),
        ExportCommands::Rdf {
            format,
            out,
            as_of,
            include,
            kinds,
            rel_kinds,
            base_iri,
            vocabulary,
        } => crate::commands::export_rdf::rdf(
            config,
            cwd,
            &crate::commands::export_rdf::RdfArgs {
                format,
                out,
                as_of,
                include,
                kinds,
                rel_kinds,
                base_iri,
                vocabulary,
            },
        ),
    }
}

/// `ekos import …`
fn dispatch_import(
    subcommand: ImportCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ImportCommands::Linkml {
            file,
            dry_run,
            json,
            by,
        } => crate::commands::import::linkml(
            config,
            cwd,
            &crate::commands::import::ImportOptions {
                file: &file,
                dry_run,
                json,
                by,
            },
        ),
        ImportCommands::Openlineage {
            file,
            dry_run,
            json,
        } => crate::commands::openlineage::import(config, cwd, &file, dry_run, json),
        ImportCommands::Ossie {
            file,
            dry_run,
            json,
            by,
        } => crate::commands::import::ossie(
            config,
            cwd,
            &crate::commands::import::ImportOptions {
                file: &file,
                dry_run,
                json,
                by,
            },
        ),
    }
}

/// `ekos identity …`
fn dispatch_identity(
    subcommand: IdentityCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        IdentityCommands::Scan => crate::commands::identity::scan(config, cwd),
    }
}

/// `ekos treasury …`
fn dispatch_treasury(
    subcommand: TreasuryCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        TreasuryCommands::Scan => crate::commands::treasury::scan(config, cwd),
        TreasuryCommands::Confirm {
            relationship_id,
            by,
            note,
        } => crate::commands::treasury::review_authorization(
            config,
            cwd,
            &relationship_id,
            true,
            by,
            note,
        ),
        TreasuryCommands::Reject {
            relationship_id,
            by,
            note,
        } => crate::commands::treasury::review_authorization(
            config,
            cwd,
            &relationship_id,
            false,
            by,
            note,
        ),
    }
}

/// `ekos ledger …`
fn dispatch_ledger(
    subcommand: LedgerCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        LedgerCommands::Status { storage, json } => {
            crate::commands::ledger::status(config, cwd, storage, json)
        }
        LedgerCommands::Migrate { v3 } => crate::commands::ledger::migrate(config, cwd, v3),
        LedgerCommands::Repair => crate::commands::ledger::repair(config, cwd),
        LedgerCommands::Timeline {
            json: _,
            bucket,
            since,
        } => crate::commands::ledger::timeline(config, cwd, &bucket, since.as_deref()),
        LedgerCommands::Audit { id, json } => {
            crate::commands::ledger::audit(config, cwd, &id, json)
        }
    }
}

/// `ekos query …`
fn dispatch_query(
    subcommand: QueryCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        QueryCommands::Object { id, format } => {
            crate::commands::query::object(config, cwd, &id, &format)
        }
        QueryCommands::Find {
            query,
            explain,
            mode,
        } => crate::commands::query::find(config, cwd, &query, explain, &mode),
        QueryCommands::Neighbourhood { id, depth } => {
            crate::commands::query::neighbourhood(config, cwd, &id, depth)
        }
    }
}

/// `ekos click-house …`
async fn dispatch_click_house(
    subcommand: ClickHouseCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ClickHouseCommands::Ask { question, json } => {
            crate::commands::clickhouse::ask(config, cwd, &question, json).await
        }
    }
}

/// `ekos branch …`
fn dispatch_branch(
    subcommand: BranchCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        BranchCommands::Create { name } => crate::commands::branch::create(config, cwd, &name),
        BranchCommands::List => crate::commands::branch::list(config, cwd),
        BranchCommands::Merge { name } => crate::commands::branch::merge(config, cwd, &name),
        BranchCommands::Delete { name } => crate::commands::branch::delete(config, cwd, &name),
    }
}

/// `ekos artifact …`
fn dispatch_artifact(
    subcommand: ArtifactCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        ArtifactCommands::Repack => crate::commands::artifact::repack(config, cwd),
    }
}

/// `ekos coordinator …`
async fn dispatch_coordinator(subcommand: CoordinatorCommands) -> Result<()> {
    match subcommand {
        CoordinatorCommands::Serve {
            listen,
            state,
            ttl_seconds,
        } => {
            crate::commands::cluster::serve_coordinator(&listen, state.as_deref(), ttl_seconds)
                .await
        }
        CoordinatorCommands::Status { coordinator } => {
            crate::commands::cluster::status(&coordinator).await
        }
    }
}

/// `ekos compile-worker …`
async fn dispatch_compile_worker(
    subcommand: CompileWorkerCommands,
    extensions: &Extensions,
) -> Result<()> {
    match subcommand {
        CompileWorkerCommands::Run {
            coordinator,
            shard,
            workspace,
            parallel,
            force,
            retry_lease_seconds,
        } => {
            crate::commands::cluster::compile_worker_run_with(
                &coordinator,
                &shard,
                &workspace,
                parallel,
                force,
                retry_lease_seconds,
                extensions,
            )
            .await
        }
    }
}

/// `ekos query-worker …`
async fn dispatch_query_worker(subcommand: QueryWorkerCommands) -> Result<()> {
    match subcommand {
        QueryWorkerCommands::Serve {
            coordinator,
            listen,
            cache,
        } => crate::commands::cluster::serve_query_worker(&coordinator, &listen, &cache).await,
    }
}

/// `ekos marketing …`
async fn dispatch_marketing(
    subcommand: MarketingCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        MarketingCommands::Publish {
            devlog,
            yes,
            dry_run,
        } => crate::commands::marketing::publish(config, cwd, devlog, yes, dry_run).await,
        MarketingCommands::Post { file, confirm } => {
            crate::commands::marketing::post(cwd, &file, confirm).await
        }
    }
}

/// `ekos docs …`
fn parse_twin(s: &str) -> Result<ekos_compiler_core::TwinPublish> {
    ekos_compiler_core::TwinPublish::parse(s).ok_or_else(|| {
        anyhow::anyhow!("--twin / docs twin: expected repo, wiki, both or none, not {s:?}")
    })
}

async fn dispatch_docs(
    subcommand: DocsCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        DocsCommands::Generate {
            output,
            format,
            layout,
            profile,
            include,
            prose,
            yes,
            twin,
            narrate,
            allow_metered,
        } => {
            let output =
                crate::commands::docs::resolve_output_dir(&config.output_base(cwd), output);
            let twin = twin.as_deref().map(parse_twin).transpose()?;
            let format = crate::commands::docs::Format::parse(&format)?;
            let layout = crate::commands::docs::Layout::parse(&layout)?;
            if layout == crate::commands::docs::Layout::DataProject {
                if format != crate::commands::docs::Format::Markdown || prose {
                    anyhow::bail!(
                        "--layout data-project writes Markdown only, without --prose (RFC 0292)"
                    );
                }
                let level =
                    ekos_docs_gen::profile::Level::parse(&profile).map_err(anyhow::Error::msg)?;
                let includes = include
                    .iter()
                    .map(|s| crate::commands::docs_project::parse_include(s))
                    .collect::<Result<Vec<_>>>()?;
                return crate::commands::docs_project::generate_with(
                    config,
                    cwd,
                    &output,
                    level,
                    &includes,
                    twin,
                    narrate.then_some(crate::commands::docs_project::Narration { allow_metered }),
                );
            }
            if profile != "auto" || !include.is_empty() || twin.is_some() || narrate {
                anyhow::bail!(
                    "--profile, --include, --twin and --narrate apply to --layout data-project only"
                );
            }
            crate::commands::docs::generate(config, cwd, &output, format, layout, prose, yes).await
        }
        DocsCommands::Check {
            docs,
            min_must,
            readability,
            strict,
            reader_eval,
            json,
        } => {
            let opts = crate::commands::docs_check::Options {
                min_must,
                readability,
                strict,
                reader_eval,
            };
            let report = crate::commands::docs_check::check(config, cwd, docs, &opts)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                crate::commands::docs_check::print(&report);
            }
            if !report.ok() {
                std::process::exit(1);
            }
            Ok(())
        }
        DocsCommands::Twin { choice } => {
            let choice = parse_twin(&choice)?;
            let path = crate::commands::docs_twin::set(config, cwd, choice)?;
            println!(
                "[docs.twin] publish = \"{}\" in {}: {}",
                choice.as_str(),
                path.display(),
                choice.meaning()
            );
            Ok(())
        }
    }
}

/// `ekos graph …`
fn dispatch_graph(
    subcommand: GraphCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        GraphCommands::Export {
            workspace,
            level,
            format,
            kinds,
            rel_kinds,
            exclude_rel_kinds,
            group_by,
            path_prefix_depth,
            max_nodes,
            max_edges,
            min_degree,
            include_properties,
            as_of,
            first_seen,
            output,
        } => crate::commands::graph::export(
            config,
            cwd,
            crate::commands::graph::ExportArgs {
                workspace,
                level,
                format,
                kinds,
                rel_kinds,
                exclude_rel_kinds,
                group_by,
                path_prefix_depth,
                max_nodes,
                max_edges,
                min_degree,
                include_properties,
                as_of,
                first_seen,
                output,
            },
        ),
    }
}

/// `ekos dbt …`
async fn dispatch_dbt(
    subcommand: DbtCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        DbtCommands::Generate { output } => {
            let output = crate::commands::dbt::resolve_output_dir(&config.output_base(cwd), output);
            crate::commands::dbt::generate(cwd, &output, config).await
        }
    }
}

/// `ekos architecture …`
async fn dispatch_architecture(
    subcommand: ArchitectureCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    extensions: &Extensions,
) -> Result<()> {
    match subcommand {
        ArchitectureCommands::Investigate {
            max_iterations,
            quality_threshold,
            output,
        } => {
            let output =
                crate::commands::architecture::resolve_output_dir(&config.output_base(cwd), output);
            let opts = crate::commands::architecture::InvestigateOptions {
                max_iterations,
                quality_threshold,
                output,
                extensions: extensions.clone(),
            };
            crate::commands::architecture::investigate(config, cwd, opts).await
        }
        ArchitectureCommands::Diff { from, to } => {
            crate::commands::architecture::diff(config, cwd, from, to)
        }
    }
}

/// `ekos migrate …`
async fn dispatch_migrate(
    subcommand: MigrateCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        MigrateCommands::Init {
            name,
            source,
            target,
            source_secret_env,
            target_secret_env,
        } => crate::commands::migrate::init(
            config,
            cwd,
            name,
            source,
            target,
            source_secret_env,
            target_secret_env,
        ),
        MigrateCommands::Discover { project, schemas } => {
            crate::commands::migrate::discover(config, cwd, project, schemas)
        }
        MigrateCommands::Profile {
            project,
            tier,
            unit,
        } => crate::commands::migrate::profile(config, cwd, project, tier, unit),
        MigrateCommands::Assess {
            project,
            unit,
            no_measure,
        } => crate::commands::migrate::assess(config, cwd, project, unit, !no_measure),
        MigrateCommands::Map {
            project,
            unit,
            emit,
        } => crate::commands::migrate::map(config, cwd, project, unit, emit),
        MigrateCommands::Load {
            project,
            unit,
            env,
            chunk_rows,
            dry_run,
        } => crate::commands::migrate::load(config, cwd, project, unit, env, chunk_rows, dry_run),
        MigrateCommands::Validate {
            project,
            unit,
            tier,
        } => crate::commands::migrate::validate(config, cwd, project, unit, tier),
        MigrateCommands::Review { project, unit, env } => {
            crate::commands::migrate::review(config, cwd, project, unit, env)
        }
        MigrateCommands::Approve {
            request,
            project,
            subjects,
            confirm,
            show_evidence,
        } => crate::commands::migrate::decide(
            config,
            cwd,
            project,
            crate::commands::migrate::Decision {
                request_id: request,
                subjects,
                reject_reason: None,
                typed_confirmation: confirm,
                evidence_shown: show_evidence,
            },
        ),
        MigrateCommands::Reject {
            request,
            project,
            subjects,
            reason,
        } => crate::commands::migrate::decide(
            config,
            cwd,
            project,
            crate::commands::migrate::Decision {
                request_id: request,
                subjects,
                reject_reason: Some(reason),
                typed_confirmation: None,
                evidence_shown: false,
            },
        ),
        MigrateCommands::Report {
            project,
            threshold,
            out,
        } => crate::commands::migrate::report(config, cwd, project, threshold, out),
        MigrateCommands::Lower {
            database,
            sql,
            record,
            json,
        } => crate::commands::migrate_logic::lower(config, cwd, database, sql, record, json),
        MigrateCommands::V5 {
            source_sandbox,
            target_sandbox,
            record,
            json,
        } => crate::commands::migrate_logic::run_v5(
            config,
            cwd,
            &source_sandbox,
            &target_sandbox,
            record,
            json,
        ),
        MigrateCommands::Reconstruct {
            source,
            allow_metered,
            record,
            json,
        } => {
            crate::commands::migrate_logic::run_reconstruct(
                config,
                cwd,
                &source,
                allow_metered,
                record,
                json,
            )
            .await
        }
        MigrateCommands::CheckCandidate {
            source,
            candidate,
            json,
        } => crate::commands::migrate_logic::check(config, cwd, &source, &candidate, json),
        MigrateCommands::Status { project } => {
            crate::commands::migrate::status(config, cwd, project)
        }
    }
}

/// `ekos session …`
fn dispatch_session(
    subcommand: SessionCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        SessionCommands::Note {
            text,
            kind,
            rationale,
            anchors,
            session,
        } => crate::commands::session::note(config, cwd, session, &kind, text, rationale, anchors),
        SessionCommands::Status { session } => {
            crate::commands::session::status(config, cwd, session)
        }
        SessionCommands::Commit { session } => {
            crate::commands::session::commit(config, cwd, session)
        }
        SessionCommands::Recall { query, limit, json } => {
            crate::commands::session::recall(config, cwd, &query, limit, json)
        }
        SessionCommands::Brief {
            scope,
            scope_from_git,
            budget,
            format,
        } => crate::commands::session::brief(config, cwd, scope, scope_from_git, budget, &format),
        SessionCommands::Review {
            claim_id,
            decision,
            by,
        } => crate::commands::session::review(config, cwd, &claim_id, &decision, by),
        SessionCommands::Purge {
            session,
            older_than_days,
        } => crate::commands::session::purge(config, cwd, session, older_than_days),
        SessionCommands::Capture { session, file } => {
            crate::commands::session::capture(config, cwd, &session, file)
        }
        SessionCommands::Extract { session } => {
            crate::commands::session::extract(config, cwd, &session)
        }
        SessionCommands::Eval { runs } => crate::commands::session::eval(runs),
        SessionCommands::FingerprintNoise => {
            crate::commands::session::fingerprint_noise(config, cwd)
        }
    }
}

/// `ekos eval …`
async fn dispatch_eval(
    subcommand: EvalCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    match subcommand {
        EvalCommands::Run {
            dataset,
            datasets_dir,
            category,
            agent,
            limit,
            json,
            output,
            save_answers,
            evidence_only,
            keep_question_echoes,
        } => {
            let opts = crate::commands::eval::EvalRunOpts {
                dataset: dataset.as_deref(),
                datasets_dir,
                category: category.as_deref(),
                agent: agent.as_deref(),
                limit,
                json,
                output,
                save_answers,
                evidence_only,
                keep_question_echoes,
            };
            crate::commands::eval::run(config, cwd, opts).await
        }
        EvalCommands::Regrade {
            report,
            datasets_dir,
            json,
            output,
        } => crate::commands::eval::regrade(
            cwd,
            config,
            crate::commands::eval::EvalRegradeOpts {
                report,
                datasets_dir,
                json,
                output,
            },
        ),
        EvalCommands::Bench { subcommand } => dispatch_bench(subcommand, config, cwd).await,
        EvalCommands::Critic { subcommand } => dispatch_critic(subcommand, config, cwd).await,
        EvalCommands::History {
            reports_dir,
            limit,
            json,
        } => {
            let opts = crate::commands::eval::EvalHistoryOpts {
                reports_dir,
                limit,
                json,
            };
            crate::commands::eval::history(cwd, opts)
        }
    }
}

/// `ekos eval bench …` (RFC 0240)
async fn dispatch_critic(
    subcommand: CriticCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::eval_critic as critic;
    match subcommand {
        CriticCommands::Prepare {
            suite,
            bench_dir,
            offline,
            server,
        } => {
            critic::prepare(
                cwd,
                critic::PrepareOpts {
                    suite: &suite,
                    bench_dir: bench_dir.as_deref(),
                    offline,
                    server,
                },
            )
            .await
        }
        CriticCommands::Run {
            suite,
            cell,
            limit,
            ids,
            resume,
            model,
            allow_metered,
            bench_dir,
        } => {
            critic::run(
                config,
                cwd,
                critic::RunOpts {
                    suite: &suite,
                    cell: &cell,
                    bench_dir: bench_dir.as_deref(),
                    limit,
                    ids: &ids,
                    resume,
                    model: model.as_deref(),
                    allow_metered,
                },
            )
            .await
        }
        CriticCommands::Report {
            run,
            status,
            against,
            json,
        } => critic::report(critic::ReportOpts {
            run: &run,
            status: status.as_deref(),
            against: against.as_deref(),
            json,
        }),
    }
}

async fn dispatch_bench(
    subcommand: BenchCommands,
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
) -> Result<()> {
    use crate::commands::eval_bench as bench;
    match subcommand {
        BenchCommands::List { bench_dir, json } => bench::list(cwd, bench_dir.as_deref(), json),
        BenchCommands::Prepare {
            suite,
            bench_dir,
            offline,
            force,
            json,
        } => {
            bench::prepare(
                cwd,
                bench::PrepareOpts {
                    suite: &suite,
                    bench_dir: bench_dir.as_deref(),
                    offline,
                    force,
                    json,
                },
            )
            .await
        }
        BenchCommands::Run {
            suite,
            cell,
            split,
            limit,
            sample,
            questions,
            resume,
            model,
            allow_metered,
            bench_dir,
            reports_dir,
            json,
        } => {
            bench::run(
                config,
                cwd,
                bench::RunOpts {
                    suite: &suite,
                    bench_dir: bench_dir.as_deref(),
                    config: &cell,
                    split: split.parse()?,
                    limit,
                    sample,
                    questions: &questions,
                    resume,
                    model: model.as_deref(),
                    allow_metered,
                    reports_dir,
                    json,
                },
            )
            .await
        }
        BenchCommands::Context {
            suite,
            cell,
            db,
            bench_dir,
        } => bench::context(cwd, bench_dir.as_deref(), &suite, &cell, &db),
        BenchCommands::Compare {
            report_a,
            report_b,
            json,
        } => bench::compare(&report_a, &report_b, json),
        BenchCommands::Checks {
            report,
            bench_dir,
            json,
        } => bench::checks(cwd, bench_dir.as_deref(), &report, json),
        BenchCommands::Export {
            report,
            target,
            out,
            bench_dir,
        } => bench::export(cwd, bench_dir.as_deref(), &report, target.parse()?, out),
    }
}

/// `ekos govern product …` (RFC 0318 §4), out of `main_with_args` to keep its complexity down.
fn govern_product(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: ProductCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern::{
        ProductChange, product_add, product_list, product_publish, product_show,
    };
    match subcommand {
        ProductCommands::List { json } => product_list(config, cwd, json),
        ProductCommands::Show { name, json } => product_show(config, cwd, &name, json),
        ProductCommands::Add {
            name,
            purpose,
            owner,
            domain,
            access,
            terms,
            by,
        } => product_add(
            config,
            cwd,
            &name,
            ProductChange {
                purpose,
                owner,
                domain,
                access,
                terms,
            },
            by,
        ),
        ProductCommands::Publish { name, by } => product_publish(config, cwd, &name, by),
    }
}

/// `ekos govern policy …` (RFC 0318 §5), out of `main_with_args` to keep its complexity down.
fn govern_policy(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: PolicyCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern_access::{
        PolicyChange, policy_add, policy_approve, policy_list, policy_show, policy_withdraw,
    };
    match subcommand {
        PolicyCommands::List { json } => policy_list(config, cwd, json),
        PolicyCommands::Compile { as_of, json } => {
            crate::commands::govern_access::policy_compile(config, cwd, as_of.as_deref(), json)
        }
        PolicyCommands::Show { name, json } => policy_show(config, cwd, &name, json),
        PolicyCommands::Add {
            name,
            file,
            on,
            to,
            row_filter,
            masks,
            min_group_size,
            expires,
            by,
        } => policy_add(
            config,
            cwd,
            name,
            PolicyChange {
                file,
                on,
                to,
                row_filter,
                masks,
                min_group_size,
                expires,
            },
            by,
        ),
        PolicyCommands::Approve { name, by } => policy_approve(config, cwd, &name, by),
        PolicyCommands::Withdraw { name, reason, by } => {
            policy_withdraw(config, cwd, &name, reason, by)
        }
    }
}

/// `ekos govern request …` (RFC 0318 §6).
fn govern_request(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: RequestCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern_access::{
        request_approve, request_list, request_raise, request_refuse, request_show,
    };
    match subcommand {
        RequestCommands::Raise {
            on,
            purpose,
            days,
            by,
        } => request_raise(config, cwd, &on, &purpose, days, by),
        RequestCommands::List {
            state,
            requester,
            json,
        } => request_list(
            config,
            cwd,
            serde_json::json!({ "state": state, "requester": requester }),
            json,
        ),
        RequestCommands::Show { id, json } => request_show(config, cwd, &id, json),
        RequestCommands::Approve { id, by } => request_approve(config, cwd, &id, by),
        RequestCommands::Refuse { id, reason, by } => request_refuse(config, cwd, &id, reason, by),
    }
}

/// `ekos govern label …` (RFC 0316 §4), out of `main_with_args` to keep its complexity down.
fn govern_label(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: LabelCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern::{label_confirm, label_downgrade, label_list, label_taxonomy};
    match subcommand {
        LabelCommands::List {
            label,
            state,
            origin,
            json,
        } => label_list(
            config,
            cwd,
            serde_json::json!({ "label": label, "state": state, "origin": origin }),
            json,
        ),
        LabelCommands::Taxonomy { json } => label_taxonomy(json),
        LabelCommands::Confirm {
            column,
            label,
            reason,
            by,
        } => label_confirm(config, cwd, &column, &label, reason, by),
        LabelCommands::Downgrade {
            column,
            label,
            reason,
            by,
        } => label_downgrade(config, cwd, &column, &label, reason, by),
    }
}

/// `ekos govern term …` (RFC 0316 §2), out of `main_with_args` to keep its complexity down.
fn govern_term(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: TermCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern::{
        TermChange, term_add, term_approve, term_deprecate, term_list, term_propose, term_show,
    };
    match subcommand {
        TermCommands::List {
            domain,
            status,
            q,
            json,
        } => term_list(
            config,
            cwd,
            serde_json::json!({ "domain": domain, "status": status, "q": q }),
            json,
        ),
        TermCommands::Show { term, json } => term_show(config, cwd, &term, json),
        TermCommands::Propose { json } => term_propose(config, cwd, json),
        TermCommands::Add {
            term,
            definition,
            synonyms,
            parent,
            owner,
            links,
            from_concept,
            by,
        } => term_add(
            config,
            cwd,
            &term,
            TermChange {
                definition,
                synonyms,
                parent,
                owner,
                links,
                from_concept,
            },
            by,
        ),
        TermCommands::Approve { term, by } => term_approve(config, cwd, &term, by),
        TermCommands::Deprecate { term, by } => term_deprecate(config, cwd, &term, by),
    }
}

/// `ekos govern domain …` (RFC 0315 §4), out of `main_with_args` to keep its complexity down.
fn govern_domain(
    config: &ekos_compiler_core::EkosConfig,
    cwd: &std::path::Path,
    subcommand: DomainCommands,
) -> anyhow::Result<()> {
    use crate::commands::govern::{
        DomainChange, domain_add, domain_confirm, domain_list, domain_remove, domain_suggest,
    };
    match subcommand {
        DomainCommands::List { json } => domain_list(config, cwd, json),
        DomainCommands::Suggest { json } => domain_suggest(config, cwd, json),
        DomainCommands::Add {
            name,
            description,
            owners,
            stewards,
            rules,
            by,
        } => domain_add(
            config,
            cwd,
            &name,
            DomainChange {
                description,
                owners,
                stewards,
                rules,
            },
            by,
        ),
        DomainCommands::Remove {
            name,
            owners,
            stewards,
            rules,
            by,
        } => domain_remove(
            config,
            cwd,
            &name,
            DomainChange {
                description: None,
                owners,
                stewards,
                rules,
            },
            by,
        ),
        DomainCommands::Confirm { name, by } => domain_confirm(config, cwd, &name, by),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 0218: the parser records the command's path, which picks its catalogue class and so
    /// whether it writes a run log.
    #[test]
    fn the_parser_records_the_commands_path_for_its_class() {
        let cli = parse_cli(
            &Extensions::none(),
            [
                "ekos",
                "--project",
                "p",
                "signoff",
                "approve",
                "scope",
                "--digest",
                "d",
            ],
        )
        .unwrap();
        assert_eq!(cli.command_path, ["signoff", "approve"]);
        let class = crate::commands::catalogue::class_for("signoff approve", &[]);
        assert_eq!(class, Some(crate::commands::catalogue::Class::Review));
        let cli = parse_cli(&Extensions::none(), ["ekos", "workflow", "status"]).unwrap();
        assert_eq!(cli.command_path, ["workflow", "status"]);
    }

    /// RFC 0056: clap auto-kebab-cases `ClickHouse` to `click-house` by default (splitting on
    /// the internal case boundary) — every doc/README/RFC reference uses the one-word
    /// `ekos clickhouse ask`, so the variant needs an explicit `#[command(name = "clickhouse")]`
    /// override. Found live: `ekos clickhouse ask "..."` failed with "unrecognized subcommand
    /// 'clickhouse'" (suggesting 'click-house') the first time this was actually run from a
    /// shell, not caught by any unit test until this one was added.
    #[test]
    fn clickhouse_ask_parses_as_one_word_not_kebab_cased() {
        let cli = Cli::try_parse_from(["ekos", "clickhouse", "ask", "how many orders?"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::ClickHouse {
                subcommand: ClickHouseCommands::Ask { .. }
            }
        ));
    }

    #[test]
    fn config_path_resolution_precedence() {
        use std::path::Path;
        let p = |s: &str| Some(PathBuf::from(s));

        // explicit --config wins over everything
        assert_eq!(
            resolve_config_path(p("a.toml"), p("b.toml"), true, Some(Path::new("ws")), None),
            PathBuf::from("a.toml")
        );
        // EKOS_CONFIG next
        assert_eq!(
            resolve_config_path(None, p("b.toml"), true, Some(Path::new("ws")), None),
            PathBuf::from("b.toml")
        );
        // `ekos mcp serve --workspace ws` → ws/ekos.toml (the F5 fix)
        assert_eq!(
            resolve_config_path(None, None, true, Some(Path::new("ws")), None),
            PathBuf::from("ws/ekos.toml")
        );
        // EKOS_WORKSPACE fallback for MCP
        assert_eq!(
            resolve_config_path(None, None, true, None, Some(Path::new("envws"))),
            PathBuf::from("envws/ekos.toml")
        );
        // non-MCP command ignores the workspace entirely
        assert_eq!(
            resolve_config_path(None, None, false, Some(Path::new("ws")), None),
            PathBuf::from("ekos.toml")
        );
    }
}
