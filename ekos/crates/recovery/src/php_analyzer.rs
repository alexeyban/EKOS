//! RFC 0324 — PHP source into the ledger.
//!
//! Every `php` artifact is read with [`crate::php_syntax`], then compiled **as one project**: a
//! method's `$this->table_element` is declared in its class or an ancestor in another file, a
//! `MAIN_DB_PREFIX` is `define()`d once for the whole application, and an `include` names another
//! file. What comes out:
//!
//! - `Custom("PhpClass")` per class, interface, trait and enum (`class_kind`), keyed by project and
//!   case-folded qualified name (PHP class names are case-insensitive), `Contains` from its `File`;
//!   `Extends` / `Custom("Implements")` / `Custom("UsesTrait")` to types declared in the tree, the
//!   rest listed as `external_supertypes`.
//! - `Custom("PhpSymbol")` per method (`Contains` from its class), function (`Contains` from its
//!   file) and page script (`symbol_kind: "script"`, the SQL a file's top-level code runs), with
//!   signature, PHPDoc description, span and the SQL it hands to the database: `sql` (statements in
//!   [`crate::java_sql::EmbeddedSql`]'s shape, read by `xref` and `write_behaviour` as Java's are),
//!   `reads` / `writes` (linked to tables at commit by `procedure_lineage`) and RFC 0170 `predicates`.
//! - `File` → `File` `DependsOn` per resolved `require` / `include`.
//! - The Dolibarr application model (RFC 0324 §3.4): a class reached from `CommonObject` that
//!   declares `$fields` and resolves `$table_element` claims a `Custom("ModelTable")` of family
//!   `dolibarr`, `coverage: "partial"` — only such classes declare one, so a table without a model
//!   class is not drift (RFC 0211's comparison skips that rule for a partial model).
//!
//! Nothing is guessed: a piece of SQL whose value is only known at run time is the placeholder
//! `ekos_expr` and the statement is `partial`; a placeholder is never a table name.

use crate::java_sql::{EmbeddedSql, PLACEHOLDER, embedded, looks_like_sql};
use crate::php_syntax::{ClassDecl, FieldDecl, FunctionDecl, Include, PhpFile, Piece, RawSql};
use async_trait::async_trait;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const PHP_CLASS_KIND: &str = "PhpClass";
pub const PHP_SYMBOL_KIND: &str = "PhpSymbol";
/// The kinds this pass writes, for the registry guard.
pub const KINDS: &[&str] = &[PHP_CLASS_KIND, PHP_SYMBOL_KIND, MODEL_TABLE];
const MODEL_TABLE: &str = "ModelTable";
/// The application family of the model [`dolibarr_model`] reads.
pub const DOLIBARR_FAMILY: &str = "dolibarr";
/// Dolibarr's base class of every persisted business object.
const DOLIBARR_BASE: &str = "commonobject";

/// Bump when the output changes for unchanged input.
pub const LOGIC_VERSION: &str = "php-analyzer/4";

/// What one run read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhpStats {
    pub files: usize,
    pub files_with_errors: usize,
    pub parse_errors: usize,
    pub classes: usize,
    pub methods: usize,
    pub functions: usize,
    pub scripts: usize,
    /// Calls that run SQL, and those whose branch texts were capped (RFC 0324 §3.3).
    pub sql_sites: usize,
    pub sql_sites_truncated: usize,
    /// One per distinct text a site may run.
    pub sql_statements: usize,
    pub sql_parsed: usize,
    pub sql_partial: usize,
    pub sql_unparsed: usize,
    pub includes: usize,
    pub includes_resolved: usize,
    pub supertypes_resolved: usize,
    pub supertypes_external: usize,
    pub model_tables: usize,
    pub model_columns: usize,
    /// `$fields` classes whose `$table_element` did not resolve.
    pub models_without_table: usize,
    /// Where `MAIN_DB_PREFIX`-style constants came from: `config`, `define`.
    pub constants: BTreeMap<String, String>,
}

/// One parsed file.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub path: String,
    pub project: Option<String>,
    pub source: String,
    pub file: PhpFile,
}

#[derive(serde::Deserialize)]
struct PhpArtifactData {
    path: String,
    source: String,
    #[serde(default)]
    project: Option<String>,
}

pub struct PhpAnalyzerPass {
    pass_id: String,
    artifact_ids: Vec<ekos_artifact::ArtifactId>,
    /// `[recover.php] constants`: values for constants the code defines only at run time.
    constants: BTreeMap<String, String>,
    stats: Arc<Mutex<PhpStats>>,
}

impl PhpAnalyzerPass {
    pub fn new(
        workspace_name: impl Into<String>,
        artifact_ids: Vec<ekos_artifact::ArtifactId>,
        constants: BTreeMap<String, String>,
    ) -> Self {
        Self {
            pass_id: format!("php-analyzer:{}", workspace_name.into()),
            artifact_ids,
            constants,
            stats: Arc::new(Mutex::new(PhpStats::default())),
        }
    }

    pub fn stats_handle(&self) -> Arc<Mutex<PhpStats>> {
        Arc::clone(&self.stats)
    }
}

