//! RFC 0135 Part D — the canonical registry of every `ObjectKind::Custom(_)` the compiler
//! pipeline (`recover` / `compile` / `commit`) emits, and whether each is *structurally keyed*.
//!
//! A **structurally-keyed** kind's every instance is self-identified by a structural key — a file
//! path, a manifest directory, a `(source, index)` pair, a `(subject, predicate, object)` triple.
//! No two distinct instances can ever be the same real-world entity, so identity resolution MUST
//! exclude them from merge candidacy: a shared name prefix plus `structural_score`'s same-kind
//! `1.0` fallback (no `columns` property to compare) otherwise collapses a whole book / crate
//! graph / module tree into one canonical object. That over-merge (RFC 0024 / 0027 / 0038 / 0041
//! / 0042 / 0081 / 0085) was hit and re-diagnosed live roughly a dozen times, each time a new
//! analyzer shipped without touching the hand-maintained exclusion list this module replaces.
//!
//! `identity::DefaultResolver` derives its exclusion set from `structurally_keyed == true` here —
//! there is no second list. A test in `ekos-identity` enumerates every `ObjectKind::Custom("…")`
//! string literal in `crates/recovery/src` and `crates/semantic/src` and asserts each has an
//! entry below, so a new kind fails CI rather than a generated entity page weeks later.

/// RFC 0151 — kinds and name prefix reserved for agent session memory. Every `Runtime` read path
/// hides these; only `ekos_session_*` and the human-only `ekos session review` surface them.
pub const SESSION_KIND: &str = "Session";
pub const SESSION_CLAIM_KIND: &str = "SessionClaim";
pub const SESSION_NAME_PREFIX: &str = "session-";

/// RFC 0151 — the two relationship kinds session memory owns outright (`AnchoredTo`: claim → the
/// object it describes, `ObservedIn`: claim → its session). Nothing else in the compiler emits
/// them, which makes them a sound *cheap* pre-filter for [`SESSION_KIND`]-endpoint edges; the
/// endpoint's real kind is still what decides.
pub const SESSION_RELATIONSHIP_KINDS: [&str; 2] = ["AnchoredTo", "ObservedIn"];

/// `true` for the object kinds RFC 0151 reserves for agent session memory. The single predicate
/// every read path shares — `Runtime` filters with it, and so does `export_graph`, which reads the
/// store directly rather than through `Runtime`.
pub fn is_session_object_kind(kind: &crate::ObjectKind) -> bool {
    matches!(kind, crate::ObjectKind::Custom(c) if c == SESSION_KIND || c == SESSION_CLAIM_KIND)
}

/// `true` for the two relationship kinds session memory owns. A *cheap pre-filter* only: an
/// endpoint's real object kind is what decides whether an edge is session memory.
pub fn is_session_relationship_kind(kind: &crate::RelationshipKind) -> bool {
    matches!(kind, crate::RelationshipKind::Custom(c) if SESSION_RELATIONSHIP_KINDS.contains(&c.as_str()))
}

/// One row of [`REGISTRY`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomKind {
    /// The exact string inside `ObjectKind::Custom(_)`.
    pub name: &'static str,
    /// `true` → every instance has a structural identity; exclude from merge candidacy.
    /// `false` → two instances can legitimately be the same entity; merging is allowed (usually
    /// with its own name/threshold guard).
    pub structurally_keyed: bool,
    /// The structural key (keyed kinds) or why merging is legitimate (the rest).
    pub note: &'static str,
}