#[async_trait]
impl CompilerPass for PhpAnalyzerPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    fn version(&self) -> &str {
        // RFC 0170 predicates are part of the output; a test holds the literal to both versions.
        "php-analyzer/4+predicates/8"
    }

    fn cache_inputs(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.artifact_ids.iter().map(ToString::to_string).collect();
        ids.sort();
        ids.extend(self.constants.iter().map(|(k, v)| format!("const:{k}={v}")));
        ids
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        let mut parsed = Vec::new();
        for artifact_id in &self.artifact_ids {
            let json = match ctx.artifact_store.read(artifact_id) {
                Ok(Some(j)) => j,
                Ok(None) => continue,
                Err(e) => {
                    ctx.diagnostics
                        .lock()
                        .unwrap()
                        .warning("PHP001", format!("cannot read artifact {artifact_id}: {e}"));
                    continue;
                }
            };
            let data: PhpArtifactData = match serde_json::from_value(json["data"].clone()) {
                Ok(d) => d,
                Err(e) => {
                    ctx.diagnostics.lock().unwrap().warning(
                        "PHP002",
                        format!("malformed php payload in {artifact_id}: {e}"),
                    );
                    continue;
                }
            };
            let file = crate::php_syntax::parse(&data.path, &data.source);
            if file.parse_errors > 0 {
                ctx.diagnostics.lock().unwrap().warning(
                    "PHP003",
                    format!(
                        "{}: {} syntax error(s); declarations the parser recovered are kept",
                        data.path, file.parse_errors
                    ),
                );
            }
            parsed.push(Parsed {
                path: data.path,
                project: data.project,
                source: data.source,
                file,
            });
        }
        let (graph, stats) = compile(parsed, &self.constants);
        *self.stats.lock().unwrap() = stats;
        if graph.objects.is_empty() {
            return Ok(());
        }
        let knowledge = ekos_artifact::KnowledgeArtifact::new(&self.pass_id, vec![], graph);
        let json = serde_json::to_value(&knowledge)
            .map_err(|e| PassError::failed(format!("serialize KnowledgeArtifact: {e}")))?;
        ctx.artifact_store
            .write(&knowledge.id, &json)
            .map_err(|e| PassError::failed(format!("write artifact: {e}")))?;
        Ok(())
    }
}

// ── Ids ─────────────────────────────────────────────────────────────────────

fn v5(key: &str) -> KirId {
    KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, key.as_bytes()))
}

fn qualify(name: &str, project: Option<&str>) -> String {
    ekos_common::project::project_qualify(name, project)
}

/// A `File` object's id, as `ekos build` gives it.
pub fn file_kir_id(path: &str, project: Option<&str>) -> KirId {
    v5(&qualify(path, project))
}

pub fn php_class_kir_id(qualified: &str, project: Option<&str>) -> KirId {
    v5(&format!(
        "php-class:{}",
        qualify(&qualified.to_ascii_lowercase(), project)
    ))
}

fn php_symbol_kir_id(owner: &str, name: &str, project: Option<&str>) -> KirId {
    v5(&format!(
        "php-symbol:{}::{}",
        qualify(&owner.to_ascii_lowercase(), project),
        name.to_ascii_lowercase()
    ))
}

/// A `ModelTable` of `family`'s id (RFC 0209's scheme, family-qualified).
pub fn model_table_kir_id_in(family: &str, table: &str, project: Option<&str>) -> KirId {
    v5(&format!("model-table:{family}:{}", qualify(table, project)))
}

// ── The project ─────────────────────────────────────────────────────────────

/// `(file index, class index)`.
type ClassRef = (usize, usize);

/// Everything one project declares, for resolving across files.
struct Project<'a> {
    name: Option<&'a str>,
    files: Vec<&'a Parsed>,
    /// Case-folded qualified name → class.
    by_qualified: HashMap<String, ClassRef>,
    /// Case-folded short name → classes (for a name written without its namespace).
    by_short: HashMap<String, Vec<ClassRef>>,
    constants: BTreeMap<String, String>,
    /// Paths of every file, for includes.
    paths: BTreeSet<&'a str>,
}

impl<'a> Project<'a> {
    fn new(
        name: Option<&'a str>,
        files: Vec<&'a Parsed>,
        config: &BTreeMap<String, String>,
        stats: &mut PhpStats,
    ) -> Self {
        let mut by_qualified = HashMap::new();
        let mut by_short: HashMap<String, Vec<ClassRef>> = HashMap::new();
        let mut defined: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (fi, p) in files.iter().enumerate() {
            for (ci, c) in p.file.classes.iter().enumerate() {
                by_qualified
                    .entry(c.qualified.to_ascii_lowercase())
                    .or_insert((fi, ci));
                by_short
                    .entry(c.name.to_ascii_lowercase())
                    .or_default()
                    .push((fi, ci));
            }
            for (k, v) in &p.file.defines {
                defined.entry(k.clone()).or_default().insert(v.clone());
            }
        }
        // A constant defined with two different literals depends on the run: never folded.
        let mut constants: BTreeMap<String, String> = defined
            .into_iter()
            .filter_map(|(k, vs)| {
                let [v] = vs.into_iter().collect::<Vec<_>>().try_into().ok()?;
                Some((k, v))
            })
            .collect();
        for (k, v) in &constants {
            if k.ends_with("DB_PREFIX") {
                stats.constants.insert(k.clone(), format!("{v} (define)"));
            }
        }
        for (k, v) in config {
            constants.insert(k.clone(), v.clone());
            stats.constants.insert(k.clone(), format!("{v} (config)"));
        }
        let paths = files.iter().map(|p| p.path.as_str()).collect();
        Self {
            name,
            files,
            by_qualified,
            by_short,
            constants,
            paths,
        }
    }

    fn class(&self, r: ClassRef) -> &'a ClassDecl {
        &self.files[r.0].file.classes[r.1]
    }

    /// A type name as resolved by the reader: its qualified name, else a unique short name.
    fn resolve(&self, name: &str) -> Option<ClassRef> {
        let lower = name.to_ascii_lowercase();
        if let Some(r) = self.by_qualified.get(&lower) {
            return Some(*r);
        }
        let short = lower.rsplit('\\').next().unwrap_or(&lower);
        match self.by_short.get(short).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        }
    }

    /// `r` and its ancestors and traits, nearest first.
    fn chain(&self, r: ClassRef) -> Vec<ClassRef> {
        let mut out = Vec::new();
        let mut queue = VecDeque::from([r]);
        while let Some(c) = queue.pop_front() {
            if out.contains(&c) {
                continue;
            }
            out.push(c);
            let decl = self.class(c);
            queue.extend(
                decl.traits
                    .iter()
                    .chain(&decl.extends)
                    .chain(&decl.implements)
                    .filter_map(|n| self.resolve(n)),
            );
        }
        out
    }

    /// The nearest literal default of `$this->name`. An empty string is a declaration for
    /// subclasses to fill (`public $table_element = '';`), not a value: the search goes on.
    fn property(&self, r: ClassRef, name: &str) -> Option<String> {
        self.chain(r).into_iter().find_map(|c| {
            let v = self.class(c).properties.get(name)?.default.clone()?;
            (!v.is_empty()).then_some(v)
        })
    }

    fn class_constant(
        &self,
        own: Option<ClassRef>,
        other: Option<&str>,
        name: &str,
    ) -> Option<String> {
        let start = match other {
            Some(o) => self.resolve(o)?,
            None => own?,
        };
        self.chain(start)
            .into_iter()
            .find_map(|c| self.class(c).constants.get(name).cloned())
    }

    fn extends_base(&self, r: ClassRef, base: &str) -> bool {
        self.chain(r)
            .into_iter()
            .any(|c| self.class(c).name.eq_ignore_ascii_case(base))
    }
}

// ── Compile ─────────────────────────────────────────────────────────────────

/// Compile parsed files: pure, and independent of the order they come in.
pub fn compile(mut parsed: Vec<Parsed>, config: &BTreeMap<String, String>) -> (KirGraph, PhpStats) {
    parsed.sort_by(|a, b| (&a.project, &a.path).cmp(&(&b.project, &b.path)));
    let mut stats = PhpStats::default();
    let mut graph = KirGraph::new();
    let mut by_project: BTreeMap<Option<&str>, Vec<&Parsed>> = BTreeMap::new();
    for p in &parsed {
        by_project.entry(p.project.as_deref()).or_default().push(p);
    }
    for (name, files) in by_project {
        let project = Project::new(name, files, config, &mut stats);
        for fi in 0..project.files.len() {
            compile_file(&project, fi, &mut graph, &mut stats);
        }
        dolibarr_model(&project, &mut graph, &mut stats);
    }
    (graph, stats)
}

fn compile_file(project: &Project<'_>, fi: usize, graph: &mut KirGraph, stats: &mut PhpStats) {
    let p = project.files[fi];
    let file_id = file_kir_id(&p.path, project.name);
    stats.files += 1;
    stats.parse_errors += p.file.parse_errors;
    stats.files_with_errors += usize::from(p.file.parse_errors > 0);
    for (ci, c) in p.file.classes.iter().enumerate() {
        let (class_id, cited) = class_object(project, (fi, ci), graph, stats);
        graph.add_relationship(edge(RelationshipKind::Contains, file_id, class_id, cited));
        for m in &c.methods {
            stats.methods += 1;
            let id = php_symbol_kir_id(&c.qualified, &m.name, project.name);
            let obj = symbol_object(project, p, (id, "method"), m, Some((fi, ci)), stats)
                .with_property("owner", json!(c.qualified));
            let cited = add_with_evidence(obj, p, graph);
            graph.add_relationship(edge(RelationshipKind::Contains, class_id, id, cited));
        }
    }
    let script = FunctionDecl {
        name: p.path.clone(),
        sql: p.file.script_sql.clone(),
        start_line: 1,
        end_line: u32::try_from(p.source.lines().count())
            .unwrap_or(u32::MAX)
            .max(1),
        ..Default::default()
    };
    let functions = p.file.functions.iter().map(|f| (f, "function"));
    let script = (!script.sql.is_empty()).then_some((&script, "script"));
    for (f, kind) in functions.chain(script) {
        if kind == "script" {
            stats.scripts += 1;
        } else {
            stats.functions += 1;
        }
        let id = php_symbol_kir_id(&format!("{kind}:{}", p.path), &f.name, project.name);
        let mut obj = symbol_object(project, p, (id, kind), f, None, stats);
        if kind == "script" {
            obj.name = p.path.clone();
        }
        let cited = add_with_evidence(obj, p, graph);
        graph.add_relationship(edge(RelationshipKind::Contains, file_id, id, cited));
    }
    for inc in &p.file.includes {
        include_edge(project, p, inc, file_id, graph, stats);
    }
}

/// Adds `obj` with evidence at its span; returns that evidence, which edges resting on the same
/// declaration cite.
fn add_with_evidence(mut obj: KirObject, p: &Parsed, graph: &mut KirGraph) -> Vec<KirId> {
    crate::source_evidence::attach(&mut obj, &p.source, &p.path, graph);
    let cited = obj.evidence.clone();
    graph.add_object(obj);
    cited
}

/// A deterministic edge citing `evidence` (every PHP edge rests on a declaration or a line).
fn edge(kind: RelationshipKind, from: KirId, to: KirId, evidence: Vec<KirId>) -> KirRelationship {
    let mut rel = KirRelationship::deterministic(kind, from, to, "");
    rel.evidence = evidence;
    rel
}

fn span(start: u32, end: u32) -> Value {
    json!({ "start_line": start, "end_line": end })
}