/// Every `ObjectKind::Custom(_)` produced by a `recover` / `compile` / `commit` pass.
///
/// Simulation (`ekos_simulation`), EKL demo fixtures, and render-time throwaway objects are out
/// of scope — they never reach `DefaultResolver`.
pub const REGISTRY: &[CustomKind] = &[
    // ── structurally keyed → excluded from merge ──────────────────────────────
    CustomKind {
        name: "Section",
        structurally_keyed: true,
        note: "(document, page/chunk index) — RFC 0024; devlog 27's 8,624→120 over-merge",
    },
    CustomKind {
        name: "Page",
        structurally_keyed: true,
        note: "(Confluence space, page id) — confluence_analyzer; same shape as Section",
    },
    CustomKind {
        name: "Document",
        structurally_keyed: true,
        note: "RFC 0079-qualified path — localdocs/confluence; two real README.md exact-name merge",
    },
    CustomKind {
        name: "TransformNode",
        structurally_keyed: true,
        note: "(source path, node index) — RFC 0027; transform_ir::lower_to_kir",
    },
    CustomKind {
        name: "RustModule",
        structurally_keyed: true,
        note: "(file path, qualified name) — RFC 0041",
    },
    CustomKind {
        name: "RustSymbol",
        structurally_keyed: true,
        note: "(file path, qualified name) — RFC 0041",
    },
    CustomKind {
        name: "PythonModule",
        structurally_keyed: true,
        note: "(file path, qualified name) — RFC 0038/0040",
    },
    CustomKind {
        name: "PythonSymbol",
        structurally_keyed: true,
        note: "(file path, qualified name) — RFC 0038/0040",
    },
    CustomKind {
        name: "ElixirModule",
        structurally_keyed: true,
        note: "qualified module name — RFC 0081",
    },
    CustomKind {
        name: "ElixirSymbol",
        structurally_keyed: true,
        note: "(owning module id, qualified name) — RFC 0081",
    },
    CustomKind {
        name: "Procedure",
        structurally_keyed: true,
        note: "(source path, routine name, argument list) — RFC 0163 plpgsql_analyzer; overloads \
               share a name and are different routines",
    },
    CustomKind {
        name: "ProcedureStatement",
        structurally_keyed: true,
        note: "(routine key, pre-order statement index) — RFC 0163 plpgsql_analyzer; names are \
               `routine#N`, a shared prefix that would otherwise merge a routine's whole body",
    },
    CustomKind {
        name: "VerifiedQuery",
        structurally_keyed: true,
        note: "source path — RFC 0276 verified_query_analyzer; a question and the SQL a person \
               checked, one file under queries/ each",
    },
    CustomKind {
        name: "View",
        structurally_keyed: true,
        note: "(source path, view name) — RFC 0169 view_analyzer; a view redefined in another \
               file is another definition, never merged by name",
    },
    // RFC 0245: Apache Ossie semantic models ingested from a project's sources.
    CustomKind {
        name: "OssieModel",
        structurally_keyed: true,
        note: "(file, model name) — RFC 0245 ossie_analyzer; two files may hold same-named \
               models that are two definitions",
    },
    CustomKind {
        name: "OssieDataset",
        structurally_keyed: true,
        note: "(file, model, dataset) — RFC 0245 ossie_analyzer; a dataset is named after its \
               table, so merging by name would fold it into other models' datasets",
    },
    CustomKind {
        name: "OssieMetric",
        structurally_keyed: true,
        note: "(file, model, scope, metric) — RFC 0245 ossie_analyzer; metric names repeat \
               across datasets and models (`total`, `count`)",
    },
    CustomKind {
        name: "Trigger",
        structurally_keyed: true,
        note: "(source path, table, trigger name) — RFC 0163 trigger_analyzer; trigger names are \
               unique per table, so one name on two tables is two triggers",
    },
    CustomKind {
        name: "EnumMeaning",
        structurally_keyed: true,
        note: "(table id, column, value) — RFC 0170; every value of a column shares its name prefix",
    },
    CustomKind {
        name: "ConstraintCandidate",
        structurally_keyed: true,
        note: "(table id, CHECK index, expression) — RFC 0170",
    },
    CustomKind {
        name: "SemanticGap",
        structurally_keyed: true,
        note: "(subject, value | concept) — RFC 0170 gap report; one per open question",
    },
    CustomKind {
        name: "ConceptConflict",
        structurally_keyed: true,
        note: "(conflict type, column or name) — RFC 0170 Phase 2; one per disagreement",
    },
    CustomKind {
        name: "ConflictingEvidence",
        structurally_keyed: true,
        note: "(subject id, attribute) — RFC 0172; sources that disagree about one fact, both kept",
    },
    CustomKind {
        name: "RationaleLink",
        structurally_keyed: true,
        note: "(owner item, commit sha) — RFC 0170 git-blame rationale; one commit explains many items",
    },
    CustomKind {
        name: "PerlPackage",
        structurally_keyed: true,
        note: "qualified package name — RFC 0147; LedgerSMB::* shares a prefix across ~700 files",
    },
    CustomKind {
        name: "PerlSymbol",
        structurally_keyed: true,
        note: "(owning package/file id, sub name) — RFC 0147",
    },
    CustomKind {
        name: "PhpClass",
        structurally_keyed: true,
        note: "(project, qualified class name, case-folded) — RFC 0324; classes, interfaces, traits and enums",
    },
    CustomKind {
        name: "PhpSymbol",
        structurally_keyed: true,
        note: "(owning class, method name) or (function name) or (script file) — RFC 0324; `fetch` exists in hundreds of classes",
    },
    CustomKind {
        name: "JavaType",
        structurally_keyed: true,
        note: "fully qualified type name — RFC 0209; org.compiere.model.* shares a prefix across ~1,500 types",
    },
    CustomKind {
        name: "JavaMethod",
        structurally_keyed: true,
        note: "(owning type id, name, parameter types) — RFC 0209; overloads are distinct",
    },
    CustomKind {
        name: "ModelTable",
        structurally_keyed: true,
        note: "(application family, table name) — RFC 0209; a code claim, never merged into a database Table",
    },
    CustomKind {
        name: "OracleCatalog",
        structurally_keyed: true,
        note: "(database, owner) — RFC 0211; one live catalog summary per schema read",
    },
    CustomKind {
        name: "PostgresCatalog",
        structurally_keyed: true,
        note: "(database, schema) — RFC 0235; one live catalog summary per schema read",
    },
    CustomKind {
        name: "ClickHouseCatalog",
        structurally_keyed: true,
        note: "(database entry, ClickHouse database) — RFC 0235; one live catalog summary per database read",
    },
    CustomKind {
        name: "SqlServerCatalog",
        structurally_keyed: true,
        note: "(database, schema) — RFC 0252 §3.5; one live catalog summary per schema read",
    },
    CustomKind {
        name: "InformixCatalog",
        structurally_keyed: true,
        note: "(database, owner) — RFC 0252 §3.5; one live catalog summary per owner read",
    },
    CustomKind {
        name: "DuckDbCatalog",
        structurally_keyed: true,
        note: "(database entry, schema) — RFC 0259 D5; one live catalog summary per DuckDB schema read",
    },
    CustomKind {
        name: "WriteBehaviour",
        structurally_keyed: true,
        note: "the table it describes — RFC 0212; one per table, derived at commit",
    },
    CustomKind {
        name: "FkCandidate",
        structurally_keyed: true,
        note: "database + child column + parent column — RFC 0252 §3.3, written by `ekos relationships discover`",
    },
    CustomKind {
        name: "OpenQuestion",
        structurally_keyed: true,
        note: "origin kind + origin id + question type — RFC 0254 §3.1, derived at commit",
    },
    CustomKind {
        name: "Testimony",
        structurally_keyed: true,
        note: "channel + message ref — RFC 0253 §3.4, written only by `ekos testimony add`",
    },
    CustomKind {
        name: "AppProcess",
        structurally_keyed: true,
        note: "database + owner + AD_Process.Value — RFC 0256 open question 4, an application process read from the opt-in dictionary",
    },
    CustomKind {
        name: "DbRole",
        structurally_keyed: true,
        note: "database + role name (or its salted hash) — RFC 0256 §3.1, written by `ekos interaction observe`",
    },
    CustomKind {
        name: "ObservedAccess",
        structurally_keyed: true,
        note: "database + role + table + operation — RFC 0256 §3.2, aggregated statement statistics, no statement text",
    },
    CustomKind {
        name: "ObservationWindow",
        structurally_keyed: true,
        note: "the database — RFC 0256 §3.2; the window, truncation and per-table write counters of one observation",
    },
    CustomKind {
        name: "InteractionFinding",
        structurally_keyed: true,
        note: "finding type + table + actor — RFC 0256 §3.4, derived at commit",
    },
    CustomKind {
        name: "GrainCandidate",
        structurally_keyed: true,
        note: "the table it describes — RFC 0252 §3.2(d); one per live table, written by `ekos profile run`",
    },
    CustomKind {
        name: "ReviewDecision",
        structurally_keyed: true,
        note: "(subject, item) — RFC 0213; a person's decision on one review item, last wins",
    },
    CustomKind {
        name: "Annotation",
        structurally_keyed: true,
        note: "(target, kind, author, text, rule) — RFC 0247; a person's comment, instruction or synonym on an entity, newest version wins",
    },
    CustomKind {
        name: "SignOff",
        structurally_keyed: true,
        note: "the review subject — RFC 0213; approved on a digest, valid while it still matches",
    },
    CustomKind {
        name: "Ticket",
        structurally_keyed: true,
        note: "the ticket key (`IDEMPIERE-6203`) — RFC 0219; from commit messages",
    },
    CustomKind {
        name: "SchemaChangeSet",
        structurally_keyed: true,
        note: "migration script path — RFC 0210; twin engines' scripts share a name and are two change sets",
    },
    CustomKind {
        name: "MySqlCatalog",
        structurally_keyed: true,
        note: "(connection, database) — RFC 0323, a live MySQL / MariaDB catalog read",
    },
    CustomKind {
        name: "ScheduledEvent",
        structurally_keyed: true,
        note: "(file, event name) — RFC 0323, a MySQL event and its schedule",
    },
    CustomKind {
        name: "SchemaChange",
        structurally_keyed: true,
        note: "(migration script path, ordinal) — RFC 0210; the same ADD COLUMN recurs across releases",
    },
    CustomKind {
        name: "JsModule",
        structurally_keyed: true,
        note: "qualified module name — RFC 0085",
    },
    CustomKind {
        name: "JsSymbol",
        structurally_keyed: true,
        note: "(owning module id, qualified name) — RFC 0085",
    },
    CustomKind {
        name: "Crate",
        structurally_keyed: true,
        note: "manifest directory — RFC 0042; 39→1 over-merge on the ekos-* prefix",
    },
    CustomKind {
        name: "Claim",
        structurally_keyed: true,
        note: "(subject, predicate, object) triple — RFC 0065",
    },
    CustomKind {
        name: "Session",
        structurally_keyed: true,
        note: "session id — RFC 0151; one per inbox session",
    },
    CustomKind {
        name: "SessionClaim",
        structurally_keyed: true,
        note: "inbox entry_id (content hash) — RFC 0151; never a merge candidate",
    },
    CustomKind {
        name: "MigrationProject",
        structurally_keyed: true,
        note: "(project name) — RFC 0154; one per (source, target) pair",
    },
    CustomKind {
        name: "MigrationUnit",
        structurally_keyed: true,
        note: "(project, qualified object key) — RFC 0154; a shared name prefix across a migration's units is the rule, not the exception",
    },
    CustomKind {
        name: "MigrationConnectionRef",
        structurally_keyed: true,
        note: "(project, role, dsn) — RFC 0154; holds an alias and a secret's *name*, never a secret",
    },
    CustomKind {
        name: "MigrationTableProfile",
        structurally_keyed: true,
        note: "(project, qualified table, tier) — RFC 0157; aggregates only, never row values",
    },
    CustomKind {
        name: "MigrationColumnProfile",
        structurally_keyed: true,
        note: "(project, qualified column, tier) — RFC 0157; a migration's columns share name \
prefixes constantly",
    },
    CustomKind {
        name: "MigrationDrift",
        structurally_keyed: true,
        note: "(project, object, drift kind) — RFC 0157 live-vs-repo difference",
    },
    CustomKind {
        name: "MigrationFinding",
        structurally_keyed: true,
        note: "(project, rule id, object) — RFC 0158 DQ / compatibility finding",
    },
    CustomKind {
        name: "MigrationProposal",
        structurally_keyed: true,
        note: "(source object id) — RFC 0164 proposed lowering / reconstruction / trigger redesign",
    },
    CustomKind {
        name: "MigrationApproval",
        structurally_keyed: true,
        note: "(project, request id) — RFC 0161 approval request and decision",
    },
    CustomKind {
        name: "ArchitectureGap",
        structurally_keyed: true,
        note: "(crate, unresolved dependency name) — RFC 0065",
    },
    CustomKind {
        name: "Risk",
        structurally_keyed: true,
        note: "the object it is a risk for — RFC 0094; one deterministic Risk per source object",
    },
    CustomKind {
        name: "Rollup",
        structurally_keyed: true,
        note: "directory path — RFC 0044; one hierarchical rollup per directory",
    },
    CustomKind {
        name: "BinaryAssembly",
        structurally_keyed: true,
        note: "(binary path, sha256) — RFC 0148; a facade and its real implementation share a \
               name and are different entities",
    },
    CustomKind {
        name: "BinaryType",
        structurally_keyed: true,
        note: "(binary path, type locator) — RFC 0148; one assembly's namespace prefix is shared \
               by thousands of types",
    },
    CustomKind {
        name: "BinaryMethod",
        structurally_keyed: true,
        note: "(binary path, method locator) — RFC 0148; overloads and accessors collide on name \
               constantly (`get_Item`, `ToString`, `<init>`)",
    },
    CustomKind {
        name: "BinaryField",
        structurally_keyed: true,
        note: "(binary path, field locator) — RFC 0148; `_value`/`Count` recur in every type",
    },
    CustomKind {
        name: "ExternalIoBoundary",
        structurally_keyed: true,
        note: "(method locator, bytecode offset) — RFC 0148; every JDBC call site shares the same \
               owner and method name",
    },
    CustomKind {
        name: "BinaryRule",
        structurally_keyed: true,
        note: "(method locator, rule index) — RFC 0148 stage 2; one reconstructed rule per slot",
    },
    CustomKind {
        name: "SourceCapabilities",
        structurally_keyed: true,
        note: "(source name) — RFC 0255 §3.5; one per [[databases]] entry or Lakehouse source, its latest version the current state (`source_capabilities::id_of`)",
    },
    // RFC 0315–0318 — ekos-govern: the governance catalog's own objects, each keyed by what it governs.
    CustomKind {
        name: "GovernDomain",
        structurally_keyed: true,
        note: "(domain name) — RFC 0315 §4; owners, stewards, membership rules",
    },
    CustomKind {
        name: "GovernTerm",
        structurally_keyed: true,
        note: "(domain, term name) — RFC 0316 §2; one id per term, its versions the history",
    },
    CustomKind {
        name: "GovernLabel",
        structurally_keyed: true,
        note: "(asset id, label) — RFC 0316 §4; one per label on one asset",
    },
    CustomKind {
        name: "GovernRule",
        structurally_keyed: true,
        note: "(asset id, rule name) — RFC 0318 §2; a quality rule, its results separate facts",
    },
    CustomKind {
        name: "GovernProduct",
        structurally_keyed: true,
        note: "(product name) — RFC 0318 §4",
    },
    CustomKind {
        name: "GovernPolicy",
        structurally_keyed: true,
        note: "(policy name) — RFC 0318 §5",
    },
    CustomKind {
        name: "GovernRequest",
        structurally_keyed: true,
        note: "(requester, target, raised at) — RFC 0318 §6; two requests for one product by one person are two",
    },
    CustomKind {
        name: "OpenLineageRun",
        structurally_keyed: true,
        note: "(job namespace, job name, run id) — RFC 0317 §5; every event of one run merges onto one record",
    },
    // RFC 0190 — EKOS Lakehouse, an extension in its own repository: as with `Binary*`
    // (RFC 0149), the rows live here so identity resolution never merges these objects.
    CustomKind {
        name: "LakehousePipeline",
        structurally_keyed: true,
        note: "(project, pipeline name) — RFC 0190; one per generated pipeline repository (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseTable",
        structurally_keyed: true,
        note: "(pipeline, layer, table) — RFC 0190; `orders` exists once per layer (bronze, silver) and in every source schema (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseRun",
        structurally_keyed: true,
        note: "(pipeline, orchestrator run id, asset) — RFC 0190; runs of one asset share every name (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseChange",
        structurally_keyed: true,
        note: "(pipeline, source snapshot, change index) — RFC 0190; the same column change recurs across snapshots (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseMetric",
        structurally_keyed: true,
        note: "(table, metric, run) — RFC 0190; one value per metric per run, all with the same metric name (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseMart",
        structurally_keyed: true,
        note: "(pipeline, mart description path) — RFC 0190; two marts may share a title (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseCdcProgress",
        structurally_keyed: true,
        note: "(source, minute) — RFC 0303; ekos-cdc's position, events per table and lag, at most one a minute, never a row value (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseDashboard",
        structurally_keyed: true,
        note: "(BI tool, dashboard id) — EKOS RFC 0319 P7.10; every Superset dashboard as `lakehouse dashboards sync` read it, published by EKOS or not; titles repeat (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseChart",
        structurally_keyed: true,
        note: "(BI tool, chart id) — EKOS RFC 0319 P7.10; every Superset chart, `ReadsFrom` the tables its dataset reads and `FeedsInto` its dashboards; titles repeat (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "LakehouseApproval",
        structurally_keyed: true,
        note: "(change or mart, evidence hash, approver) — RFC 0190; approvals of one item differ only by evidence; also the approved extraction plan, one id per project whose versions are its approvals, RFC 0226, and each approved mart requirement, one id per mart, RFC 0215 (written by the ekos-lakehouse extension)",
    },
    // RFC 0262/0264 — Talend projects, written by `recovery/src/talend_analyzer.rs`.
    CustomKind {
        name: "TalendProject",
        structurally_keyed: true,
        note: "(scanned root, project directory) — RFC 0264; one per directory holding `talend.project`",
    },
    CustomKind {
        name: "TalendJob",
        structurally_keyed: true,
        note: "(project, job name, version) — RFC 0264; every version of a job is its own object",
    },
    CustomKind {
        name: "TalendComponent",
        structurally_keyed: true,
        note: "(project, job, version, unique name) — RFC 0264; `tMap_1` and `tDBInput_1` recur in every job",
    },
    CustomKind {
        name: "TalendContext",
        structurally_keyed: true,
        note: "(project, context item, version) — RFC 0264; repository context groups",
    },
    CustomKind {
        name: "TalendContextVariable",
        structurally_keyed: true,
        note: "(project, context item, group, variable) — RFC 0264; `database`, `port`, `password` recur in every context item",
    },
    CustomKind {
        name: "TalendDbConnection",
        structurally_keyed: true,
        note: "(project, connection name, version) — RFC 0264; never a password",
    },
    CustomKind {
        name: "TalendSchema",
        structurally_keyed: true,
        note: "(project, item path) — RFC 0264; repository schemas, names recur across metadata folders",
    },
    CustomKind {
        name: "TalendRoutine",
        structurally_keyed: true,
        note: "(project, routine name, version) — RFC 0264; custom routines only (system routines are counted, not ledgered)",
    },
    CustomKind {
        name: "TalendJoblet",
        structurally_keyed: true,
        note: "(project, joblet name, version) — RFC 0264 Phase 2; its components are TalendComponents keyed joblet:<name>@<version>:<unique name>",
    },
    CustomKind {
        name: "TalendColumnLineage",
        structurally_keyed: true,
        note: "(project, job, version, target component, column) — RFC 0264 Phase 2; one per target column, ColumnFeeds between jobs",
    },
    CustomKind {
        name: "TalendFinding",
        structurally_keyed: true,
        note: "(project, rule, subject) — RFC 0265; a migration-assessment finding, status hypothesis, About its job",
    },
    // RFC 0200 — Pentaho → lakehouse dbt, written by the ekos-lakehouse extension.
    CustomKind {
        name: "PentahoPackage",
        structurally_keyed: true,
        note: "(project, package root) — RFC 0200; one per Kettle package a lakehouse project translates (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoJob",
        structurally_keyed: true,
        note: "(package, .kjb path) — RFC 0200; job names repeat across packages and folders (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoTransformation",
        structurally_keyed: true,
        note: "(package, .ktr path) — RFC 0200; transformation names repeat across packages and folders (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoStep",
        structurally_keyed: true,
        note: "(transformation, step name) — RFC 0200; `Table input`, `Select values` recur in every transformation (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoJobEntry",
        structurally_keyed: true,
        note: "(job, entry name, copy) — RFC 0200; `START`, `Success` recur in every job (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoConnection",
        structurally_keyed: true,
        note: "(package, connection name) — RFC 0200; the same connection name is redefined in every file and package (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "PentahoTranslation",
        structurally_keyed: true,
        note: "(package, step or model, translation run) — RFC 0200; one per translated item per run (written by the ekos-lakehouse extension)",
    },
    // RFC 0287 — verification runs and Talend translations, written by the ekos-lakehouse
    // extension; the evidence pack reads only these.
    CustomKind {
        name: "TalendTranslation",
        structurally_keyed: true,
        note: "(project, model, translation hash) — RFC 0287; one per translated model plus one per report, as PentahoTranslation (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "VerificationRun",
        structurally_keyed: true,
        note: "(engine, project, run manifest hash) — RFC 0287; a differential run's hashes and per-table results, never a row value (written by the ekos-lakehouse extension)",
    },
    CustomKind {
        name: "ProjectSummary",
        structurally_keyed: true,
        note: "the workspace/project — RFC 0088; exactly one per project",
    },
    // ── legitimately mergeable → NOT excluded ─────────────────────────────────
    CustomKind {
        name: "Concept",
        structurally_keyed: false,
        note: "RFC 0026 — cross-document mentions of one concept should merge; guarded by \
               MIN_CONCEPT_NAME_WORDS/CHARS + the stricter CONCEPT_MERGE_THRESHOLD",
    },
    CustomKind {
        name: "Technology",
        structurally_keyed: false,
        note: "RFC 0042 — deterministic id from the technology name, so cross-analyzer instances \
               share an id and never reach the merge path at all",
    },
    CustomKind {
        name: "Issue",
        structurally_keyed: false,
        note: "RFC 0020 — name normalized to the bare title (strip `owner/repo#num: `); distinct \
               titles do not collide, identical ones legitimately merge",
    },
    CustomKind {
        name: "PullRequest",
        structurally_keyed: false,
        note: "RFC 0020 — see Issue",
    },
    CustomKind {
        name: "TreasuryPayment",
        structurally_keyed: true,
        note: "RFC 0032 — id is derived from `chain:{id}:tx:{hash}:{index}`, so it is keyed by the \
               on-chain transfer itself; two payments of the same amount to the same address are \
               different real payments and must never merge",
    },
    CustomKind {
        name: "GovernanceProposal",
        structurally_keyed: true,
        note: "RFC 0032 — id is derived from `snapshot:{space}:{proposal_id}`; two proposals with \
               the same title are different votes and must never merge",
    },
];