fn class_object(
    project: &Project<'_>,
    r: ClassRef,
    graph: &mut KirGraph,
    stats: &mut PhpStats,
) -> (KirId, Vec<KirId>) {
    let p = project.files[r.0];
    let c = project.class(r);
    stats.classes += 1;
    let id = php_class_kir_id(&c.qualified, project.name);
    let mut obj = KirObject::new(&c.name, ObjectKind::Custom(PHP_CLASS_KIND.into()))
        .with_property("class_kind", json!(c.kind))
        .with_property("qualified_name", json!(c.qualified))
        .with_property("source_path", json!(p.path))
        .with_property("source_span", span(c.start_line, c.end_line))
        .with_property("method_count", json!(c.methods.len()));
    obj.id = id;
    let mut put = |k: &str, v: Value| {
        obj.properties.insert(k.into(), v);
    };
    if let Some(ns) = &c.namespace {
        put("namespace", json!(ns));
    }
    if !c.modifiers.is_empty() {
        put("modifiers", json!(c.modifiers));
    }
    if let Some(d) = c.doc.as_deref().filter(|d| !d.is_empty()) {
        put("description", json!(d));
    }
    if !c.constants.is_empty() {
        put("constants", json!(c.constants));
    }
    for key in ["table_element", "element"] {
        if let Some(v) = c.properties.get(key).and_then(|x| x.default.as_ref()) {
            put(key, json!(v));
        }
    }
    let mut external = Vec::new();
    let mut supertypes = Vec::new();
    for (names, kind) in [
        (&c.extends, RelationshipKind::Extends),
        (&c.implements, RelationshipKind::Custom("Implements".into())),
        (&c.traits, RelationshipKind::Custom("UsesTrait".into())),
    ] {
        for n in names {
            match project.resolve(n) {
                Some(target) if target != r => {
                    stats.supertypes_resolved += 1;
                    let to = php_class_kir_id(&project.class(target).qualified, project.name);
                    supertypes.push((kind.clone(), to));
                }
                _ => {
                    stats.supertypes_external += 1;
                    external.push(n.clone());
                }
            }
        }
    }
    if !external.is_empty() {
        obj.properties
            .insert("external_supertypes".into(), json!(external));
    }
    let cited = add_with_evidence(obj, p, graph);
    for (kind, to) in supertypes {
        graph.add_relationship(edge(kind, id, to, cited.clone()));
    }
    (id, cited)
}

fn symbol_object(
    project: &Project<'_>,
    p: &Parsed,
    (id, kind): (KirId, &str),
    f: &FunctionDecl,
    class: Option<ClassRef>,
    stats: &mut PhpStats,
) -> KirObject {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|x| {
            let mut s = String::new();
            if let Some(t) = &x.r#type {
                s.push_str(t);
                s.push(' ');
            }
            if x.by_reference {
                s.push('&');
            }
            if x.variadic {
                s.push_str("...");
            }
            s.push_str(&x.name);
            if let Some(d) = &x.default {
                s.push_str(" = ");
                s.push_str(d);
            }
            s
        })
        .collect();
    let short = f.name.rsplit('\\').next().unwrap_or(&f.name);
    let mut signature = format!("{short}({})", params.join(", "));
    if let Some(r) = &f.returns {
        signature.push_str(": ");
        signature.push_str(r);
    }
    let mut obj = KirObject::new(&f.name, ObjectKind::Custom(PHP_SYMBOL_KIND.into()))
        .with_property("symbol_kind", json!(kind))
        .with_property("source_path", json!(p.path))
        .with_property("source_span", span(f.start_line, f.end_line));
    obj.id = id;
    if kind != "script" {
        obj.properties.insert("signature".into(), json!(signature));
        obj.properties.insert("parameters".into(), json!(f.params));
    }
    let mut put = |k: &str, v: Value| {
        obj.properties.insert(k.into(), v);
    };
    if let Some(v) = &f.visibility {
        put("visibility", json!(v));
    }
    if f.is_static {
        put("static", json!(true));
    }
    if f.is_abstract {
        put("abstract", json!(true));
    }
    if let Some(r) = &f.returns {
        put("return_type", json!(r));
    }
    if let Some(d) = f.doc.as_deref().filter(|d| !d.is_empty()) {
        put("description", json!(d));
    }
    let (statements, predicates) = sql_of(project, class, &f.sql, stats);
    if !statements.is_empty() {
        let mut reads = BTreeSet::new();
        let mut writes = BTreeSet::new();
        for s in &statements {
            reads.extend(s.reads.iter().cloned());
            writes.extend(
                s.inserts
                    .iter()
                    .chain(&s.updates)
                    .chain(&s.deletes)
                    .cloned(),
            );
        }
        put("sql", json!(statements));
        if !reads.is_empty() {
            put("reads", json!(reads));
        }
        if !writes.is_empty() {
            put("writes", json!(writes));
        }
    }
    if !predicates.is_empty() {
        put("predicates", json!(predicates));
    }
    obj
}

/// The statements a body runs, and their RFC 0170 predicates.
fn sql_of(
    project: &Project<'_>,
    class: Option<ClassRef>,
    raw: &[RawSql],
    stats: &mut PhpStats,
) -> (Vec<EmbeddedSql>, Vec<crate::sql_predicates::PredicateSite>) {
    let mut out = Vec::new();
    let mut predicates = Vec::new();
    for r in raw {
        stats.sql_sites += 1;
        stats.sql_sites_truncated += usize::from(r.truncated);
        let mut seen = BTreeSet::new();
        for pieces in &r.alternatives {
            let (text, partial) = resolve_pieces(project, class, pieces);
            if !looks_like_sql(&text) || !seen.insert(text.clone()) {
                continue;
            }
            let fp = crate::mysql_footprint::statement(&text);
            let st = embedded(r.line, r.call.clone(), text, partial, fp);
            stats.sql_statements += 1;
            match st.status {
                "parsed" => stats.sql_parsed += 1,
                "partial" => stats.sql_partial += 1,
                _ => stats.sql_unparsed += 1,
            }
            if st.error.is_none() {
                predicates.extend(statement_predicates(&st.text, r.line));
            }
            out.push(st);
        }
    }
    (out, predicates)
}

/// Literal predicates of one statement, at the line of the call that runs it (the text was
/// assembled across lines, so a position inside it is not a source line).
fn statement_predicates(text: &str, line: u32) -> Vec<crate::sql_predicates::PredicateSite> {
    let dialect = sqlparser::dialect::MySqlDialect {};
    let Ok(stmts) = sqlparser::parser::Parser::parse_sql(&dialect, text) else {
        return vec![];
    };
    stmts
        .iter()
        .flat_map(crate::sql_predicates::statement_predicates)
        .filter(|p| !p.values.iter().any(|v| v.contains(PLACEHOLDER)))
        .map(|p| crate::sql_predicates::PredicateSite {
            line: u64::from(line),
            ..p
        })
        .collect()
}

/// The text `pieces` fold to, and whether any piece was a placeholder.
///
/// A value only known at run time stands where SQL expects an operand (`= ?`, `IN (?)`, `FROM ?`,
/// inside quotes, or glued to a name: `llx_?`) as the identifier [`PLACEHOLDER`]. Where a complete
/// clause precedes it — `… WHERE a = 1 ?`, a hook appending a run-time fragment — it is a fragment
/// of unknown SQL, kept as a comment so the known text still parses. Adjacent run-time pieces are
/// one placeholder.
fn resolve_pieces(
    project: &Project<'_>,
    class: Option<ClassRef>,
    pieces: &[Piece],
) -> (String, bool) {
    let mut text = String::new();
    let mut partial = false;
    let mut previous_unknown = false;
    for piece in pieces {
        let value = match piece {
            Piece::Text(t) => Some(t.clone()),
            Piece::Const(c) => project.constants.get(c).cloned(),
            Piece::Prop(n) => class.and_then(|r| project.property(r, n)),
            Piece::ClassConst(other, n) => project.class_constant(class, other.as_deref(), n),
            Piece::Unknown => None,
        };
        match value {
            Some(v) => {
                text.push_str(&v);
                previous_unknown = false;
            }
            None => {
                partial = true;
                if !previous_unknown {
                    text.push_str(placeholder_at(&text));
                }
                previous_unknown = true;
            }
        }
    }
    (text, partial)
}

/// Words after which SQL expects an operand or a name.
const EXPECTS_OPERAND: &[&str] = &[
    "SELECT", "DISTINCT", "FROM", "JOIN", "INTO", "UPDATE", "TABLE", "WHERE", "AND", "OR", "NOT",
    "ON", "BY", "SET", "IN", "LIKE", "LIMIT", "OFFSET", "AS", "IS", "VALUES", "BETWEEN", "WHEN",
    "THEN", "ELSE", "CASE", "HAVING", "EXISTS", "INTERVAL", "ESCAPE", "REGEXP",
];

/// What a run-time piece is written as after `before` (see [`resolve_pieces`]).
fn placeholder_at(before: &str) -> &'static str {
    if inside_quotes(before) {
        return PLACEHOLDER;
    }
    let Some(last) = before.chars().last() else {
        return PLACEHOLDER;
    };
    if !last.is_whitespace() {
        // Glued to a name or an operator (`llx_`, `=`, `(`): part of the token being written. A
        // closing quote or parenthesis ends an operand (inside quotes was decided above).
        // A number or `NULL` / `TRUE` / `FALSE` ends an operand: `… <= 2` then a filter.
        let ends_operand = trailing_word(before).is_some_and(|w| {
            w.parse::<u64>().is_ok()
                || ["NULL", "TRUE", "FALSE"]
                    .iter()
                    .any(|k| w.eq_ignore_ascii_case(k))
        });
        return if !ends_operand && (last.is_alphanumeric() || "_=<>(,+-*/%|.`!".contains(last)) {
            PLACEHOLDER
        } else {
            " /* ekos_expr */ "
        };
    }
    let trimmed = before.trim_end();
    let Some(prev) = trimmed.chars().last() else {
        return PLACEHOLDER;
    };
    if "=<>(,+-*/%|!".contains(prev) {
        return PLACEHOLDER;
    }
    let word = trailing_word(trimmed).unwrap_or_default();
    if EXPECTS_OPERAND.iter().any(|k| word.eq_ignore_ascii_case(k)) {
        PLACEHOLDER
    } else {
        "/* ekos_expr */ "
    }
}

/// The word `text` ends with (letters, digits, `_`), if it ends with one.
fn trailing_word(text: &str) -> Option<&str> {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()?
        .0;
    Some(&text[start..])
}

/// `before` ends inside a single- or double-quoted SQL string (`''` and backslash escapes).
fn inside_quotes(before: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = before.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == '\\' => {
                let _ = (q, chars.next());
            }
            Some(q) if c == q => {
                if chars.peek() == Some(&q) {
                    chars.next();
                } else {
                    quote = None;
                }
            }
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None => {}
        }
    }
    quote.is_some()
}

// ── Includes ────────────────────────────────────────────────────────────────

/// `a/./b/../c` → `a/c`; `None` when it climbs above the root.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// The file an include names: relative to the including file when written so, else by the
/// literal tail after the last run-time piece (`DOL_DOCUMENT_ROOT.'/core/lib/x.lib.php'`), which
/// must end exactly one observed path.
fn include_target<'a>(project: &Project<'a>, from: &str, inc: &Include) -> Option<&'a str> {
    let mut tail = String::new();
    for piece in &inc.pieces {
        match piece {
            Piece::Text(t) => tail.push_str(t),
            Piece::Const(c) => match project.constants.get(c) {
                Some(v) => tail.push_str(v),
                None => tail.clear(),
            },
            _ => tail.clear(),
        }
    }
    if !tail.to_ascii_lowercase().ends_with(".php") {
        return None;
    }
    if inc.relative_to_file {
        let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
        let path = normalize(&format!("{dir}/{tail}"))?;
        return project.paths.get(path.as_str()).copied();
    }
    let tail = normalize(&tail)?;
    let suffix = format!("/{tail}");
    let mut found = project
        .paths
        .iter()
        .filter(|p| **p == tail || p.ends_with(&suffix));
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