/// The [`CustomKind`] row for `name`, if it is a registered compiler-pipeline kind.
pub fn lookup(name: &str) -> Option<&'static CustomKind> {
    REGISTRY.iter().find(|k| k.name == name)
}

/// Whether `name` names a registered *structurally-keyed* `Custom` kind — the predicate
/// `DefaultResolver` uses to exclude a kind from merge candidacy.
///
/// An **unknown** kind returns `false` (it is not excluded). The `ekos-identity` coverage test
/// guarantees no `recover`/`compile`/`commit` kind is ever unknown, so in practice this is only
/// `false` for the genuinely-mergeable kinds and for out-of-scope kinds (simulation, fixtures)
/// that never reach the resolver.
pub fn is_structurally_keyed(name: &str) -> bool {
    lookup(name).is_some_and(|k| k.structurally_keyed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for k in REGISTRY {
            assert!(seen.insert(k.name), "duplicate registry entry: {}", k.name);
        }
    }

    #[test]
    fn the_historically_over_merged_kinds_are_all_keyed() {
        for name in [
            "Section",
            "TransformNode",
            "RustSymbol",
            "RustModule",
            "PythonSymbol",
            "PythonModule",
            "Crate",
            "Claim",
            "ArchitectureGap",
            "ElixirModule",
            "ElixirSymbol",
            "PerlPackage",
            "PerlSymbol",
            "PhpClass",
            "PhpSymbol",
            "JavaType",
            "JavaMethod",
            "ModelTable",
            "SchemaChangeSet",
            "SchemaChange",
            "OracleCatalog",
            "PostgresCatalog",
            "ClickHouseCatalog",
            "SqlServerCatalog",
            "InformixCatalog",
            "DuckDbCatalog",
            "WriteBehaviour",
            "Ticket",
            "JsModule",
            "JsSymbol",
            "Document",
            "BinaryAssembly",
            "BinaryType",
            "BinaryMethod",
            "BinaryField",
            "ExternalIoBoundary",
            "BinaryRule",
        ] {
            assert!(
                is_structurally_keyed(name),
                "{name} is a documented over-merge case and must stay excluded"
            );
        }
    }

    #[test]
    fn mergeable_kinds_are_not_keyed() {
        for name in ["Concept", "Technology", "Issue", "PullRequest"] {
            assert!(!is_structurally_keyed(name), "{name} must stay mergeable");
        }
        assert!(!is_structurally_keyed("NotAKindAtAll"));
    }
}