fn include_edge(
    project: &Project<'_>,
    p: &Parsed,
    inc: &Include,
    file_id: KirId,
    graph: &mut KirGraph,
    stats: &mut PhpStats,
) {
    stats.includes += 1;
    let Some(target) = include_target(project, &p.path, inc) else {
        return;
    };
    if target == p.path {
        return;
    }
    stats.includes_resolved += 1;
    let mut rel = KirRelationship::deterministic(
        RelationshipKind::DependsOn,
        file_id,
        file_kir_id(target, project.name),
        "php-include",
    );
    rel.properties.insert("via".into(), json!("include"));
    rel.properties.insert("line".into(), json!(inc.line));
    let fragment = crate::source_evidence::slice_lines(&p.source, inc.line.into(), inc.line.into());
    let ev = ekos_kir::KirEvidence::new(ekos_kir::SourceLocation::at(&p.path, inc.line), fragment);
    rel.evidence.push(ev.id);
    graph.add_evidence(ev);
    graph.add_relationship(rel);
}

// ── The Dolibarr application model ──────────────────────────────────────────

/// One model table being assembled: columns from the first class that declares them.
#[derive(Default)]
struct ModelAcc<'a> {
    columns: BTreeMap<String, Value>,
    classes: Vec<(&'a ClassDecl, &'a Parsed)>,
}

fn dolibarr_model(project: &Project<'_>, graph: &mut KirGraph, stats: &mut PhpStats) {
    let prefix = project
        .constants
        .get("MAIN_DB_PREFIX")
        .cloned()
        .unwrap_or_default();
    let mut tables: BTreeMap<String, ModelAcc<'_>> = BTreeMap::new();
    for (fi, p) in project.files.iter().enumerate() {
        for (ci, c) in p.file.classes.iter().enumerate() {
            if c.fields.is_empty() || !project.extends_base((fi, ci), DOLIBARR_BASE) {
                continue;
            }
            let Some(element) = project.property((fi, ci), "table_element") else {
                stats.models_without_table += 1;
                continue;
            };
            let acc = tables.entry(format!("{prefix}{element}")).or_default();
            for f in &c.fields {
                acc.columns
                    .entry(stored_column(f).to_string())
                    .or_insert_with(|| model_column(project, &prefix, p, f));
            }
            acc.classes.push((c, p));
        }
    }
    for (table, acc) in &tables {
        let id = model_table_kir_id_in(DOLIBARR_FAMILY, table, project.name);
        stats.model_tables += 1;
        stats.model_columns += acc.columns.len();
        let (first, p) = acc.classes[0];
        let lines = first.fields.iter().map(|f| f.line);
        let (start, end) = (lines.clone().min().unwrap_or(1), lines.max().unwrap_or(1));
        let class_names: Vec<&str> = acc
            .classes
            .iter()
            .map(|(c, _)| c.qualified.as_str())
            .collect();
        let mut obj = KirObject::new(table, ObjectKind::Custom(MODEL_TABLE.into()))
            .with_property("table_name", json!(table))
            .with_property("family", json!(DOLIBARR_FAMILY))
            .with_property("columns", json!(acc.columns))
            .with_property("column_count", json!(acc.columns.len()))
            .with_property("claim", json!("code"))
            .with_property("coverage", json!("partial"))
            .with_property("model_class", json!(first.qualified))
            .with_property("classes", json!(class_names))
            .with_property("source_path", json!(p.path))
            .with_property("source_span", span(start, end));
        obj.id = id;
        let cited = add_with_evidence(obj, p, graph);
        for (c, _) in &acc.classes {
            let mut rel = KirRelationship::deterministic(
                RelationshipKind::Custom("Models".into()),
                php_class_kir_id(&c.qualified, project.name),
                id,
                "model_class",
            );
            rel.properties.insert("role".into(), json!("model_class"));
            rel.evidence = cited.clone();
            graph.add_relationship(rel);
        }
        for (col, v) in &acc.columns {
            let Some(target) = v.get("references").and_then(Value::as_str) else {
                continue;
            };
            if !tables.contains_key(target) {
                continue;
            }
            let mut rel = KirRelationship::deterministic(
                RelationshipKind::References,
                id,
                model_table_kir_id_in(DOLIBARR_FAMILY, target, project.name),
                col,
            );
            rel.properties.insert("column".into(), json!(col));
            rel.evidence = cited.clone();
            graph.add_relationship(rel);
        }
    }
}

/// The table column a `$fields` entry is stored in: `nameintable` when it says (`'typeid' =>
/// array(…, 'nameintable' => 'fk_adherent_type')`), else the key. Keying the model by the key made
/// Dolibarr's `typeid`, `civility_id`, `country_id` and `status` look missing from `llx_adherent`
/// (RFC 0325).
fn stored_column(f: &FieldDecl) -> &str {
    f.attrs
        .get("nameintable")
        .map(String::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or(&f.column)
}

/// One `$fields` entry in `ModelTable.columns`' shape.
fn model_column(project: &Project<'_>, prefix: &str, p: &Parsed, f: &FieldDecl) -> Value {
    let mut c = serde_json::Map::new();
    let attr = |k: &str| f.attrs.get(k).map(String::as_str);
    if let Some(t) = attr("type") {
        c.insert("type".into(), json!(t));
        if let Some(r) = referenced_table(project, prefix, t) {
            c.insert("references".into(), json!(r));
        }
    }
    if let Some(l) = attr("label") {
        c.insert("business_name".into(), json!(l));
    }
    if stored_column(f) != f.column {
        c.insert("field".into(), json!(f.column));
    }
    if let Some(d) = attr("comment") {
        c.insert("description".into(), json!(d));
    }
    if attr("notnull") == Some("1") {
        c.insert("mandatory".into(), json!(true));
    }
    if let Some(d) = attr("default") {
        c.insert("default".into(), json!(d));
    }
    if attr("index") == Some("1") {
        c.insert("indexed".into(), json!(true));
    }
    if !f.values.is_empty() {
        c.insert("values".into(), json!(f.values));
    }
    c.insert("source".into(), json!(format!("{}:{}", p.path, f.line)));
    Value::Object(c)
}

/// `integer:Product:product/class/product.class.php` → the class's table;
/// `sellist:c_country:label:rowid` → the named table.
fn referenced_table(project: &Project<'_>, prefix: &str, ty: &str) -> Option<String> {
    let mut parts = ty.split(':');
    match parts.next()? {
        "integer" => {
            let class = project.resolve(parts.next()?)?;
            Some(format!(
                "{prefix}{}",
                project.property(class, "table_element")?
            ))
        }
        "sellist" | "chkbxlst" => Some(format!("{prefix}{}", parts.next()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, src: &str) -> Parsed {
        Parsed {
            path: path.into(),
            project: None,
            source: src.into(),
            file: crate::php_syntax::parse(path, src),
        }
    }

    fn kind(o: &KirObject) -> &str {
        match &o.kind {
            ObjectKind::Custom(k) => k,
            _ => "",
        }
    }

    const BASE: &str = r#"<?php
define('MAIN_DB_PREFIX', $p);
$p = 'llx_';
abstract class CommonObject {
    public $table_element;
    /** Fetch by id. */
    public function fetchCommon($id) {
        $sql = "SELECT rowid FROM ".MAIN_DB_PREFIX.$this->table_element." WHERE rowid = ".((int) $id);
        return $this->db->query($sql);
    }
}
"#;

    const PRODUCT: &str = r#"<?php
require_once DOL_DOCUMENT_ROOT.'/core/class/commonobject.class.php';
class Product extends CommonObject {
    public $table_element = 'product';
    public $fields = array('rowid' => array('type' => 'integer', 'label' => 'TechnicalID', 'notnull' => 1));
}
"#;

    const BOM: &str = r#"<?php
require_once DOL_DOCUMENT_ROOT.'/core/class/commonobject.class.php';
include __DIR__.'/../lib/bom.lib.php';
class BOM extends CommonObject implements Countable {
    const STATUS_DRAFT = 0;
    public $table_element = 'bom_bom';
    public $fields = array(
        'rowid' => array('type' => 'integer', 'label' => 'TechnicalID', 'notnull' => 1, 'comment' => 'Id'),
        'fk_product' => array('type' => 'integer:Product:product/class/product.class.php:1', 'label' => 'Product'),
        'status' => array('type' => 'integer', 'label' => 'Status', 'arrayofkeyval' => array(0 => 'Draft', 1 => 'Enabled')),
        'typeid' => array('type' => 'integer', 'label' => 'Type', 'nameintable' => 'fk_bom_type'),
    );
    public function validate() {
        $sql = "UPDATE ".MAIN_DB_PREFIX.$this->table_element." SET status = ".self::STATUS_DRAFT;
        $sql .= " WHERE fk_product IN (SELECT rowid FROM ".MAIN_DB_PREFIX."product WHERE tosell = 1)";
        $this->db->query($sql);
        $this->db->query("DELETE FROM ".MAIN_DB_PREFIX.$table." WHERE x = 1");
    }
}
"#;

    const PAGE: &str = "<?php\nrequire '../../main.inc.php';\n$resql = $db->query('SELECT label FROM '.MAIN_DB_PREFIX.\"c_country WHERE active = 1\");\n";

    fn graph() -> (KirGraph, PhpStats) {
        let files = vec![
            file("htdocs/bom/class/bom.class.php", BOM),
            file("htdocs/core/class/commonobject.class.php", BASE),
            file("htdocs/product/class/product.class.php", PRODUCT),
            file(
                "htdocs/bom/lib/bom.lib.php",
                "<?php function bom_prepare_head() {}",
            ),
            file("htdocs/admin/countries.php", PAGE),
        ];
        compile(files, &BTreeMap::new())
    }

    #[test]
    fn classes_methods_and_supertypes() {
        let (g, stats) = graph();
        let bom = g.objects.iter().find(|o| o.name == "BOM").unwrap();
        assert_eq!(bom.properties["class_kind"], "class");
        assert_eq!(bom.properties["external_supertypes"], json!(["Countable"]));
        let base = php_class_kir_id("CommonObject", None);
        assert!(
            g.relationships
                .iter()
                .any(|r| r.from == bom.id && r.to == base && r.kind == RelationshipKind::Extends)
        );
        let fetch = g.objects.iter().find(|o| o.name == "fetchCommon").unwrap();
        assert_eq!(fetch.properties["description"], "Fetch by id.");
        assert_eq!(fetch.properties["signature"], "fetchCommon($id)");
        // Declared in the base class without a default: run-time, never a table.
        assert_eq!(fetch.properties["sql"][0]["status"], "partial");
        assert!(!fetch.properties.contains_key("reads"));
        assert_eq!(stats.constants["MAIN_DB_PREFIX"], "llx_ (define)");
        assert_eq!(stats.parse_errors, 0);
    }

    #[test]
    fn sql_resolves_properties_constants_and_class_constants() {
        let (g, stats) = graph();
        let validate = g.objects.iter().find(|o| o.name == "validate").unwrap();
        let sql = &validate.properties["sql"];
        assert_eq!(
            sql[0]["text"],
            "UPDATE llx_bom_bom SET status = 0 WHERE fk_product IN (SELECT rowid FROM llx_product WHERE tosell = 1)"
        );
        assert_eq!(sql[0]["status"], "parsed");
        assert_eq!(validate.properties["writes"], json!(["llx_bom_bom"]));
        assert_eq!(validate.properties["reads"], json!(["llx_product"]));
        assert_eq!(sql[1]["status"], "partial");
        assert!(
            sql[1].get("deletes").is_none(),
            "a placeholder is never a table"
        );
        assert!(
            validate.properties["predicates"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
        );
        let page = g
            .objects
            .iter()
            .find(|o| kind(o) == PHP_SYMBOL_KIND && o.name == "htdocs/admin/countries.php")
            .unwrap();
        assert_eq!(page.properties["symbol_kind"], "script");
        assert_eq!(page.properties["reads"], json!(["llx_c_country"]));
        assert_eq!(stats.scripts, 1);
    }

    #[test]
    fn includes_resolve_by_tail_and_relative_path() {
        let (g, stats) = graph();
        let bom_file = file_kir_id("htdocs/bom/class/bom.class.php", None);
        let targets: std::collections::HashSet<KirId> = g
            .relationships
            .iter()
            .filter(|r| r.from == bom_file && r.kind == RelationshipKind::DependsOn)
            .map(|r| r.to)
            .collect();
        assert!(targets.contains(&file_kir_id(
            "htdocs/core/class/commonobject.class.php",
            None
        )));
        assert!(targets.contains(&file_kir_id("htdocs/bom/lib/bom.lib.php", None)));
        // `../../main.inc.php` is not observed.
        assert_eq!((stats.includes, stats.includes_resolved), (4, 3));
    }

    #[test]
    fn dolibarr_model_from_fields_and_table_element() {
        let (g, stats) = graph();
        let model = g
            .objects
            .iter()
            .find(|o| kind(o) == "ModelTable" && o.name == "llx_bom_bom")
            .unwrap();
        assert_eq!(model.properties["family"], DOLIBARR_FAMILY);
        assert_eq!(model.properties["coverage"], "partial");
        let cols = &model.properties["columns"];
        assert_eq!(cols["rowid"]["mandatory"], true);
        assert_eq!(cols["rowid"]["description"], "Id");
        assert_eq!(cols["fk_product"]["references"], "llx_product");
        assert_eq!(cols["status"]["values"]["1"], "Enabled");
        // `nameintable`: the column the field is stored in, the field's own name kept.
        assert!(cols.get("typeid").is_none());
        assert_eq!(cols["fk_bom_type"]["field"], "typeid");
        assert_eq!(stats.model_tables, 2);
        let product = model_table_kir_id_in(DOLIBARR_FAMILY, "llx_product", None);
        assert!(g.relationships.iter().any(|r| r.from == model.id
            && r.to == product
            && r.kind == RelationshipKind::References));
    }

    #[test]
    fn the_pass_version_names_the_logic_and_predicates_versions() {
        let pass = PhpAnalyzerPass::new("w", vec![], BTreeMap::new());
        assert_eq!(
            pass.version(),
            format!(
                "{LOGIC_VERSION}+{}",
                crate::sql_predicates::PREDICATES_VERSION
            )
        );
    }

    #[test]
    fn every_edge_cites_evidence() {
        let (g, _) = graph();
        assert!(!g.relationships.is_empty());
        for r in &g.relationships {
            assert!(
                !r.evidence.is_empty(),
                "{:?} {} -> {}",
                r.kind,
                r.from.0,
                r.to.0
            );
            assert!(
                r.evidence
                    .iter()
                    .all(|e| g.evidence.iter().any(|x| x.id == *e))
            );
        }
    }

    #[test]
    fn output_does_not_depend_on_input_order() {
        let a = graph().0;
        let files = vec![
            file("htdocs/admin/countries.php", PAGE),
            file("htdocs/product/class/product.class.php", PRODUCT),
            file(
                "htdocs/bom/lib/bom.lib.php",
                "<?php function bom_prepare_head() {}",
            ),
            file("htdocs/core/class/commonobject.class.php", BASE),
            file("htdocs/bom/class/bom.class.php", BOM),
        ];
        let b = compile(files, &BTreeMap::new()).0;
        let ids = |g: &KirGraph| {
            g.objects
                .iter()
                .map(|o| (o.id, o.properties.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&a), ids(&b));
        assert_eq!(a.relationships.len(), b.relationships.len());
    }

    #[test]
    fn a_run_time_piece_is_an_operand_or_a_fragment_by_position() {
        for (before, want) in [
            ("SELECT a FROM t WHERE id = ", PLACEHOLDER),
            ("SELECT a FROM llx_", PLACEHOLDER),
            ("SELECT a FROM t WHERE b IN (", PLACEHOLDER),
            ("SELECT a FROM t WHERE c = 'x", PLACEHOLDER),
            ("SELECT a FROM ", PLACEHOLDER),
            ("SELECT a FROM t WHERE a = 1 ", "/* ekos_expr */ "),
            ("SELECT a FROM t WHERE a IN (1, 2)", " /* ekos_expr */ "),
            ("SELECT a FROM t WHERE c = 'it''s' ", "/* ekos_expr */ "),
            ("SELECT a FROM t WHERE c <> ''", " /* ekos_expr */ "),
            ("SELECT a FROM t WHERE b <= 2", " /* ekos_expr */ "),
            ("SELECT a FROM t WHERE b IS NULL", " /* ekos_expr */ "),
            ("DELETE FROM llx_accounting_bookkeeping", PLACEHOLDER),
        ] {
            assert_eq!(placeholder_at(before), want, "{before}");
        }
    }

    #[test]
    fn every_kind_is_registered() {
        for k in KINDS {
            assert!(
                ekos_kir::custom_kinds::REGISTRY
                    .iter()
                    .any(|r| r.name == *k && r.structurally_keyed),
                "{k}"
            );
        }
    }
}
