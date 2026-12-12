//! RFC 0214 — source-estate documentation: Markdown + Mermaid pages about a database estate,
//! from the ledger only.
//!
//! Pure: [`build`] turns objects, relationships and what the CLI read beside the ledger (review
//! scope, sign-offs, licences, provenance) into pages in the RFC 0208 page format — front matter
//! `title`/`order`/`ekos_generated: true`, `<dir>/index.md` the parent of the other pages in
//! `<dir>` — which the lakehouse-docs publishers read unchanged.
//!
//! Two gates run here, at render time:
//! * **No values.** A column profile contributes counts only (nulls, distinct, rows); `min`,
//!   `max` and seed rows are never read.
//! * **Licences.** Text (descriptions, business names, check expressions, statement conditions)
//!   is shown only when every source it came from has a known licence; otherwise it is dropped
//!   and counted, and the home page says so.
//!
//! RFC 0254 §3.6 adds the analyst's sections to each table page (the *source passport*,
//! [`passport`]).

pub mod guide;
mod models;
mod passport;
mod registers;
mod talend;
pub mod twin;

pub use talend::assessment_markdown;

pub use passport::{PassportInput, QuestionState, decision_words};

use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Bump when the output of [`build`] changes for the same input.
pub const ESTATE_VERSION: u32 = 5;

/// Where a table stands in the RFC 0213 scope review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeEntry {
    pub in_scope: bool,
    /// business, transient, import, log, config, translation, …
    pub class: String,
    /// A person decided it (else it is the review's proposal).
    pub decided: bool,
}

/// One review subject's state, for the home page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectLine {
    pub subject: String,
    pub items: usize,
    pub blocking: usize,
    /// none, valid, stale, revoked
    pub state: String,
    pub signed_by: Option<String>,
    /// When it was signed (RFC 0296: the decision record's date).
    pub signed_at: Option<String>,
    /// Why a stale sign-off no longer holds, or why it was revoked.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Provenance {
    pub project: String,
    pub committed_at: Option<String>,
    pub git_head: Option<String>,
}

pub struct EstateInput<'a> {
    /// The latest version of every object.
    pub objects: &'a [KirObject],
    pub relationships: &'a [KirRelationship],
    /// Lower-case table name → scope. A table missing here counts as in scope.
    pub scope: &'a BTreeMap<String, ScopeEntry>,
    pub subjects: &'a [SubjectLine],
    /// Source or database name → SPDX id, `unknown` or `none`.
    pub licences: &'a BTreeMap<String, String>,
    pub provenance: &'a Provenance,
    /// The current conflict ids (`.ekos/conflicts/current.json`); `None` = all.
    pub current_conflicts: Option<&'a BTreeSet<String>>,
    /// Diagram size cap (RFC 0214 §3.3).
    pub max_er_tables: usize,
    /// RFC 0233: the last commit's integrity index, as the CLI translated it; `None` = no index.
    pub integrity: Option<&'a IntegritySummary>,
    /// RFC 0254 §3.6: what the passport sections read beside the ledger.
    pub passport: &'a PassportInput,
}

/// RFC 0233 — the integrity index's headline numbers and its error and warning findings. A small
/// local mirror of `ekos_semantic::xref::Report` (the CLI translates), as `ArchitectureConfidence`
/// mirrors the recovery crate's evaluation report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IntegritySummary {
    pub computed_at: Option<String>,
    pub resolution: Option<f64>,
    pub cross_system_resolution: Option<f64>,
    pub cycles: usize,
    /// (kind, count) of unused tables and views.
    pub orphans: Vec<(String, usize)>,
    /// (language family, one line: coverage beside dynamic share, or why unsupported).
    pub reachability: Vec<(String, String)>,
    pub findings: Vec<IntegrityRow>,
}

/// One error or warning finding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrityRow {
    pub severity: String,
    pub kind: String,
    /// The name the reference wrote.
    pub target: String,
    /// `file:line`, or the referring object.
    pub location: String,
    pub reason: String,
}

/// One page: a path under the docs root and its full text (front matter included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstatePage {
    pub path: String,
    pub title: String,
    pub body: String,
}

/// Whether a licence lets its source's text be published.
pub fn licence_allows_text(licence: &str) -> bool {
    !matches!(licence, "" | "unknown" | "none")
}

/// The SPDX id a licence file's text states, recognised by the phrases each licence carries.
pub fn detect_licence(text: &str) -> Option<&'static str> {
    // A licence names itself in its title; its body may name others (the GPL-2.0 text mentions the
    // Library GPL), so only the opening is read.
    let head: String = text.chars().take(600).collect();
    let t = head.to_ascii_lowercase();
    let has = |s: &str| t.contains(s);
    if has("gnu affero general public license") {
        Some("AGPL-3.0")
    } else if has("gnu lesser general public license") || has("gnu library general public license")
    {
        Some(if has("version 3") {
            "LGPL-3.0"
        } else {
            "LGPL-2.1"
        })
    } else if has("gnu general public license") {
        Some(if has("version 3") {
            "GPL-3.0"
        } else {
            "GPL-2.0"
        })
    } else if has("apache license") && has("version 2.0") {
        Some("Apache-2.0")
    } else if has("mozilla public license") && has("2.0") {
        Some("MPL-2.0")
    } else if has("eclipse public license") {
        Some(if has("2.0") { "EPL-2.0" } else { "EPL-1.0" })
    } else if has("permission is hereby granted, free of charge") {
        Some("MIT")
    } else if has("redistribution and use in source and binary forms") {
        Some("BSD-3-Clause")
    } else if has("creative commons attribution-sharealike") {
        Some("CC-BY-SA-4.0")
    } else if has("creative commons attribution") {
        Some("CC-BY-4.0")
    } else {
        None
    }
}

// ── small readers ──────────────────────────────────────────────────────────────────────────────

fn custom(o: &KirObject) -> Option<&str> {
    match &o.kind {
        ObjectKind::Custom(k) => Some(k.as_str()),
        _ => None,
    }
}

fn prop<'a>(o: &'a KirObject, k: &str) -> Option<&'a str> {
    o.properties.get(k).and_then(Value::as_str)
}

fn strings(o: &KirObject, k: &str) -> Vec<String> {
    o.properties
        .get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Escape a value for a Markdown table cell.
fn cell(s: &str) -> String {
    s.replace('\r', "")
        .replace('|', "\\|")
        .replace('\n', "<br>")
}

fn code(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!("`{}`", cell(&s.replace('`', "'")))
    }
}

/// RFC 0298 R9/R13: mostly empty columns become a sentence, uniform ones a line above.
fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    crate::md::table(headers, rows)
}

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn front(title: &str, order: usize) -> String {
    format!(
        "---\ntitle: {}\norder: {order}\nekos_generated: true\nekos_estate_version: {ESTATE_VERSION}\n---\n\n",
        yaml_str(title)
    )
}

fn manual(id: &str, default: &str) -> String {
    format!("<!-- ekos:manual id=\"{id}\" -->\n{default}\n<!-- /ekos:manual -->\n")
}

/// A Mermaid identifier.
fn m_id(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// A relative link from one page to another, both paths under the docs root.
fn link(from: &str, to: &str, text: &str) -> String {
    let depth = from.matches('/').count();
    format!("[{}]({}{to})", cell(text), "../".repeat(depth))
}

/// A table name as one key: SQL quotes removed, upper case (`"AD_ClientShare"` = `AD_CLIENTSHARE`).
pub fn table_key(name: &str) -> String {
    name.trim()
        .trim_matches('"')
        .trim_matches('`')
        .to_ascii_uppercase()
}

/// A table's functional area: its name up to the first `_`.
pub fn area_of(table: &str) -> String {
    match table.split_once('_') {
        Some((p, _)) if !p.is_empty() => p.to_ascii_uppercase(),
        _ => "OTHER".into(),
    }
}

// ── the model ──────────────────────────────────────────────────────────────────────────────────

struct Fk<'a> {
    from: String,
    to: String,
    rel: &'a KirRelationship,
}

struct Model<'a> {
    input: &'a EstateInput<'a>,
    /// Upper-case name → the table object documented for it.
    tables: BTreeMap<String, &'a KirObject>,
    fks: Vec<Fk<'a>>,
    model_tables: HashMap<String, &'a KirObject>,
    write_behaviour: HashMap<String, &'a KirObject>,
    changes: HashMap<String, Vec<&'a KirObject>>,
    conflicts: HashMap<String, Vec<&'a KirObject>>,
    readers: HashMap<String, BTreeSet<(String, String)>>,
    writers: HashMap<String, BTreeSet<(String, String)>>,
    routines: BTreeMap<String, Vec<&'a KirObject>>,
    statements: HashMap<KirId, Vec<&'a KirObject>>,
    callers: HashMap<KirId, BTreeSet<(String, String)>>,
    dropped: std::cell::RefCell<BTreeMap<String, usize>>,
    passport: passport::Index<'a>,
}

/// Which table object documents a name: live first, then a DDL table with a dialect (never a
/// table recovered from a PDF), the `oracle` dialect before others, then the lowest id.
fn better(a: &KirObject, b: &KirObject) -> bool {
    // Of two live copies of one table (the source and a ClickHouse copy), the one that declares a
    // primary key: an engine without declared keys (QA) would show the page with none.
    let declares_keys = |o: &KirObject| {
        o.properties
            .get("primary_key")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    let rank = |o: &KirObject| {
        (
            prop(o, "origin") != Some("live"),
            !declares_keys(o),
            prop(o, "dialect") != Some("oracle"),
            o.id.to_string(),
        )
    };
    rank(a) < rank(b)
}

/// Keep the better of two objects for one key ([`better`]).
fn keep_better<'a>(map: &mut HashMap<String, &'a KirObject>, key: String, o: &'a KirObject) {
    if map.get(&key).is_none_or(|cur| better(o, cur)) {
        map.insert(key, o);
    }
}

fn by_better(a: &KirObject, b: &KirObject) -> std::cmp::Ordering {
    if better(a, b) {
        std::cmp::Ordering::Less
    } else if better(b, a) {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

impl<'a> Model<'a> {
    fn new(input: &'a EstateInput<'a>) -> Self {
        let mut m = Self {
            input,
            tables: BTreeMap::new(),
            fks: Vec::new(),
            model_tables: HashMap::new(),
            write_behaviour: HashMap::new(),
            changes: HashMap::new(),
            conflicts: HashMap::new(),
            readers: HashMap::new(),
            writers: HashMap::new(),
            routines: BTreeMap::new(),
            statements: HashMap::new(),
            callers: HashMap::new(),
            dropped: Default::default(),
            passport: passport::Index::new(input.objects, input.current_conflicts, input.passport),
        };
        let mut tables: HashMap<String, &KirObject> = HashMap::new();
        for o in input.objects {
            if o.kind == ObjectKind::Table {
                // Live, or DDL with a dialect; a table read from a PDF is not one here.
                if prop(o, "origin") == Some("live") || prop(o, "dialect").is_some() {
                    keep_better(&mut tables, table_key(&o.name), o);
                }
            } else {
                m.add_object(o);
            }
        }
        m.tables = tables.into_iter().collect();
        let by_id: HashMap<KirId, &KirObject> = input.objects.iter().map(|o| (o.id, o)).collect();
        // Every copy of a documented table maps to its page: a foreign key the source declares
        // is shown even when another database's copy is the one documented (QA).
        let chosen: HashMap<KirId, String> = input
            .objects
            .iter()
            .filter(|o| o.kind == ObjectKind::Table)
            .filter(|o| prop(o, "origin") == Some("live") || prop(o, "dialect").is_some())
            .map(|o| (o.id, table_key(&o.name)))
            .filter(|(_, k)| m.tables.contains_key(k))
            .collect();
        let mut seen = BTreeSet::new();
        for r in input.relationships {
            m.add_relationship(r, &by_id, &chosen, &mut seen);
        }
        m.sort();
        m
    }

    fn add_object(&mut self, o: &'a KirObject) {
        let table = |k: &str| prop(o, k).map(table_key);
        match custom(o) {
            Some("ModelTable") => {
                if let Some(t) = table("table_name") {
                    self.model_tables.insert(t, o);
                }
            }
            Some("WriteBehaviour") => {
                if let Some(t) = table("table") {
                    keep_better(&mut self.write_behaviour, t, o);
                }
            }
            Some("SchemaChange") => {
                if let Some(t) = table("table") {
                    self.changes.entry(t).or_default().push(o);
                }
            }
            Some("ConflictingEvidence") => {
                let current = self
                    .input
                    .current_conflicts
                    .is_none_or(|c| c.contains(&o.id.to_string()));
                if let (true, Some("open"), Some(t)) =
                    (current, prop(o, "status"), table("subject_name"))
                {
                    self.conflicts.entry(t).or_default().push(o);
                }
            }
            Some(k @ ("Procedure" | "View" | "Trigger")) => self.add_code(k, o),
            _ => {}
        }
    }

    /// A routine, view or trigger: what it reads and writes, and a routine itself.
    fn add_code(&mut self, kind: &str, o: &'a KirObject) {
        let who = (kind.to_string(), o.name.clone());
        for t in strings(o, "reads") {
            self.readers
                .entry(table_key(&t))
                .or_default()
                .insert(who.clone());
        }
        let mut written: Vec<String> = ["writes", "inserts", "updates", "deletes"]
            .iter()
            .flat_map(|k| strings(o, k))
            .collect();
        if kind == "Trigger" {
            written.extend(prop(o, "table").map(str::to_string));
        }
        for t in written {
            self.writers
                .entry(table_key(&t))
                .or_default()
                .insert(who.clone());
        }
        if kind == "Procedure" {
            self.routines.entry(table_key(&o.name)).or_default().push(o);
        }
    }

    fn add_relationship(
        &mut self,
        r: &'a KirRelationship,
        by_id: &HashMap<KirId, &'a KirObject>,
        chosen: &HashMap<KirId, String>,
        seen: &mut BTreeSet<(String, String, String)>,
    ) {
        match &r.kind {
            RelationshipKind::ForeignKey => {
                let (Some(f), Some(t)) = (chosen.get(&r.from), chosen.get(&r.to)) else {
                    return;
                };
                let label = r
                    .properties
                    .get("fk_desc")
                    .or_else(|| r.properties.get("constraint"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if seen.insert((f.clone(), t.clone(), label)) {
                    self.fks.push(Fk {
                        from: f.clone(),
                        to: t.clone(),
                        rel: r,
                    });
                }
            }
            RelationshipKind::Contains => {
                if let Some(s) = by_id
                    .get(&r.to)
                    .filter(|o| custom(o) == Some("ProcedureStatement"))
                {
                    self.statements.entry(r.from).or_default().push(s);
                }
            }
            RelationshipKind::Calls => {
                if let Some(c) = by_id.get(&r.from) {
                    self.callers
                        .entry(r.to)
                        .or_default()
                        .insert((c.kind.to_string(), c.name.clone()));
                }
            }
            _ => {}
        }
    }

    /// Every list in a fixed order, whatever order the ledger returned.
    fn sort(&mut self) {
        for v in self.routines.values_mut() {
            v.sort_by(|a, b| by_better(a, b));
        }
        for v in self.changes.values_mut() {
            v.sort_by(|a, b| {
                (prop(b, "applied_at"), b.id.to_string())
                    .cmp(&(prop(a, "applied_at"), a.id.to_string()))
            });
        }
        for v in self.conflicts.values_mut() {
            v.sort_by(|a, b| (&a.name, a.id.to_string()).cmp(&(&b.name, b.id.to_string())));
        }
        self.fks.sort_by(|a, b| {
            (&a.from, &a.to, a.rel.id.to_string()).cmp(&(&b.from, &b.to, b.rel.id.to_string()))
        });
        for v in self.statements.values_mut() {
            v.sort_by_key(|s| {
                (
                    s.properties
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    s.id.to_string(),
                )
            });
        }
    }

    /// The sources an object's text came from.
    fn sources_of(o: &KirObject) -> Vec<String> {
        let mut s: Vec<String> = strings(o, "sources");
        for k in ["source", "database"] {
            if let Some(v) = prop(o, k).filter(|v| !s.iter().any(|x| x == v)) {
                s.push(v.to_string());
            }
        }
        s
    }

    /// `text` when every source of `o` has a known licence; otherwise `None`, counted.
    fn text(&self, o: &KirObject, text: Option<&str>) -> Option<String> {
        let text = text.filter(|t| !t.trim().is_empty())?;
        let sources = Self::sources_of(o);
        let ok = !sources.is_empty()
            && sources.iter().all(|s| {
                licence_allows_text(self.input.licences.get(s).map_or("unknown", String::as_str))
            });
        if ok {
            Some(text.to_string())
        } else {
            let key = if sources.is_empty() {
                "(no source)".to_string()
            } else {
                sources.join("+")
            };
            *self.dropped.borrow_mut().entry(key).or_default() += 1;
            None
        }
    }

    fn scope(&self, table: &str) -> ScopeEntry {
        self.input
            .scope
            .get(&table.to_ascii_lowercase())
            .cloned()
            .unwrap_or(ScopeEntry {
                in_scope: true,
                class: "unclassified".into(),
                decided: false,
            })
    }

    fn in_scope(&self, table: &str) -> bool {
        self.scope(table).in_scope
    }

    fn table_path(&self, table: &str) -> String {
        format!("data-model/{}/{}.md", slug(&area_of(table)), slug(table))
    }

    fn area_path(area: &str) -> String {
        format!("data-model/{}/index.md", slug(area))
    }

    /// A link to a table's page when it has one, else its name in code.
    fn table_ref(&self, from: &str, table: &str) -> String {
        if self.tables.contains_key(table) && self.in_scope(table) {
            link(from, &self.table_path(table), table)
        } else {
            code(table)
        }
    }

    /// Every statement under a routine, nested ones included, in source order (a statement's
    /// `index` is its pre-order position in the routine).
    fn descendants(&self, routine: KirId) -> Vec<&'a KirObject> {
        let mut out = Vec::new();
        let mut stack = vec![routine];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = stack.pop() {
            for s in self.statements.get(&id).into_iter().flatten() {
                if seen.insert(s.id) {
                    out.push(*s);
                    stack.push(s.id);
                }
            }
        }
        out.sort_by_key(|s| {
            (
                s.properties
                    .get("index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                s.id.to_string(),
            )
        });
        out
    }

    fn routine_path(name: &str) -> String {
        format!("logic/{}.md", slug(name))
    }
}

// ── ER diagrams ────────────────────────────────────────────────────────────────────────────────

/// An `erDiagram` over `tables` with the FKs among them — only those touching `center` when one
/// is given (a table's neighbourhood is a star, not every key among its neighbours). Over `cap`
/// tables, the most connected ones are drawn; the rest are returned for the page to list.
fn er(
    model: &Model,
    tables: &BTreeSet<String>,
    cap: usize,
    center: Option<&str>,
) -> (String, Vec<String>) {
    let fks: Vec<&Fk> = model
        .fks
        .iter()
        .filter(|f| tables.contains(&f.from) && tables.contains(&f.to))
        .filter(|f| center.is_none_or(|c| f.from == c || f.to == c))
        .collect();
    let mut degree: BTreeMap<&str, usize> = tables.iter().map(|t| (t.as_str(), 0)).collect();
    for f in &fks {
        *degree.entry(&f.from).or_default() += 1;
        *degree.entry(&f.to).or_default() += 1;
    }
    let mut ranked: Vec<(&str, usize)> = degree.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let drawn: BTreeSet<&str> = ranked.iter().take(cap).map(|(t, _)| *t).collect();
    let left: Vec<String> = ranked
        .iter()
        .skip(cap)
        .map(|(t, _)| t.to_string())
        .collect();
    let mut body = String::from("```mermaid\nerDiagram\n");
    let mut edges = BTreeSet::new();
    for f in fks {
        if drawn.contains(f.from.as_str()) && drawn.contains(f.to.as_str()) {
            edges.insert((f.to.clone(), f.from.clone()));
        }
    }
    for (parent, child) in &edges {
        body.push_str(&format!(
            "  {} ||--o{{ {} : \"\"\n",
            m_id(parent),
            m_id(child)
        ));
    }
    let linked: BTreeSet<&str> = edges
        .iter()
        .flat_map(|(a, b)| [a.as_str(), b.as_str()])
        .collect();
    for t in &drawn {
        if !linked.contains(t) {
            body.push_str(&format!("  {} {{\n  }}\n", m_id(t)));
        }
    }
    body.push_str("```\n");
    (body, left)
}

// ── pages ──────────────────────────────────────────────────────────────────────────────────────

fn page(path: String, title: &str, order: usize, body: String) -> EstatePage {
    EstatePage {
        body: format!("{}# {title}\n\n{body}", front(title, order)),
        title: title.to_string(),
        path,
    }
}

fn table_page(m: &Model, name: &str, t: &KirObject, order: usize) -> EstatePage {
    let path = m.table_path(name);
    let mt = m.model_tables.get(name).copied();
    let mut b = String::new();
    let sc = m.scope(name);
    let desc = m
        .text(t, prop(t, "description"))
        .or_else(|| mt.and_then(|mt| m.text(mt, prop(mt, "description"))));
    if let Some(d) = desc {
        b.push_str(&format!("{d}\n\n"));
    }
    let area = area_of(name);
    b.push_str(&format!(
        "Area {} · class **{}**{} · ",
        link(&path, &Model::area_path(&area), &area),
        sc.class,
        if sc.decided {
            " (reviewed)"
        } else {
            " (proposed)"
        }
    ));
    match prop(t, "origin") {
        Some("live") => b.push_str(&format!(
            "read from database `{}` (owner `{}`)",
            prop(t, "database").unwrap_or("?"),
            prop(t, "owner").unwrap_or("?")
        )),
        _ => b.push_str(&format!("from DDL ({})", prop(t, "dialect").unwrap_or("?"))),
    }
    if let Some(rows) = t
        .properties
        .get("profile")
        .and_then(|p| p.get("row_count"))
        .and_then(Value::as_u64)
    {
        b.push_str(&format!(" · {rows} row(s) when profiled"));
    }
    b.push_str("\n\n");
    if let Some(mt) = mt {
        b.push_str(&format!(
            "Application model: `{}`{}.\n\n",
            prop(mt, "model_class").unwrap_or("?"),
            prop(mt, "access_level")
                .map(|a| format!(", access level {a}"))
                .unwrap_or_default()
        ));
    }
    b.push_str(&passport::row_section(m, name, t));

    b.push_str(&column_section(m, name, t, mt, &path));

    let checks: Vec<Vec<String>> = t
        .properties
        .get("check_constraints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let expr = m.text(t, c.get("expression").and_then(Value::as_str))?;
            Some(vec![
                code(c.get("name").and_then(Value::as_str).unwrap_or("")),
                code(&expr),
            ])
        })
        .collect();
    if !checks.is_empty() {
        b.push_str("## Check constraints\n\n");
        b.push_str(&table(&["name", "expression"], &checks));
        b.push('\n');
    }

    // Keys and the neighbourhood.
    let out: Vec<&Fk> = m.fks.iter().filter(|f| f.from == name).collect();
    let inc: Vec<&Fk> = m.fks.iter().filter(|f| f.to == name).collect();
    let fk_row = |f: &Fk, other: &str| {
        vec![
            m.table_ref(&path, other),
            cell(
                f.rel
                    .properties
                    .get("fk_desc")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            ),
            cell(
                f.rel
                    .properties
                    .get("on_delete")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            ),
        ]
    };
    b.push_str("## Keys and references\n");
    b.push_str(&passport::engine_limit(
        m.input.objects,
        ekos_kir::source_capabilities::Capability::DeclaredKeys,
    ));
    b.push_str("\n**Declared — references**\n\n");
    let rows: Vec<Vec<String>> = out.iter().map(|f| fk_row(f, &f.to)).collect();
    b.push_str(&table(&["table", "columns", "on delete"], &rows));
    b.push_str("\n**Declared — referenced by**\n\n");
    let rows: Vec<Vec<String>> = inc.iter().map(|f| fk_row(f, &f.from)).collect();
    b.push_str(&table(&["table", "columns", "on delete"], &rows));
    b.push_str(&passport::inferred_references(m, name, &path));
    let mut hood: BTreeSet<String> = out.iter().map(|f| f.to.clone()).collect();
    hood.extend(inc.iter().map(|f| f.from.clone()));
    if !hood.is_empty() {
        hood.insert(name.to_string());
        let (diagram, left) = er(m, &hood, m.input.max_er_tables, Some(name));
        b.push('\n');
        b.push_str(&diagram);
        if !left.is_empty() {
            b.push_str(&format!("\n{} more neighbour(s) not drawn.\n", left.len()));
        }
    }
    b.push('\n');
    b.push_str(&passport::codes_section(m, name, t));

    // How rows change.
    if let Some(w) = m.write_behaviour.get(name) {
        b.push_str("## How it changes\n\n");
        b.push_str(&format!(
            "- updates: **{}**\n- deletes: **{}**\n- change log: **{}**\n- evidence: {} citation(s)\n",
            prop(w, "update_class").unwrap_or("unknown"),
            strings(w, "delete_classes").join(", "),
            prop(w, "change_log").unwrap_or("unknown"),
            w.properties
                .get("citation_count")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        ));
        b.push_str(&passport::change_lines(m, name, w));
        b.push('\n');
    }
    let interaction = passport::interaction_section(m, name, &path);
    if let Some(section) = &interaction {
        b.push_str(section);
    }
    for (title, map) in [("Read by", &m.readers), ("Written by", &m.writers)]
        .into_iter()
        .filter(|_| interaction.is_none())
    {
        if let Some(who) = map.get(name) {
            b.push_str(&format!("## {title}\n\n"));
            let rows: Vec<Vec<String>> = who
                .iter()
                .map(|(k, n)| {
                    let shown = if k == "Procedure" && m.routines.contains_key(&table_key(n)) {
                        link(&path, &Model::routine_path(n), n)
                    } else {
                        code(n)
                    };
                    vec![k.clone(), shown]
                })
                .collect();
            b.push_str(&table(&["kind", "name"], &rows));
            b.push('\n');
        }
    }

    if let Some(ch) = m.changes.get(name) {
        b.push_str(&format!(
            "## Schema history\n\n{} change(s); the latest:\n\n",
            ch.len()
        ));
        let rows: Vec<Vec<String>> = ch
            .iter()
            .take(15)
            .map(|c| {
                vec![
                    cell(prop(c, "applied_at").unwrap_or("")),
                    cell(prop(c, "release").unwrap_or("")),
                    code(prop(c, "operation").unwrap_or("")),
                    cell(
                        c.properties
                            .get("column")
                            .and_then(|v| v.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    ),
                    cell(&strings(c, "tickets").join(", ")),
                ]
            })
            .collect();
        b.push_str(&table(
            &["applied", "release", "operation", "column", "tickets"],
            &rows,
        ));
        b.push('\n');
    }
    b.push_str(&passport::assumptions_section(m, name));
    // Code-vs-data findings are in "What the code assumes" above.
    let cs: Vec<&&KirObject> = m
        .conflicts
        .get(name)
        .into_iter()
        .flatten()
        .filter(|c| prop(c, "conflict_type") != Some("code_vs_data"))
        .collect();
    if !cs.is_empty() {
        b.push_str("## Open conflicts\n\n");
        let rows: Vec<Vec<String>> = cs
            .iter()
            .map(|c| {
                vec![
                    code(prop(c, "conflict_type").unwrap_or("")),
                    code(prop(c, "attribute").unwrap_or("")),
                    cell(prop(c, "explanation").unwrap_or("unexplained")),
                ]
            })
            .collect();
        b.push_str(&table(&["type", "attribute", "explanation"], &rows));
        b.push('\n');
    }
    b.push_str(&passport::people_section(m, name));
    b.push_str(&passport::questions_section(m, name));
    b.push_str("## Notes\n\n");
    b.push_str(&manual(
        &format!("table.{}.notes", slug(name)),
        "_Business notes about this table._",
    ));
    page(path, name, order, b)
}

/// The columns a declared foreign key of `table` names on its own side, upper case.
fn fk_columns(f: &Fk) -> Vec<String> {
    let desc = f
        .rel
        .properties
        .get("fk_desc")
        .and_then(Value::as_str)
        .unwrap_or("");
    let left = desc.split('→').next().unwrap_or("");
    left.split(',')
        .filter_map(|p| p.trim().rsplit('.').next())
        .map(|c| c.trim().trim_matches('"').to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .collect()
}

/// A column's values for the column table: the first three codes with their labels, or yes/no.
fn column_values(list: Option<&Vec<(String, Option<String>)>>, boolean: bool) -> String {
    let Some(list) = list else {
        return if boolean {
            "`Y` yes, `N` no".to_string()
        } else {
            String::new()
        };
    };
    // Values with no label at all (a database enum type): the values are the whole story, so
    // list them plainly — up to six — rather than repeating "label unknown".
    if list.iter().all(|(_, l)| l.is_none()) {
        let shown: Vec<String> = list.iter().take(6).map(|(v, _)| code(v)).collect();
        let more = list.len().saturating_sub(6);
        return if more > 0 {
            format!("one of {}, [{more} more](#codes)", shown.join(", "))
        } else {
            format!("one of {}", shown.join(", "))
        };
    }
    let shown: Vec<String> = list
        .iter()
        .take(3)
        .map(|(v, label)| match label {
            Some(l) => format!("{} {}", code(v), cell(l)),
            None => format!("{} (label unknown)", code(v)),
        })
        .collect();
    let more = list.len().saturating_sub(3);
    if more > 0 {
        format!("{}, [{more} more](#codes)", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// A column's notes: the comment (licence permitting), a personal-data candidate, its default and
/// the profile's counts.
fn column_notes(
    m: &Model,
    t: &KirObject,
    mt: Option<&KirObject>,
    c: &Value,
    mc: Option<&Value>,
    boolean: bool,
) -> String {
    let cname = c.get("name").and_then(Value::as_str).unwrap_or("");
    let mut notes = Vec::new();
    let comment = c
        .get("description")
        .and_then(Value::as_str)
        .and_then(|d| m.text(t, Some(d)))
        .or_else(|| {
            mc.and_then(|v| v.get("description"))
                .and_then(Value::as_str)
                .and_then(|d| mt.and_then(|mt| m.text(mt, Some(d))))
        });
    if let Some(d) = comment {
        notes.push(cell(&d));
    }
    if let Some(p) = ekos_common::pii::classify_name(cname) {
        let class = serde_json::to_value(p.class)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
            .unwrap_or_default();
        notes.push(if boolean {
            format!("named like personal data ({class}) but a yes/no flag")
        } else {
            format!("⚠️ may hold personal data ({class})")
        });
    }
    if let Some(d) = c
        .get("default")
        .and_then(Value::as_str)
        .filter(|d| !d.trim().is_empty())
    {
        notes.push(format!("default {}", code(d.trim())));
    }
    let profile = c.get("profile");
    let count = |k: &str| profile.and_then(|p| p.get(k)).and_then(Value::as_u64);
    if let (Some(nulls), Some(distinct)) = (count("nulls"), count("distinct")) {
        notes.push(format!(
            "{nulls} null(s), {distinct} distinct when profiled"
        ));
    }
    notes.join("; ")
}

/// RFC 0298 §4.6: one row per column — business name first, then what a reader needs to use it:
/// the key it is part of, whether it is required, its values with their labels, and notes (the
/// database's comment, a personal-data candidate, a default, profile counts). At most 7 columns
/// (R11); columns no table row fills leave (R9).
fn column_section(
    m: &Model,
    name: &str,
    t: &KirObject,
    mt: Option<&KirObject>,
    path: &str,
) -> String {
    let model_cols = mt
        .and_then(|mt| mt.properties.get("columns"))
        .and_then(Value::as_object);
    let pk: BTreeSet<String> = strings(t, "primary_key")
        .iter()
        .map(|c| str::to_ascii_uppercase(c))
        .collect();
    let mut declared: BTreeMap<String, String> = BTreeMap::new();
    for f in m.fks.iter().filter(|f| f.from == name) {
        for c in fk_columns(f) {
            declared.entry(c).or_insert_with(|| f.to.clone());
        }
    }
    let codes = passport::coded_values(m, name, t);
    let mut rows = Vec::new();
    for c in t
        .properties
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let cname = c.get("name").and_then(Value::as_str).unwrap_or("");
        let upper = cname.to_ascii_uppercase();
        let mc = model_cols.and_then(|mc| {
            mc.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(cname))
                .map(|(_, v)| v)
        });
        let business = mc
            .and_then(|v| v.get("business_name"))
            .and_then(Value::as_str)
            .and_then(|s| mt.and_then(|mt| m.text(mt, Some(s))))
            .unwrap_or_default();
        let is_pk =
            pk.contains(&upper) || c.get("primary_key").and_then(Value::as_bool) == Some(true);
        let mut key = Vec::new();
        if is_pk {
            key.push("PK".to_string());
        }
        if let Some(to) = declared.get(&upper) {
            key.push(format!("→ {}", m.table_ref(path, to)));
        } else if let Some(to) = mc.and_then(|v| v.get("references")).and_then(Value::as_str) {
            key.push(format!("→ {} (code)", m.table_ref(path, &table_key(to))));
        }
        let boolean = mc.and_then(|v| v.get("boolean")).and_then(Value::as_bool) == Some(true);
        let values = column_values(codes.get(&cname.to_ascii_lowercase()), boolean);
        let notes = column_notes(m, t, mt, c, mc, boolean);
        rows.push(vec![
            code(cname),
            cell(&business),
            cell(c.get("data_type").and_then(Value::as_str).unwrap_or("")),
            key.join(" "),
            if c.get("not_null").and_then(Value::as_bool) == Some(true) {
                "yes".into()
            } else {
                String::new()
            },
            values,
            notes,
        ]);
    }
    let mut b = format!(
        "## Columns\n\n{} column(s). *Values* lists a coded column's values with their labels; *→* is the table a column points to — declared by the database, or *(code)* when only the application's code says so. Counts come from the profile; no value is ever read from a row.\n\n",
        rows.len()
    );
    b.push_str(&table(
        &[
            "column",
            "business name",
            "type",
            "key",
            "required",
            "values",
            "notes",
        ],
        &rows,
    ));
    b.push('\n');
    b
}

fn area_pages(m: &Model, pages: &mut Vec<EstatePage>) -> Vec<(String, usize, usize)> {
    let mut areas: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for name in m.tables.keys() {
        areas.entry(area_of(name)).or_default().push(name);
    }
    let mut summary = Vec::new();
    for (i, (area, names)) in areas.iter().enumerate() {
        let path = Model::area_path(area);
        let inside: BTreeSet<String> = names
            .iter()
            .filter(|n| m.in_scope(n))
            .map(ToString::to_string)
            .collect();
        summary.push((area.clone(), names.len(), inside.len()));
        let mut b = format!("{} table(s), {} in scope.\n\n", names.len(), inside.len());
        if !inside.is_empty() {
            let (diagram, left) = er(m, &inside, m.input.max_er_tables, None);
            b.push_str(&diagram);
            if !left.is_empty() {
                b.push_str(&format!(
                    "\nThe diagram shows the {} most connected tables; {} more are listed below.\n",
                    m.input.max_er_tables,
                    left.len()
                ));
            }
            b.push('\n');
        }
        let rows: Vec<Vec<String>> = names
            .iter()
            .map(|n| {
                let t = m.tables[*n];
                let sc = m.scope(n);
                vec![
                    m.table_ref(&path, n),
                    sc.class.clone(),
                    if sc.in_scope {
                        "in".into()
                    } else {
                        "out".into()
                    },
                    t.properties
                        .get("profile")
                        .and_then(|p| p.get("row_count"))
                        .and_then(Value::as_u64)
                        .map(|r| r.to_string())
                        .unwrap_or_default(),
                    m.text(t, prop(t, "description"))
                        .or_else(|| {
                            m.model_tables
                                .get(n.as_str())
                                .and_then(|mt| m.text(mt, prop(mt, "description")))
                        })
                        .map(|d| cell(&d))
                        .unwrap_or_default(),
                ]
            })
            .collect();
        b.push_str(&table(
            &["table", "class", "scope", "rows", "description"],
            &rows,
        ));
        pages.push(page(path.clone(), &format!("Area {area}"), i + 1, b));
        for (j, n) in names.iter().enumerate() {
            if m.in_scope(n) {
                pages.push(table_page(m, n, m.tables[*n], j + 1));
            }
        }
    }
    summary
}

fn data_model_index(m: &Model, summary: &[(String, usize, usize)]) -> EstatePage {
    let path = "data-model/index.md".to_string();
    let in_scope: usize = summary.iter().map(|s| s.2).sum();
    let mut b = format!(
        "{} table(s) in {} functional area(s) (by name prefix); {} in scope, each with a page. The scope comes from the source-model review: decided where a person decided, proposed otherwise.\n\n",
        m.tables.len(),
        summary.len(),
        in_scope
    );
    let rows: Vec<Vec<String>> = summary
        .iter()
        .map(|(a, n, i)| {
            vec![
                link(&path, &Model::area_path(a), a),
                n.to_string(),
                i.to_string(),
            ]
        })
        .collect();
    b.push_str(&table(&["area", "tables", "in scope"], &rows));
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    for n in m.tables.keys() {
        let sc = m.scope(n);
        if !sc.in_scope {
            *classes.entry(sc.class).or_default() += 1;
        }
    }
    if !classes.is_empty() {
        b.push_str("\n**Out of scope, by class:** ");
        b.push_str(
            &classes
                .iter()
                .map(|(c, n)| format!("{c} {n}"))
                .collect::<Vec<_>>()
                .join(" · "),
        );
        b.push('\n');
    }
    page(path, "Data model", 2, b)
}

/// A glossary term's use: `TABLE.COLUMN`, description, where it is stated.
type Use = (String, String, String);

/// The columns a glossary row links; a term like "Tenant" names a column in nearly every table.
const GLOSSARY_COLUMNS: usize = 10;

fn glossary_pages(m: &Model, pages: &mut Vec<EstatePage>) -> usize {
    // business name → (table.column, description, source)
    let mut terms: BTreeMap<String, BTreeSet<(String, String, String)>> = BTreeMap::new();
    for (table_name, mt) in &m.model_tables {
        if !m.tables.contains_key(table_name) || !m.in_scope(table_name) {
            continue;
        }
        let Some(cols) = mt.properties.get("columns").and_then(Value::as_object) else {
            continue;
        };
        for (col, v) in cols {
            let Some(term) = m.text(mt, v.get("business_name").and_then(Value::as_str)) else {
                continue;
            };
            let desc = m
                .text(mt, v.get("description").and_then(Value::as_str))
                .unwrap_or_default();
            let src = v
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            terms.entry(term).or_default().insert((
                format!("{table_name}.{}", col.to_ascii_uppercase()),
                desc,
                src,
            ));
        }
    }
    let mut letters: BTreeMap<char, Vec<(&String, &BTreeSet<Use>)>> = BTreeMap::new();
    for (t, uses) in &terms {
        let c = t
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
            .filter(char::is_ascii_alphabetic)
            .unwrap_or('#');
        letters.entry(c).or_default().push((t, uses));
    }
    let index = "glossary/index.md".to_string();
    let mut b = format!(
        "{} business term(s) from the application model's column names, each with the columns it names and the code that states it.\n\n",
        terms.len()
    );
    let mut links = Vec::new();
    for (i, (c, entries)) in letters.iter().enumerate() {
        let path = format!(
            "glossary/{}.md",
            if *c == '#' {
                "other".into()
            } else {
                c.to_ascii_lowercase().to_string()
            }
        );
        links.push(format!(
            "{} ({})",
            link(&index, &path, &c.to_string()),
            entries.len()
        ));
        let mut rows = Vec::new();
        for (term, uses) in entries {
            // One row per term: its first description, the columns it names (the first ten
            // linked), and where the first is stated.
            let desc = uses
                .iter()
                .map(|u| u.1.as_str())
                .find(|d| !d.is_empty())
                .unwrap_or("");
            let mut cols: Vec<String> = uses
                .iter()
                .take(GLOSSARY_COLUMNS)
                .map(|(tc, _, _)| {
                    let table_name = tc.split('.').next().unwrap_or("");
                    if m.tables.contains_key(table_name) && m.in_scope(table_name) {
                        link(&path, &m.table_path(table_name), tc)
                    } else {
                        code(tc)
                    }
                })
                .collect();
            if uses.len() > GLOSSARY_COLUMNS {
                cols.push(format!("and {} more", uses.len() - GLOSSARY_COLUMNS));
            }
            rows.push(vec![
                format!("**{}**", cell(term)),
                cell(desc),
                cols.join(", "),
                code(&uses.iter().next().map(|u| u.2.clone()).unwrap_or_default()),
            ]);
        }
        let pb = table(&["term", "description", "columns", "stated in"], &rows);
        pages.push(page(path, &format!("Glossary {c}"), i + 1, pb));
    }
    b.push_str(&links.join(" · "));
    b.push('\n');
    pages.push(page(index, "Glossary", 3, b));
    terms.len()
}

/// RFC 0214: the `DocAction` methods a document class implements. Statuses follow iDempiere's
/// `DocAction` interface; per-class transitions are not recovered, so none are drawn.
const DOC_ACTIONS: &[(&str, &str)] = &[
    ("prepareIt", "Prepare"),
    ("approveIt", "Approve"),
    ("rejectIt", "Reject"),
    ("completeIt", "Complete"),
    ("voidIt", "Void"),
    ("closeIt", "Close"),
    ("reverseCorrectIt", "Reverse – correct"),
    ("reverseAccrualIt", "Reverse – accrual"),
    ("reActivateIt", "Re-activate"),
    ("invalidateIt", "Invalidate"),
    ("unlockIt", "Unlock"),
];

fn lifecycle_page(m: &Model) -> (EstatePage, usize) {
    let path = "lifecycles/index.md".to_string();
    let mut docs: Vec<(&String, &KirObject)> = m
        .model_tables
        .iter()
        .filter(|(t, mt)| {
            mt.properties.contains_key("document_lifecycle")
                && (!m.tables.contains_key(*t) || m.in_scope(t))
        })
        .map(|(t, mt)| (t, *mt))
        .collect();
    docs.sort_by(|a, b| a.0.cmp(b.0));
    let mut b = format!(
        "{} document type(s) whose business class implements iDempiere's `DocAction` interface, with the line where each action's method starts — the place to read what that action does for this document. Which statuses an action sets is not recovered yet.\n\n",
        docs.len()
    );
    let mut headers = vec!["table", "class"];
    headers.extend(DOC_ACTIONS.iter().map(|(_, n)| *n));
    let rows: Vec<Vec<String>> = docs
        .iter()
        .flat_map(|(t, mt)| {
            mt.properties
                .get("document_lifecycle")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|l| {
                    let class = l.get("class").and_then(Value::as_str).unwrap_or("");
                    let methods: BTreeMap<&str, u64> = l
                        .get("methods")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|x| {
                            Some((
                                x.get("method")?.as_str()?,
                                x.get("start_line").and_then(Value::as_u64).unwrap_or(0),
                            ))
                        })
                        .collect();
                    let mut row = vec![m.table_ref(&path, t), code(class)];
                    row.extend(DOC_ACTIONS.iter().map(|(meth, _)| {
                        methods
                            .get(meth)
                            .map(|line| format!("✓ {line}"))
                            .unwrap_or_default()
                    }));
                    row
                })
                .collect::<Vec<_>>()
        })
        .collect();
    b.push_str(&table(&headers, &rows));
    b.push_str("\nThe number is the method's line in the class's source file.\n");
    (page(path, "Document lifecycles", 4, b), docs.len())
}

/// RFC 0298 R1: what the routine is, in a sentence, before its facts.
fn routine_lead(r: &KirObject) -> String {
    let kind = match prop(r, "kind").or(prop(r, "routine_kind")) {
        Some(k) if k.eq_ignore_ascii_case("procedure") => "procedure",
        _ => "function",
    };
    let language = prop(r, "language").unwrap_or("SQL");
    let tables = |keys: &[&str]| {
        keys.iter()
            .flat_map(|k| strings(r, k))
            .collect::<BTreeSet<_>>()
            .len()
    };
    let (reads, writes) = (
        tables(&["reads"]),
        tables(&["writes", "inserts", "updates", "deletes"]),
    );
    let what = match (reads, writes) {
        (0, 0) => "touches no table".to_string(),
        (r, 0) => format!("reads {r} table(s) and writes none"),
        (0, w) => format!("writes {w} table(s)"),
        (r, w) => format!("reads {r} table(s) and writes {w}"),
    };
    let returns = prop(r, "returns")
        .map(|t| format!(", returns {}", code(t)))
        .unwrap_or_default();
    format!(
        "A {language} {kind} of the source database: it {what}{returns}. Below: where it is defined, the tables it uses and its statements in order.\n\n"
    )
}

fn routine_pages(m: &Model, pages: &mut Vec<EstatePage>) -> usize {
    let index = "logic/index.md".to_string();
    let mut rows = Vec::new();
    for (i, (key, defs)) in m.routines.iter().enumerate() {
        let r = defs[0];
        let path = Model::routine_path(key);
        rows.push(vec![
            link(&index, &path, &r.name),
            cell(prop(r, "language").or(prop(r, "dialect")).unwrap_or("")),
            cell(prop(r, "origin").unwrap_or("file")),
            cell(prop(r, "fidelity").unwrap_or("")),
            cell(&strings(r, "reads").join(", ")),
            cell(
                &["writes", "inserts", "updates", "deletes"]
                    .iter()
                    .flat_map(|k| strings(r, k))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ]);
        let mut b = routine_lead(r);
        if let Some(d) = m.text(r, prop(r, "description")) {
            b.push_str(&format!("{d}\n\n"));
        }
        let recovered = r
            .properties
            .get("statements_recovered")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let unrecovered = r
            .properties
            .get("statements_unrecovered")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        // RFC 0298 R8: a zero count is left out.
        b.push_str(&format!(
            "- defined in: {}{}\n- language: {} · fidelity: {} · statements recovered: {recovered}{}\n",
            code(prop(r, "source_path").unwrap_or("")),
            if prop(r, "status").is_some_and(|s| s != "VALID") {
                format!(" · status **{}**", prop(r, "status").unwrap_or(""))
            } else {
                String::new()
            },
            prop(r, "language").unwrap_or("?"),
            prop(r, "fidelity").unwrap_or("?"),
            if unrecovered > 0 {
                format!(" · unrecovered: {unrecovered}")
            } else {
                String::new()
            },
        ));
        if let Some(args) = m.text(r, Some(&strings(r, "arguments").join(", "))) {
            b.push_str(&format!("- arguments: {}\n", code(&args)));
        }
        if let Some(ret) = prop(r, "returns") {
            b.push_str(&format!("- returns: {}\n", code(ret)));
        }
        for other in &defs[1..] {
            b.push_str(&format!(
                "- also defined in {} ({})\n",
                code(prop(other, "source_path").unwrap_or("")),
                prop(other, "dialect")
                    .or(prop(other, "language"))
                    .unwrap_or("?")
            ));
        }
        b.push('\n');
        for (title, keys) in [
            ("Reads", vec!["reads"]),
            ("Writes", vec!["writes", "inserts", "updates", "deletes"]),
        ] {
            let ts: BTreeSet<String> = keys
                .iter()
                .flat_map(|k| strings(r, k))
                .map(|t| table_key(&t))
                .collect();
            if !ts.is_empty() {
                b.push_str(&format!(
                    "**{title}:** {}\n\n",
                    ts.iter()
                        .map(|t| m.table_ref(&path, t))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        if let Some(callers) = m.callers.get(&r.id) {
            b.push_str("## Called by\n\n");
            let rows: Vec<Vec<String>> = callers
                .iter()
                .map(|(k, n)| vec![k.clone(), code(n)])
                .collect();
            b.push_str(&table(&["kind", "name"], &rows));
            b.push('\n');
        }
        let stmts = m.descendants(r.id);
        if !stmts.is_empty() {
            b.push_str("## Statements\n\n");
            let rows: Vec<Vec<String>> = stmts
                .iter()
                .map(|s| {
                    let depth = s
                        .properties
                        .get("depth")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    let conditions = s
                        .properties
                        .get("conditions")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|c| c.as_str())
                                .collect::<Vec<_>>()
                                .join(" / ")
                        })
                        .unwrap_or_default();
                    vec![
                        s.properties
                            .get("line")
                            .and_then(Value::as_u64)
                            .map(|l| l.to_string())
                            .unwrap_or_default(),
                        format!(
                            "{}{}",
                            "· ".repeat(depth),
                            code(prop(s, "stmt").unwrap_or("?"))
                        ),
                        m.text(r, Some(&conditions))
                            .map(|c| code(&c))
                            .unwrap_or_default(),
                        cell(&strings(s, "reads").join(", ")),
                        cell(
                            &["writes", "inserts", "updates", "deletes"]
                                .iter()
                                .flat_map(|k| strings(s, k))
                                .collect::<BTreeSet<_>>()
                                .into_iter()
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                    ]
                })
                .collect();
            b.push_str(&table(
                &["line", "statement", "condition", "reads", "writes"],
                &rows,
            ));
            b.push('\n');
        }
        pages.push(page(path, &format!("{}()", r.name), i + 1, b));
    }
    let mut b = format!(
        "{} routine(s); a name defined in the database and in files is shown once, the database's first.\n\n",
        m.routines.len()
    );
    b.push_str(&table(
        &[
            "routine", "language", "origin", "fidelity", "reads", "writes",
        ],
        &rows,
    ));
    pages.push(page(index, "Logic", 5, b));
    m.routines.len()
}

fn history_pages(m: &Model, pages: &mut Vec<EstatePage>) -> usize {
    let sets: Vec<&KirObject> = m
        .input
        .objects
        .iter()
        .filter(|o| custom(o) == Some("SchemaChangeSet"))
        .collect();
    let mut by_release: BTreeMap<String, Vec<&KirObject>> = BTreeMap::new();
    for s in &sets {
        by_release
            .entry(prop(s, "release").unwrap_or("(none)").to_string())
            .or_default()
            .push(s);
    }
    let index = "history/index.md".to_string();
    let mut rows = Vec::new();
    for (i, (rel, mut list)) in by_release.into_iter().enumerate() {
        list.sort_by(|a, b| {
            (prop(a, "applied_at"), prop(a, "engine"), a.id.to_string()).cmp(&(
                prop(b, "applied_at"),
                prop(b, "engine"),
                b.id.to_string(),
            ))
        });
        let path = format!("history/{}.md", slug(&rel));
        let changes: u64 = list
            .iter()
            .map(|s| {
                s.properties
                    .get("changes")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            })
            .sum();
        let first = list
            .first()
            .and_then(|s| prop(s, "applied_at"))
            .unwrap_or("");
        let last = list
            .last()
            .and_then(|s| prop(s, "applied_at"))
            .unwrap_or("");
        rows.push(vec![
            link(&index, &path, &rel),
            list.len().to_string(),
            changes.to_string(),
            cell(first),
            cell(last),
        ]);
        let set_rows: Vec<Vec<String>> = list
            .iter()
            .map(|s| {
                vec![
                    cell(prop(s, "applied_at").unwrap_or("")),
                    cell(prop(s, "engine").unwrap_or("")),
                    cell(&strings(s, "tickets").join(", ")),
                    s.properties
                        .get("changes")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string(),
                    code(prop(s, "source_path").unwrap_or("")),
                ]
            })
            .collect();
        let b = format!(
            "{} migration script(s), {} schema change(s), {first} – {last}.\n\n{}",
            list.len(),
            changes,
            table(
                &["applied", "engine", "tickets", "changes", "script"],
                &set_rows
            )
        );
        pages.push(page(path, &format!("Release {rel}"), i + 1, b));
    }
    let b = format!(
        "{} migration script(s) by release. Each table's page lists its own changes.\n\n{}",
        sets.len(),
        table(&["release", "scripts", "changes", "first", "last"], &rows)
    );
    pages.push(page(index, "Schema history", 6, b));
    sets.len()
}

fn findings_page(m: &Model) -> EstatePage {
    let path = "findings/index.md".to_string();
    let mut b = String::new();
    let mut by_type: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut rows = Vec::new();
    for (t, cs) in &m.conflicts {
        if !m.in_scope(t) && m.tables.contains_key(t) {
            continue;
        }
        for c in cs {
            let e = by_type
                .entry(prop(c, "conflict_type").unwrap_or("?").to_string())
                .or_default();
            e.0 += 1;
            if prop(c, "explanation").is_some() {
                e.1 += 1;
            }
            rows.push(vec![
                m.table_ref(&path, t),
                code(prop(c, "conflict_type").unwrap_or("")),
                code(prop(c, "attribute").unwrap_or("")),
                cell(prop(c, "explanation").unwrap_or("unexplained")),
            ]);
        }
    }
    rows.sort();
    b.push_str(
        "## Code ↔ database conflicts\n\nOpen conflicts about in-scope tables, by type:\n\n",
    );
    let type_rows: Vec<Vec<String>> = by_type
        .iter()
        .map(|(k, (n, e))| vec![code(k), n.to_string(), e.to_string()])
        .collect();
    b.push_str(&table(&["type", "open", "explained"], &type_rows));
    b.push('\n');
    b.push_str(&table(
        &["table", "type", "attribute", "explanation"],
        &rows,
    ));

    b.push_str("\n## Invalid database objects\n\n");
    let mut invalid: Vec<Vec<String>> = m
        .input
        .objects
        .iter()
        .filter(|o| prop(o, "origin") == Some("live"))
        .filter(|o| prop(o, "status").is_some_and(|s| s != "VALID"))
        .map(|o| {
            vec![
                o.kind.to_string(),
                code(&o.name),
                cell(prop(o, "status").unwrap_or("")),
            ]
        })
        .collect();
    invalid.sort();
    b.push_str(&table(&["kind", "name", "status"], &invalid));

    b.push_str("\n## Write behaviour classes\n\n");
    let mut classes: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (t, w) in &m.write_behaviour {
        if m.tables.contains_key(t) && !m.in_scope(t) {
            continue;
        }
        *classes
            .entry((
                prop(w, "update_class").unwrap_or("unknown").to_string(),
                strings(w, "delete_classes").join(", "),
            ))
            .or_default() += 1;
    }
    let rows: Vec<Vec<String>> = classes
        .iter()
        .map(|((u, d), n)| vec![code(u), cell(d), n.to_string()])
        .collect();
    b.push_str(&table(&["updates", "deletes", "tables"], &rows));
    if let Some(i) = m.input.integrity {
        b.push_str(&integrity_section(m, i));
    }
    page(path, "Findings", 7, b)
}

/// RFC 0233: references that resolve to nothing or to several objects, cycles and unused tables.
fn integrity_section(m: &Model, i: &IntegritySummary) -> String {
    let pct = |r: Option<f64>| r.map_or_else(|| "—".to_string(), |r| format!("{:.1}%", r * 100.0));
    let mut b = String::from("\n## Reference integrity\n\n");
    b.push_str(&format!(
        "References resolved: **{}** (cross-system: {}). Module cycles: {}. Unused tables and views: {}.{}\n\n",
        pct(i.resolution),
        pct(i.cross_system_resolution),
        i.cycles,
        if i.orphans.is_empty() {
            "none".to_string()
        } else {
            i.orphans
                .iter()
                .map(|(k, n)| format!("{n} {k}"))
                .collect::<Vec<_>>()
                .join(", ")
        },
        i.computed_at
            .as_deref()
            .map(|t| format!(" Checked at commit {t}."))
            .unwrap_or_default()
    ));
    if !i.reachability.is_empty() {
        let rows: Vec<Vec<String>> = i
            .reachability
            .iter()
            .map(|(f, line)| vec![code(f), cell(line)])
            .collect();
        b.push_str(&table(&["language", "reachability"], &rows));
        b.push('\n');
    }
    // A finding about an out-of-scope table is not this documentation's concern.
    let rows: Vec<Vec<String>> = i
        .findings
        .iter()
        .filter(|r| {
            let t = table_key(r.target.rsplit('.').next().unwrap_or(&r.target));
            !(m.tables.contains_key(&t) && !m.in_scope(&t))
        })
        .map(|r| {
            vec![
                cell(&r.severity),
                code(&r.kind),
                code(&r.target),
                cell(&r.location),
                cell(&r.reason),
            ]
        })
        .collect();
    b.push_str(&format!(
        "Errors and warnings ({}); coverage gaps and other notes are in `ekos check refs`:\n\n",
        rows.len()
    ));
    b.push_str(&table(
        &["severity", "kind", "reference", "where", "why"],
        &rows,
    ));
    b
}

fn home(m: &Model, counts: &[(&str, String)]) -> EstatePage {
    let p = m.input.provenance;
    let mut b = format!(
        "Documentation of **{}**, generated by EKOS from its knowledge ledger: nothing here was written by hand except the sections marked for notes, and nothing comes from a live connection at publishing time.\n\n",
        p.project
    );
    b.push_str(&manual(
        "home.purpose",
        "_What this system is for, in a sentence or two._",
    ));
    b.push_str("\n## At a glance\n\n");
    // RFC 0298 R8: a zero count is left out.
    let rows: Vec<Vec<String>> = counts
        .iter()
        .filter(|(_, v)| v.trim() != "0")
        .map(|(k, v)| vec![k.to_string(), v.clone()])
        .collect();
    b.push_str(&table(&["", "count"], &rows));
    b.push_str(&passport::source_engines_section(m.input.objects));
    b.push_str("\n## Contents\n\n");
    for (path, title) in [
        (models::CONCEPTUAL, "Conceptual data model"),
        (models::LOGICAL, "Logical data model"),
        (models::PHYSICAL, "Physical data model"),
        (models::DICTIONARY, "Data dictionary"),
        ("data-model/index.md", "Data model"),
        ("glossary/index.md", "Glossary"),
        ("lifecycles/index.md", "Document lifecycles"),
        ("logic/index.md", "Logic"),
        ("history/index.md", "Schema history"),
        ("findings/index.md", "Findings"),
        (registers::RISKS, "Risk register"),
        (registers::DEBT, "Technical debt register"),
        (registers::DECISIONS, "Review decisions"),
    ] {
        b.push_str(&format!("- {}\n", link("index.md", path, title)));
    }
    if talend::present(m.input.objects) {
        b.push_str(&format!(
            "- {}\n",
            link("index.md", "talend/index.md", "Talend")
        ));
    }
    b.push_str("\n## Review\n\nThe source model's review (RFC 0213) as of this generation:\n\n");
    let rows: Vec<Vec<String>> = m
        .input
        .subjects
        .iter()
        .map(|s| {
            vec![
                s.subject.clone(),
                s.items.to_string(),
                s.blocking.to_string(),
                format!(
                    "{}{}",
                    s.state,
                    s.signed_by
                        .as_deref()
                        .map(|w| format!(" ({w})"))
                        .unwrap_or_default()
                ),
            ]
        })
        .collect();
    b.push_str(&table(&["subject", "items", "blocking", "sign-off"], &rows));
    b.push_str("\n## Sources and licences\n\nText (descriptions, business names, expressions) is shown only from sources with a known licence.\n\n");
    let dropped = m.dropped.borrow();
    let rows: Vec<Vec<String>> = m
        .input
        .licences
        .iter()
        .map(|(s, l)| {
            let n: usize = dropped
                .iter()
                .filter(|(k, _)| k.split('+').any(|x| x == s))
                .map(|(_, n)| n)
                .sum();
            vec![
                code(s),
                cell(l),
                if licence_allows_text(l) {
                    "used".into()
                } else {
                    format!("left out ({n} text(s))")
                },
            ]
        })
        .collect();
    b.push_str(&table(&["source", "licence", "text"], &rows));
    let unattributed = dropped.get("(no source)").copied().unwrap_or(0);
    if unattributed > 0 {
        b.push_str(&format!(
            "\n{unattributed} text(s) with no recorded source were left out.\n"
        ));
    }
    b.push_str(
        "\nNo data value appears in this documentation: column profiles contribute counts only.\n",
    );
    b.push_str("\n## Provenance\n\n");
    b.push_str(&format!(
        "- ledger committed: {}\n- source revision: {}\n- generator: EKOS {} (estate v{ESTATE_VERSION})\n",
        p.committed_at.as_deref().unwrap_or("unknown"),
        p.git_head.as_deref().unwrap_or("unknown"),
        env!("CARGO_PKG_VERSION"),
    ));
    page("index.md".into(), &p.project, 0, b)
}

/// Every page of the estate documentation, sorted by path.
pub fn build(input: &EstateInput<'_>) -> Vec<EstatePage> {
    let m = Model::new(input);
    let mut pages = Vec::new();
    let summary = area_pages(&m, &mut pages);
    pages.push(data_model_index(&m, &summary));
    let entities = models::pages(&m, &mut pages);
    let terms = glossary_pages(&m, &mut pages);
    let (lc, docs) = lifecycle_page(&m);
    pages.push(lc);
    let routines = routine_pages(&m, &mut pages);
    let scripts = history_pages(&m, &mut pages);
    pages.push(findings_page(&m));
    registers::pages(&m, &mut pages);
    let talend_jobs = talend::pages(&m, &mut pages);
    let in_scope = m.tables.keys().filter(|t| m.in_scope(t)).count();
    let open: usize = m.conflicts.values().map(Vec::len).sum();
    let counts = [
        ("tables", m.tables.len().to_string()),
        ("tables in scope", in_scope.to_string()),
        ("functional areas", summary.len().to_string()),
        ("business entities (conceptual model)", entities.to_string()),
        ("foreign keys", m.fks.len().to_string()),
        ("application-model tables", m.model_tables.len().to_string()),
        ("document types with a lifecycle", docs.to_string()),
        ("routines", routines.to_string()),
        ("glossary terms", terms.to_string()),
        ("migration scripts", scripts.to_string()),
        ("open conflicts", open.to_string()),
        ("Talend jobs", talend_jobs.to_string()),
    ];
    // Home last: it reports what the other pages dropped.
    pages.push(home(&m, &counts));
    pages.sort_by(|a, b| a.path.cmp(&b.path));
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(kind: ObjectKind, name: &str, props: Value) -> KirObject {
        let mut o = KirObject::new(name, kind);
        o.id = KirId(uuid_for(name, &format!("{:?}", o.kind)));
        for (k, v) in props.as_object().unwrap() {
            o.properties.insert(k.clone(), v.clone());
        }
        o
    }

    fn uuid_for(a: &str, b: &str) -> uuid::Uuid {
        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, format!("{a}:{b}").as_bytes())
    }

    fn fixture() -> (Vec<KirObject>, Vec<KirRelationship>) {
        let order = obj(
            ObjectKind::Table,
            "C_ORDER",
            json!({
                "origin": "live", "database": "db", "owner": "ADEMPIERE", "dialect": "oracle",
                "description": "Sales order (database comment)",
                "primary_key": ["C_ORDER_ID"],
                "profile": {"row_count": 8},
                "check_constraints": [{"name": "C1", "expression": "IsActive in ('Y','N')"}],
                "columns": [
                    {"name": "C_ORDER_ID", "data_type": "NUMBER(10,0)", "not_null": true,
                     "profile": {"nulls": 0, "distinct": 8, "min": "100", "max": "SECRET-MAX-VALUE"}},
                    {"name": "C_BPARTNER_ID", "data_type": "NUMBER(10,0)",
                     "profile": {"nulls": 1, "distinct": 3, "min": "SECRET-MIN-VALUE", "max": "9"}}
                ]
            }),
        );
        let bp = obj(
            ObjectKind::Table,
            "C_BPARTNER",
            json!({"origin": "live", "database": "db", "dialect": "oracle", "columns": []}),
        );
        let tmp = obj(
            ObjectKind::Table,
            "T_REPORT",
            json!({"origin": "live", "database": "db", "dialect": "oracle", "columns": []}),
        );
        let pdf = obj(ObjectKind::Table, "FROM_A_PDF", json!({}));
        let model = obj(
            ObjectKind::Custom("ModelTable".into()),
            "C_Order",
            json!({
                "table_name": "C_Order", "source": "code", "sources": ["code"],
                "model_class": "org.compiere.model.X_C_Order", "description": "Sales order (model)",
                "columns": {"C_BPartner_ID": {"business_name": "Business Partner",
                    "description": "Identifies a business partner", "source": "I_C_Order.java:10"}},
                "document_lifecycle": [{"class": "MOrder", "methods": [
                    {"method": "prepareIt", "start_line": 5}, {"method": "completeIt", "start_line": 9}]}]
            }),
        );
        let wb = obj(
            ObjectKind::Custom("WriteBehaviour".into()),
            "C_ORDER",
            json!({"table": "C_ORDER", "origin": "live", "update_class": "po_only",
                   "delete_classes": ["deleted_by_users"], "change_log": "recorded", "citation_count": 2}),
        );
        let routine = obj(
            ObjectKind::Custom("Procedure".into()),
            "documentNo",
            json!({"origin": "live", "database": "db", "language": "plsql", "status": "VALID",
                   "reads": ["c_order"], "writes": [], "source_path": "oracle://db/x"}),
        );
        let doc = obj(
            ObjectKind::Custom("Document".into()),
            "docs/x.md",
            json!({"source": "docs", "description": "NOT LICENSED TEXT"}),
        );
        let fk = {
            let mut r = KirRelationship::new(RelationshipKind::ForeignKey, order.id, bp.id);
            r.id = KirId(uuid_for("fk", "1"));
            r.properties.insert(
                "fk_desc".into(),
                json!("C_ORDER.C_BPARTNER_ID → C_BPARTNER.C_BPARTNER_ID"),
            );
            r
        };
        (vec![order, bp, tmp, pdf, model, wb, routine, doc], vec![fk])
    }

    fn render(objects: &[KirObject], rels: &[KirRelationship]) -> Vec<EstatePage> {
        let mut scope = BTreeMap::new();
        scope.insert(
            "t_report".into(),
            ScopeEntry {
                in_scope: false,
                class: "transient".into(),
                decided: false,
            },
        );
        let licences: BTreeMap<String, String> = [
            ("code".to_string(), "GPL-2.0".to_string()),
            ("db".to_string(), "unknown".to_string()),
            ("docs".to_string(), "unknown".to_string()),
        ]
        .into();
        let prov = Provenance {
            project: "shop".into(),
            ..Default::default()
        };
        build(&EstateInput {
            objects,
            relationships: rels,
            scope: &scope,
            subjects: &[],
            licences: &licences,
            provenance: &prov,
            current_conflicts: None,
            max_er_tables: 30,
            integrity: None,
            passport: &PassportInput::default(),
        })
    }

    fn body<'a>(pages: &'a [EstatePage], path: &str) -> &'a str {
        &pages
            .iter()
            .find(|p| p.path == path)
            .unwrap_or_else(|| panic!("no {path}"))
            .body
    }

    /// RFC 0255 §4 phase 4 exit: the iDempiere source shows its engine's capability table at the
    /// top of the estate, and a table page says when declared keys are a limit of the engine.
    #[test]
    fn the_source_engine_table_is_at_the_top_of_the_source() {
        use ekos_kir::source_capabilities::{
            CAPABILITIES_VERSION, Capabilities, Capability, SourceCapabilities, Support, object,
        };
        let (mut o, r) = fixture();
        let none = render(&o, &r);
        assert!(!body(&none, "index.md").contains("## Source engines"));
        let declared = Capabilities::of(Capability::ALL.iter().map(|c| (*c, Support::Provided)))
            .with(
                Capability::UsageStats,
                Support::absent("not read by the Oracle connector"),
            )
            .with(
                Capability::DeclaredKeys,
                Support::partial("0 keys read from 2 tables"),
            );
        o.push(object(&SourceCapabilities {
            source: "erp".into(),
            engine: "oracle".into(),
            capabilities_version: CAPABILITIES_VERSION,
            capabilities: declared,
            conformance_run: Some("9353523a".into()),
            downgrades: vec!["declared_keys: declared provided, downgraded to partial".into()],
        }));
        let pages = render(&o, &r);
        let home = body(&pages, "index.md");
        assert!(home.contains("## Source engines"), "{home}");
        assert!(
            home.contains(
                "**erp** — engine `oracle`, capability list v1, conformance run `9353523a`"
            ),
            "{home}"
        );
        assert!(
            home.contains("| `usage_stats` | absent | not read by the Oracle connector |"),
            "{home}"
        );
        assert!(
            home.contains("- declared_keys: declared provided, downgraded to partial"),
            "{home}"
        );
        let page = pages
            .iter()
            .find(|p| p.body.contains("## Keys and references"))
            .expect("a table page");
        assert!(
            page.body.contains("_The source engine `oracle` has `declared_keys` partial (0 keys read from 2 tables)"),
            "{}",
            page.body
        );
    }

    /// RFC 0298 R2/§4.6: with no `EnumMeaning`, the application model's list values give the
    /// labels — on the column row and in the codes section; a yes/no flag named like personal data
    /// says so, a real candidate is flagged.
    #[test]
    fn the_table_page_shows_code_labels_from_the_application_model() {
        let order = obj(
            ObjectKind::Table,
            "C_ORDER",
            json!({"source": "code", "dialect": "oracle", "primary_key": ["C_ORDER_ID"], "columns": [
                {"name": "C_ORDER_ID", "data_type": "NUMBER(10,0)", "not_null": true},
                {"name": "DOCSTATUS", "data_type": "CHAR(2)", "not_null": true},
                {"name": "SENDEMAIL", "data_type": "CHAR(1)"},
                {"name": "EMAIL", "data_type": "VARCHAR2(60)"},
            ]}),
        );
        let model = obj(
            ObjectKind::Custom("ModelTable".into()),
            "C_ORDER",
            json!({"source": "code", "table_name": "C_ORDER", "columns": {
                "DocStatus": {"business_name": "Document Status", "values": {"CO": "Completed", "DR": "Drafted", "IP": "In Progress", "VO": "Voided"}},
                "SendEMail": {"business_name": "Send EMail", "boolean": true},
            }}),
        );
        let pages = render(&[order, model], &[]);
        let page = body(&pages, "data-model/c/c_order.md");
        let row = page
            .lines()
            .find(|l| l.starts_with("| `DOCSTATUS` |"))
            .expect("a DOCSTATUS row");
        assert!(row.contains("| Document Status |"), "{row}");
        assert!(
            row.contains("`CO` Completed, `DR` Drafted, `IP` In Progress, [1 more](#codes)"),
            "{row}"
        );
        assert!(page.contains("## Codes"), "{page}");
        assert!(page.contains("| `DOCSTATUS` | `VO` | Voided |"), "{page}");
        let send = page
            .lines()
            .find(|l| l.starts_with("| `SENDEMAIL` |"))
            .unwrap();
        assert!(
            send.contains("named like personal data (email) but a yes/no flag"),
            "{send}"
        );
        assert!(send.contains("`Y` yes, `N` no"), "{send}");
        let email = page.lines().find(|l| l.starts_with("| `EMAIL` |")).unwrap();
        assert!(
            email.contains("⚠️ may hold personal data (email)"),
            "{email}"
        );
    }

    /// RFC 0298 follow-up: a PostgreSQL enum column's labels (`enum_values`, from the live
    /// catalog) are its allowed values — on the column row and in the codes section.
    #[test]
    fn the_table_page_shows_the_labels_of_a_database_enum_type() {
        let film = obj(
            ObjectKind::Table,
            "FILM",
            json!({"source": "pagila", "dialect": "postgres", "primary_key": ["film_id"], "columns": [
                {"name": "film_id", "data_type": "integer", "not_null": true},
                {"name": "rating", "data_type": "mpaa_rating", "enum_values": ["G", "PG", "PG-13", "R", "NC-17"]},
            ]}),
        );
        let pages = render(&[film], &[]);
        let page = body(&pages, "data-model/other/film.md");
        let row = page
            .lines()
            .find(|l| l.contains("`rating`") && l.starts_with('|'))
            .expect("a rating row");
        assert!(
            row.contains("one of `G`, `PG`, `PG-13`, `R`, `NC-17`"),
            "{row}"
        );
        assert!(page.contains("## Codes"), "{page}");
        assert!(page.contains("| `rating` | `PG-13` |"), "{page}");
        assert!(!page.contains("label unknown"), "{page}");
        assert!(
            page.contains("The values the database's enum types name for 1 coded column(s)"),
            "{page}"
        );
    }

    /// RFC 0293: a header with its lines, a translation table, a column every table carries and a
    /// code list, through the three model levels and the dictionary.
    #[test]
    fn the_model_pages_collapse_lines_drop_translations_and_state_conventions() {
        let cols = |names: &[(&str, &str, bool)]| {
            json!(
                names
                    .iter()
                    .map(|(n, t, nn)| json!({"name": n, "data_type": t, "not_null": nn}))
                    .collect::<Vec<_>>()
            )
        };
        let table = |name: &str, pk: &str, extra: &[(&str, &str, bool)]| {
            let mut c = vec![
                (pk, "NUMBER(10,0)", true),
                ("CREATED", "TIMESTAMP(6)", true),
            ];
            c.extend_from_slice(extra);
            obj(
                ObjectKind::Table,
                name,
                json!({"source": "code", "dialect": "oracle", "primary_key": [pk], "columns": cols(&c)}),
            )
        };
        let order = table(
            "C_ORDER",
            "C_ORDER_ID",
            &[
                ("C_BPARTNER_ID", "NUMBER(10,0)", false),
                ("DOCSTATUS", "CHAR(2)", true),
                ("GRANDTOTAL", "NUMBER", false),
            ],
        );
        let line = table(
            "C_ORDERLINE",
            "C_ORDERLINE_ID",
            &[
                ("C_ORDER_ID", "NUMBER(10,0)", true),
                ("M_PRODUCT_ID", "NUMBER(10,0)", false),
            ],
        );
        let bp = table(
            "C_BPARTNER",
            "C_BPARTNER_ID",
            &[("ISACTIVE", "CHAR(1)", true)],
        );
        let product = table("M_PRODUCT", "M_PRODUCT_ID", &[]);
        let warehouse = table("M_WAREHOUSE", "M_WAREHOUSE_ID", &[]);
        let trl = table("AD_ELEMENT_TRL", "AD_ELEMENT_TRL_ID", &[]);
        let model = obj(
            ObjectKind::Custom("ModelTable".into()),
            "C_ORDER",
            json!({"source": "code", "table_name": "C_ORDER", "columns": {"C_BPARTNER_ID": {"business_name": "Business Partner"}}}),
        );
        let codes = obj(
            ObjectKind::Custom("EnumMeaning".into()),
            "C_ORDER.DOCSTATUS=CO",
            json!({"source": "code", "table": "C_ORDER", "column": "DOCSTATUS", "value": "CO", "label": "Completed"}),
        );
        let fk = |from: &KirObject, to: &KirObject, desc: &str| {
            let mut r = KirRelationship::new(RelationshipKind::ForeignKey, from.id, to.id);
            r.id = KirId(uuid_for("fk", desc));
            r.properties.insert("fk_desc".into(), json!(desc));
            r
        };
        let rels = vec![
            fk(&line, &order, "C_ORDERLINE.C_ORDER_ID → C_ORDER.C_ORDER_ID"),
            fk(
                &order,
                &bp,
                "C_ORDER.C_BPARTNER_ID → C_BPARTNER.C_BPARTNER_ID",
            ),
            fk(
                &line,
                &product,
                "C_ORDERLINE.M_PRODUCT_ID → M_PRODUCT.M_PRODUCT_ID",
            ),
        ];
        let objects = vec![order, line, bp, product, warehouse, trl, model, codes];
        let scope = BTreeMap::from([(
            "ad_element_trl".to_string(),
            ScopeEntry {
                in_scope: true,
                class: "translation".into(),
                decided: true,
            },
        )]);
        let licences = BTreeMap::from([("code".to_string(), "GPL-2.0".to_string())]);
        let pages = build(&EstateInput {
            objects: &objects,
            relationships: &rels,
            scope: &scope,
            subjects: &[],
            licences: &licences,
            provenance: &Provenance::default(),
            current_conflicts: None,
            max_er_tables: 30,
            integrity: None,
            passport: &PassportInput::default(),
        });

        let concept = body(&pages, "conceptual-model.md");
        assert!(concept.contains("| entities | 4 |"), "{concept}");
        assert!(concept.contains("`C_ORDERLINE` → `C_ORDER`"), "{concept}");
        assert!(
            concept.contains("Left out by class: translation 1."),
            "{concept}"
        );
        assert!(
            concept.contains("C_BPARTNER ||--o{ C_ORDER : \"Business Partner\""),
            "{concept}"
        );
        assert!(
            concept.contains("M_PRODUCT ||--o{ C_ORDER : \"M_PRODUCT_ID\""),
            "a line's key belongs to its header's entity: {concept}"
        );
        assert!(!concept.contains("AD_ELEMENT_TRL {"), "{concept}");

        let logical = body(&pages, "logical-model.md");
        assert!(
            logical.contains("`CREATED`"),
            "the column every table has is a convention: {logical}"
        );
        let c = body(&pages, "logical-model/c.md");
        assert!(
            c.contains("identifier C_BPARTNER_ID FK \"Business Partner\""),
            "{c}"
        );
        assert!(c.contains("code DOCSTATUS"), "{c}");
        assert!(c.contains("amount GRANDTOTAL"), "{c}");
        assert!(c.contains("flag ISACTIVE"), "{c}");
        assert!(!c.contains(" CREATED"), "conventions are not repeated: {c}");
        assert!(
            c.contains("C_BPARTNER |o--o{ C_ORDER"),
            "a nullable key: {c}"
        );
        assert!(
            c.contains("C_ORDER ||--o{ C_ORDERLINE"),
            "a mandatory key: {c}"
        );
        assert!(
            c.contains("#codes)"),
            "coded columns link to the codes: {c}"
        );

        let dict = body(&pages, "data-dictionary/c.md");
        assert!(dict.contains("`CO` = Completed"), "{dict}");
        assert!(dict.contains("→ [C_BPARTNER]"), "{dict}");
        assert!(
            dict.contains(
                "[C_ORDER](../data-model/c/c_order.md) `C_BPARTNER_ID` (Business Partner)"
            ),
            "a business name given for one row only is said in a sentence: {dict}"
        );
        let phy = body(&pages, "physical-model.md");
        assert!(phy.contains("| `number` | "), "{phy}");
        assert!(body(&pages, "index.md").contains("conceptual-model.md"));
    }

    #[test]
    fn no_value_ever_reaches_a_page() {
        let (o, r) = fixture();
        let pages = render(&o, &r);
        for p in &pages {
            assert!(!p.body.contains("SECRET-"), "{} shows a value", p.path);
        }
        let order = body(&pages, "data-model/c/c_order.md");
        assert!(
            order.contains("| `C_BPARTNER_ID` | Business Partner | NUMBER(10,0) | → [C_BPARTNER](../../data-model/c/c_bpartner.md) |  |  | Identifies a business partner; 1 null(s), 3 distinct when profiled |"),
            "{order}"
        );
    }

    #[test]
    fn text_from_a_source_without_a_licence_is_left_out_and_counted() {
        let (o, r) = fixture();
        let pages = render(&o, &r);
        let order = body(&pages, "data-model/c/c_order.md");
        // The database comment is dropped (db: unknown); the model's description (GPL) is used.
        assert!(!order.contains("database comment"), "{order}");
        assert!(order.contains("Sales order (model)"), "{order}");
        // A check expression is database text too.
        assert!(!order.contains("IsActive in"), "{order}");
        let home = body(&pages, "index.md");
        assert!(home.contains("| `db` | unknown | left out ("), "{home}");
        assert!(home.contains("| `code` | GPL-2.0 | used |"), "{home}");
        assert!(pages.iter().all(|p| !p.body.contains("NOT LICENSED TEXT")));
    }

    #[test]
    fn only_in_scope_ddl_and_live_tables_get_pages() {
        let (o, r) = fixture();
        let pages = render(&o, &r);
        let paths: Vec<&str> = pages.iter().map(|p| p.path.as_str()).collect();
        assert!(paths.contains(&"data-model/c/c_order.md"));
        assert!(!paths.contains(&"data-model/t/t_report.md"), "out of scope");
        assert!(
            !paths.iter().any(|p| p.contains("from_a_pdf")),
            "a PDF table is not a table here"
        );
        let area = body(&pages, "data-model/t/index.md");
        assert!(area.contains("| `T_REPORT` | transient | out |"), "{area}");
    }

    #[test]
    fn keys_lifecycles_routines_and_diagrams() {
        let (o, r) = fixture();
        let pages = render(&o, &r);
        let order = body(&pages, "data-model/c/c_order.md");
        assert!(order.contains("C_BPARTNER ||--o{ C_ORDER"), "{order}");
        assert!(
            order.contains("[C_BPARTNER](../../data-model/c/c_bpartner.md)"),
            "{order}"
        );
        assert!(order.contains("updates: **po_only**"), "{order}");
        assert!(
            order.contains("[documentNo](../../logic/documentno.md)"),
            "{order}"
        );
        let lc = body(&pages, "lifecycles/index.md");
        assert!(lc.contains("| `MOrder` | ✓ 5 |  |  | ✓ 9 |"), "{lc}");
        let g = body(&pages, "glossary/b.md");
        assert!(
            g.contains("| **Business Partner** | Identifies a business partner |"),
            "{g}"
        );
        assert!(body(&pages, "logic/documentno.md").contains("**Reads:**"));
    }

    /// QA: a table in two databases (the source and a ClickHouse copy, which declares no keys)
    /// keeps the source's foreign keys and primary key on its page, whichever id sorts first.
    #[test]
    fn a_copy_without_keys_does_not_hide_the_sources_keys() {
        for copy_id in [uuid::Uuid::nil(), uuid::Uuid::max()] {
            let (mut o, r) = fixture();
            // Two engines neither of which is Oracle (PostgreSQL and ClickHouse): no dialect
            // preference decides between them.
            for x in o.iter_mut().filter(|x| x.name == "C_ORDER") {
                x.properties.insert("dialect".into(), json!("postgres"));
            }
            let mut copy = obj(
                ObjectKind::Table,
                "C_ORDER",
                json!({"origin": "live", "database": "ch", "owner": "default",
                       "columns": [{"name": "C_ORDER_ID", "data_type": "Int64"}]}),
            );
            copy.id = KirId(copy_id);
            o.push(copy);
            let pages = render(&o, &r);
            let order = body(&pages, "data-model/c/c_order.md");
            assert!(order.contains("C_BPARTNER ||--o{ C_ORDER"), "{order}");
            assert!(order.contains("read from database `db`"), "{order}");
        }
    }

    #[test]
    fn nested_statements_are_listed_in_source_order() {
        let (mut o, mut r) = fixture();
        let routine = o.iter().find(|x| x.name == "documentNo").unwrap().id;
        let block = obj(
            ObjectKind::Custom("ProcedureStatement".into()),
            "documentNo#0",
            json!({"stmt": "block", "index": 0, "depth": 0, "line": 3}),
        );
        let assign = obj(
            ObjectKind::Custom("ProcedureStatement".into()),
            "documentNo#1",
            json!({"stmt": "if", "index": 1, "depth": 1, "line": 4, "conditions": ["v > 0"], "reads": ["c_order"]}),
        );
        for (from, to, n) in [(routine, block.id, "a"), (block.id, assign.id, "b")] {
            let mut c = KirRelationship::new(RelationshipKind::Contains, from, to);
            c.id = KirId(uuid_for("contains", n));
            r.push(c);
        }
        o.push(assign);
        o.push(block);
        let pages = render(&o, &r);
        let p = body(&pages, "logic/documentno.md");
        let a = p.find("`block`").expect(p);
        let b = p.find("· `if`").expect(p);
        assert!(a < b, "{p}");
        // The routine's text is database text (db: unknown here): its condition is left out.
        assert!(!p.contains("v > 0"), "{p}");
    }

    #[test]
    fn the_er_diagram_is_capped_by_connections() {
        let (mut o, mut r) = fixture();
        for i in 0..5 {
            let t = obj(
                ObjectKind::Table,
                &format!("C_X{i}"),
                json!({"origin": "live", "database": "db"}),
            );
            let mut fk = KirRelationship::new(RelationshipKind::ForeignKey, t.id, o[0].id);
            fk.id = KirId(uuid_for("fkx", &i.to_string()));
            r.push(fk);
            o.push(t);
        }
        let m_input_pages = {
            let mut scope = BTreeMap::new();
            scope.insert(
                "t_report".to_string(),
                ScopeEntry {
                    in_scope: false,
                    class: "transient".into(),
                    decided: false,
                },
            );
            let lic = BTreeMap::new();
            let prov = Provenance::default();
            build(&EstateInput {
                objects: &o,
                relationships: &r,
                scope: &scope,
                subjects: &[],
                licences: &lic,
                provenance: &prov,
                current_conflicts: None,
                max_er_tables: 3,
                integrity: None,
                passport: &PassportInput::default(),
            })
        };
        let area = body(&m_input_pages, "data-model/c/index.md");
        assert!(
            area.contains("the 3 most connected tables; 4 more"),
            "{area}"
        );
        assert!(area.contains("C_ORDER"), "the hub is drawn");
    }

    #[test]
    fn output_does_not_depend_on_input_order() {
        let (mut o, mut r) = fixture();
        let a = render(&o, &r);
        o.reverse();
        r.reverse();
        assert_eq!(a, render(&o, &r));
    }

    #[test]
    fn licence_files_are_recognised() {
        assert_eq!(
            detect_licence("GNU General Public License\nVersion 2, June 1991"),
            Some("GPL-2.0")
        );
        assert_eq!(
            detect_licence("Apache License\nVersion 2.0, January 2004"),
            Some("Apache-2.0")
        );
        assert_eq!(
            detect_licence("Permission is hereby granted, free of charge, to any person"),
            Some("MIT")
        );
        assert_eq!(detect_licence("All rights reserved."), None);
        let gpl2 = format!(
            "# GNU General Public License\nVersion 2, June 1991\n{}use the GNU Library General Public License instead",
            "x".repeat(700)
        );
        assert_eq!(detect_licence(&gpl2), Some("GPL-2.0"));
        assert!(!licence_allows_text("unknown") && !licence_allows_text("none"));
    }
    /// RFC 0233: the Findings page carries the integrity index's numbers and its errors, except
    /// those about out-of-scope tables.
    #[test]
    fn findings_carry_the_integrity_section_within_scope() {
        let o = vec![
            KirObject::new("orders", ObjectKind::Table).with_property("dialect", json!("postgres")),
            KirObject::new("old_log", ObjectKind::Table)
                .with_property("dialect", json!("postgres")),
        ];
        let scope: BTreeMap<String, ScopeEntry> = [(
            "old_log".to_string(),
            ScopeEntry {
                in_scope: false,
                class: "log".into(),
                decided: true,
            },
        )]
        .into();
        let row = |target: &str| IntegrityRow {
            severity: "error".into(),
            kind: "UnresolvedReference".into(),
            target: target.into(),
            location: "sql/a.sql:3".into(),
            reason: "no compiled relation has this name".into(),
        };
        let summary = IntegritySummary {
            computed_at: Some("2026-10-30 16:07 UTC".into()),
            resolution: Some(0.98),
            cross_system_resolution: None,
            cycles: 1,
            orphans: vec![("Table".into(), 2)],
            reachability: vec![("sql".into(), "22 of 517 reachable, 95.7% dynamic".into())],
            findings: vec![row("budget_to_project"), row("public.old_log")],
        };
        let lic = BTreeMap::new();
        let prov = Provenance::default();
        let pages = build(&EstateInput {
            objects: &o,
            relationships: &[],
            scope: &scope,
            subjects: &[],
            licences: &lic,
            provenance: &prov,
            current_conflicts: None,
            max_er_tables: 30,
            integrity: Some(&summary),
            passport: &PassportInput::default(),
        });
        let f = body(&pages, "findings/index.md");
        assert!(f.contains("## Reference integrity"), "{f}");
        assert!(f.contains("References resolved: **98.0%**"));
        assert!(f.contains("budget_to_project"));
        assert!(
            !f.contains("public.old_log"),
            "an out-of-scope table's finding is left out"
        );
        assert!(f.contains("95.7% dynamic"));
    }

    /// RFC 0296: every integrity finding of warning or above is a risk; open questions follow,
    /// highest priority first; each review subject is a decision record.
    #[test]
    fn registers_hold_every_finding_and_subjects_are_decisions() {
        let q = |text: &str, priority: f64, blocking: bool| {
            KirObject::new(text, ObjectKind::Custom("OpenQuestion".into()))
                .with_property("text", json!(text))
                .with_property("table", json!("orders"))
                .with_property("priority", json!(priority))
                .with_property("blocking", json!(blocking))
        };
        let o = vec![
            KirObject::new("orders", ObjectKind::Table).with_property("dialect", json!("postgres")),
            q("what does status X mean?", 0.4, false),
            q("is orders.total net or gross?", 0.9, true),
            q("answered one", 0.99, false),
        ];
        let mut passport = PassportInput::default();
        for (o, status) in o[1..].iter().zip(["open", "open", "answered"]) {
            passport.questions.insert(
                o.id.to_string(),
                passport::QuestionState {
                    status: status.into(),
                    addressee: None,
                },
            );
        }
        let row = |severity: &str, kind: &str, target: &str| IntegrityRow {
            severity: severity.into(),
            kind: kind.into(),
            target: target.into(),
            location: "src/A.java:3".into(),
            reason: "why".into(),
        };
        let summary = IntegritySummary {
            computed_at: None,
            resolution: None,
            cross_system_resolution: None,
            cycles: 1,
            orphans: vec![],
            reachability: vec![],
            findings: vec![
                row("warning", "ReferenceCycle", "A → B"),
                row("error", "UnresolvedReference", "missing_table"),
            ],
        };
        let subjects = [
            SubjectLine {
                subject: "scope".into(),
                items: 3,
                blocking: 0,
                state: "valid".into(),
                signed_by: Some("ana".into()),
                signed_at: Some("2026-12-01".into()),
                note: None,
            },
            SubjectLine {
                subject: "pii".into(),
                items: 2,
                blocking: 1,
                state: "stale".into(),
                signed_by: Some("bo".into()),
                signed_at: Some("2026-11-01".into()),
                note: Some("1 items added, 0 removed, 0 changed since signing".into()),
            },
        ];
        let (lic, prov, scope) = (BTreeMap::new(), Provenance::default(), BTreeMap::new());
        let pages = build(&EstateInput {
            objects: &o,
            relationships: &[],
            scope: &scope,
            subjects: &subjects,
            licences: &lic,
            provenance: &prov,
            current_conflicts: None,
            max_er_tables: 30,
            integrity: Some(&summary),
            passport: &passport,
        });
        let risks = body(&pages, "findings/risks.md");
        let lines: Vec<&str> = risks
            .lines()
            .filter(|l| l.starts_with("| High") || l.starts_with("| Medium"))
            .collect();
        assert_eq!(lines.len(), 4, "{risks}");
        assert!(
            lines[0].contains("missing_table"),
            "an error is High and leads: {risks}"
        );
        assert!(
            lines[1].contains("(blocking): is orders.total net or gross?"),
            "{risks}"
        );
        assert!(lines[2].contains("A → B"), "{risks}");
        assert!(lines[3].contains("status X"), "{risks}");
        assert!(!risks.contains("answered one"));
        let debt = body(&pages, "findings/tech-debt.md");
        assert!(
            debt.contains("`ReferenceCycle`") && debt.contains("Module cycles: **1**"),
            "{debt}"
        );
        let index = body(&pages, "review-decisions/index.md");
        assert!(
            index.contains("| Accepted | ana on 2026-12-01 |"),
            "{index}"
        );
        let pii = body(&pages, "review-decisions/pii.md");
        assert!(pii.contains("**Status:** Superseded"), "{pii}");
        assert!(pii.contains("**Superseded:** 1 items added"), "{pii}");
        assert!(body(&pages, "index.md").contains("findings/risks.md"));
    }

    // ── RFC 0254 §3.6: the source passport ─────────────────────────────────────────────────

    fn custom_obj(kind: &str, name: &str, props: Value) -> KirObject {
        obj(ObjectKind::Custom(kind.into()), name, props)
    }

    /// The fixture plus one of everything the passport reads about `C_ORDER`, and the items it
    /// must leave out (not current, withdrawn, obsolete).
    fn passport_fixture() -> (Vec<KirObject>, Vec<KirRelationship>, PassportInput) {
        let (mut o, r) = fixture();
        let order = o[0].clone();
        let grain = custom_obj(
            "GrainCandidate",
            "grain of ADEMPIERE.C_ORDER",
            json!({"status": "declared", "source": "declared", "database": "db",
                   "owner": "ADEMPIERE", "table": "C_ORDER", "key": ["C_ORDER_ID"],
                   "rows": 8, "measured_at": "2026-11-01T10:00:00Z"}),
        );
        let stale_grain = custom_obj(
            "GrainCandidate",
            "old grain",
            json!({"status": "hypothesis", "source": "measured", "table": "C_ORDER",
                   "key": ["STALE_KEY"]}),
        );
        let fk = custom_obj(
            "FkCandidate",
            "C_ORDER.SALESREP_ID → C_BPARTNER.C_BPARTNER_ID",
            json!({"status": "hypothesis", "database": "db", "child_owner": "ADEMPIERE",
                   "child_table": "C_ORDER", "child_column": "SALESREP_ID",
                   "parent_owner": "ADEMPIERE", "parent_table": "C_BPARTNER",
                   "parent_column": "C_BPARTNER_ID", "seed": "both",
                   "verdict": "relationship_with_orphans", "orphans": 1, "population": 8,
                   "inclusion_rate": 0.875, "code_sources": ["MOrder.java#40"],
                   "measured_at": "2026-11-01T10:00:00Z"}),
        );
        let stale_fk = custom_obj(
            "FkCandidate",
            "stale",
            json!({"child_table": "C_ORDER", "child_column": "OLD_FK_COLUMN",
                   "parent_table": "C_BPARTNER", "parent_column": "X", "seed": "data"}),
        );
        let completed = custom_obj(
            "EnumMeaning",
            "C_ORDER.DOCSTATUS = CO",
            json!({"status": "confirmed", "table": "C_ORDER", "column": "DOCSTATUS",
                   "value": "CO", "label": "Completed", "sources": ["code"],
                   "meanings": [{"label": "Completed", "source": "constant",
                                 "path": "X_C_Order.java", "line": 12}],
                   "data_usage": [{"database": "db", "rows": 6, "share": 0.75,
                                   "first_seen": "2019-01", "last_seen": "2026-10",
                                   "dead": false, "never_seen": false}],
                   "implies": [{"database": "db", "column": "DATEPROMISED", "then": "not_null",
                                "support": 6}],
                   "data_measured_at": "2026-11-01T10:00:00Z"}),
        );
        let dead = custom_obj(
            "EnumMeaning",
            "C_ORDER.DOCSTATUS = XX",
            json!({"status": "hypothesis", "table": "C_ORDER", "column": "DOCSTATUS",
                   "value": "XX", "label": null, "meanings": [],
                   "data_usage": [{"database": "db", "rows": 0, "share": 0.0,
                                   "dead": false, "never_seen": true}]}),
        );
        let gap = custom_obj(
            "SemanticGap",
            "C_ORDER.DOCSTATUS: data holds values no code names",
            json!({"status": "hypothesis", "gap_type": "data_only_values", "table": "C_ORDER",
                   "column": "DOCSTATUS", "database": "db", "owner": "ADEMPIERE", "rows": 2,
                   "share": 0.25, "distinct": 1, "first_seen": "2020-02",
                   "last_seen": "2026-09"}),
        );
        let assumption = custom_obj(
            "ConflictingEvidence",
            "C_ORDER.code_vs_data:predicate_misses_values",
            json!({"conflict_type": "code_vs_data", "check": "predicate_misses_values",
                   "subject_name": "C_ORDER", "status": "resolved", "resolution": "picked",
                   "picked_claim": {"source": "profile"}, "reviewed_by": "ana",
                   "claims": [
                       {"value": "v_orders handles DOCSTATUS = CO, XX", "path": "sql/v.sql",
                        "line": 4, "source": "View"},
                       {"value": "C_ORDER.DOCSTATUS also holds values none of these branches handles",
                        "path": "profile://db/ADEMPIERE.C_ORDER.DOCSTATUS", "source": "profile"}],
                   "measured": {"rows_unhandled": 2, "share": 0.25, "column_rows": 8}}),
        );
        let range = custom_obj(
            "ConflictingEvidence",
            "C_ORDER.code_vs_data:range_assumption",
            json!({"conflict_type": "code_vs_data", "check": "range_assumption",
                   "subject_name": "C_ORDER", "status": "open", "claims": [],
                   "measured": {"constant": "9", "op": ">",
                                "min": "SECRET-RANGE-MIN", "max": "SECRET-RANGE-MAX"}}),
        );
        let said = custom_obj(
            "Testimony",
            "ana: CO",
            json!({"author": "ana", "channel": "telegram", "sent_at": "2026-11-02T08:00:00Z",
                   "updated_at": "2026-11-02T08:00:00Z", "status": "active",
                   "text": "CO means the order is <b>complete</b>",
                   "about": [completed.id.to_string()], "answers": "",
                   "permalink": "https://t.me/c/1/2"}),
        );
        let withdrawn = {
            let mut w = custom_obj(
                "Testimony",
                "bob: wrong",
                json!({"author": "bob", "channel": "slack", "sent_at": "2026-11-03T08:00:00Z",
                       "updated_at": "2026-11-04T08:00:00Z", "status": "withdrawn",
                       "text": "WITHDRAWN-TEXT", "about": [order.id.to_string()]}),
            );
            w.name = "bob: wrong".into();
            w
        };
        let question = custom_obj(
            "OpenQuestion",
            "What does DOCSTATUS = XX mean?",
            json!({"question_type": "dead_code", "table": "c_order", "column": "docstatus",
                   "text": "`DOCSTATUS = XX` has not appeared, but 1 code path handles it. Can it be dropped?",
                   "priority": 12.0, "blocking": true, "addressees": ["carol", "bob"]}),
        );
        let obsolete = custom_obj(
            "OpenQuestion",
            "obsolete",
            json!({"question_type": "what_is_a_row", "table": "c_order",
                   "text": "OBSOLETE-QUESTION", "priority": 99.0}),
        );
        let note =
            ekos_kir::annotations::annotation_object(&ekos_kir::annotations::NewAnnotation {
                target: order.id.to_string(),
                kind: ekos_kir::annotations::AnnotationKind::Comment,
                text: "Orders before 2019 were migrated".into(),
                rule: None,
                author: "dave".into(),
                scope: ekos_kir::annotations::Scope::Shared,
                term: None,
                target_digest: ekos_kir::annotations::digest_of_object(&order),
                at: "2026-11-05T10:00:00Z".into(),
            });
        if let Some(wb) = o
            .iter_mut()
            .find(|x| x.name == "C_ORDER" && x.kind != ObjectKind::Table)
        {
            wb.properties.insert(
                "data_history".into(),
                json!([{"database": "db", "owner": "ADEMPIERE", "kind": "flag",
                        "columns": ["ISACTIVE"], "rows": 8, "measured": 2,
                        "meaning": "rows whose flag is set"}]),
            );
        }
        let passport = PassportInput {
            current_grain: Some([grain.id.to_string()].into()),
            current_references: Some([fk.id.to_string()].into()),
            current_semantics: None,
            interaction: None,
            observed_facts: 0,
            interaction_findings: Default::default(),
            reviewed: [
                (
                    format!("relationships:{}", fk.id),
                    decision_words(
                        Some(&json!({"relationship": "confirm-with-orphans"})),
                        false,
                    )
                    .unwrap(),
                ),
                (
                    "write-behaviour:table:c_order".to_string(),
                    decision_words(Some(&json!({"behaviour": "confirm"})), false).unwrap(),
                ),
            ]
            .into(),
            questions: [
                (
                    question.id.to_string(),
                    QuestionState {
                        status: "answered".into(),
                        addressee: Some("bob".into()),
                    },
                ),
                (
                    obsolete.id.to_string(),
                    QuestionState {
                        status: "obsolete".into(),
                        addressee: None,
                    },
                ),
            ]
            .into(),
        };
        o.extend([
            grain,
            stale_grain,
            fk,
            stale_fk,
            completed,
            dead,
            gap,
            assumption,
            range,
            said,
            withdrawn,
            question,
            obsolete,
            note,
        ]);
        (o, r, passport)
    }

    fn render_passport(
        objects: &[KirObject],
        rels: &[KirRelationship],
        passport: &PassportInput,
    ) -> Vec<EstatePage> {
        let licences: BTreeMap<String, String> = [
            ("code".to_string(), "GPL-2.0".to_string()),
            ("db".to_string(), "unknown".to_string()),
        ]
        .into();
        let prov = Provenance::default();
        build(&EstateInput {
            objects,
            relationships: rels,
            scope: &BTreeMap::new(),
            subjects: &[],
            licences: &licences,
            provenance: &prov,
            current_conflicts: None,
            max_er_tables: 30,
            integrity: None,
            passport,
        })
    }

    #[test]
    fn the_passport_sections_appear_in_order_with_status_and_evidence() {
        let (o, r, p) = passport_fixture();
        let pages = render_passport(&o, &r, &p);
        let page = body(&pages, "data-model/c/c_order.md");
        let at = |h: &str| page.find(h).unwrap_or_else(|| panic!("no {h}:\n{page}"));
        let order = [
            "## What a row is",
            "## Columns",
            "## Keys and references",
            "## Codes",
            "## How it changes",
            "## What the code assumes",
            "## What people said",
            "## Open questions",
            "## Notes",
        ];
        for w in order.windows(2) {
            assert!(at(w[0]) < at(w[1]), "{} before {}", w[0], w[1]);
        }
        // 1. The grain, with its status and the measurement it rests on.
        assert!(
            page.contains("| `C_ORDER_ID` | primary key declared in the catalog | `db` | confirmed (declared) | `profile://db/ADEMPIERE.C_ORDER` (2026-11-01) |"),
            "{page}"
        );
        assert!(page.contains("8 row(s) when profiled."), "{page}");
        // 2. A data- and code-seeded reference with its verdict and the reviewer's decision.
        assert!(
            page.contains("`both` | `relationship_with_orphans` | 87.5% (1 orphan(s) of 8) | confirmed (with orphans) |"),
            "{page}"
        );
        assert!(page.contains("`MOrder.java#40`"), "{page}");
        // 3. Codes: a confirmed value with its meaning from licensed code, a never-seen one, and
        // the values no code names, counted.
        assert!(
            page.contains("| `DOCSTATUS` | `CO` | Completed | constant | 75.0% | 2019-01 | 2026-10 | in use<br>implies `DATEPROMISED` not null | confirmed | `X_C_Order.java:12`<br>profile (2026-11-01) |"),
            "{page}"
        );
        assert!(page.contains("| `XX` | _unknown_ |"), "{page}");
        assert!(page.contains("never seen | hypothesis"), "{page}");
        assert!(
            page.contains("| _other values_ | _named by no code (1 distinct)_ | data | 25.0% | 2020-02 | 2026-09 | unexplained | hypothesis |"),
            "{page}"
        );
        // 4. Write behaviour: the review and the measured history.
        assert!(page.contains("- status: **confirmed**"), "{page}");
        assert!(
            page.contains("soft-delete flag on `ISACTIVE` — rows whose flag is set: 2 of 8 row(s)"),
            "{page}"
        );
        // 5. Code vs data, decided; counts only.
        assert!(
            page.contains("`predicate_misses_values` | v_orders handles DOCSTATUS = CO, XX |"),
            "{page}"
        );
        assert!(page.contains("2 row(s) unhandled, 25.0%"), "{page}");
        assert!(
            page.contains("confirmed: the data is right by ana"),
            "{page}"
        );
        assert!(page.contains("`range_assumption`"), "{page}");
        // 6. Testimony, cited; HTML is inert; notes from people.
        assert!(
            page.contains("- According to ana (telegram, 2026-11-02): CO means the order is &lt;b&gt;complete&lt;/b&gt; — [message](https://t.me/c/1/2)"),
            "{page}"
        );
        assert!(
            page.contains("- **comment by dave, not approved** — Orders before 2019 were migrated"),
            "{page}"
        );
        // 7. Questions with their computed status and addressee.
        assert!(
            page.contains("| `dead_code` | answered | bob | yes |"),
            "{page}"
        );
        // Code-vs-data findings are not repeated as plain open conflicts.
        assert!(!page.contains("## Open conflicts"), "{page}");
    }

    /// RFC 0252 §3.2(b): "new" in the Codes section — a value the data held before the code named
    /// it, and values no code names that all appeared after the code last changed.
    #[test]
    fn the_passport_marks_new_codes() {
        let (mut o, r, p) = passport_fixture();
        for x in &mut o {
            if x.name == "C_ORDER.DOCSTATUS = CO" {
                x.properties.insert(
                    "code_history".into(),
                    json!({"introduced": "2021-04-02T00:00:00+00:00", "order": "data_before_code",
                           "data_first_seen": "2019-01", "path": "X_C_Order.java", "line": 12}),
                );
            }
            if x.name == "C_ORDER.DOCSTATUS: data holds values no code names" {
                x.properties.insert("new".into(), json!(true));
                x.properties.insert(
                    "code_last_changed".into(),
                    json!({"date": "2019-11-30T00:00:00+00:00", "sha": "abc"}),
                );
            }
        }
        let pages = render_passport(&o, &r, &p);
        let page = body(&pages, "data-model/c/c_order.md");
        assert!(
            page.contains(
                "not null<br>new: in the data before the code named it (code since 2021-04) |"
            ),
            "{page}"
        );
        assert!(
            page.contains(
                "| unexplained<br>new: all first seen after the code last changed (2019-11) |"
            ),
            "{page}"
        );
    }

    #[test]
    fn the_passport_leaves_out_stale_withdrawn_obsolete_and_values() {
        let (o, r, p) = passport_fixture();
        let pages = render_passport(&o, &r, &p);
        for p in &pages {
            for banned in [
                "STALE_KEY",
                "OLD_FK_COLUMN",
                "WITHDRAWN-TEXT",
                "OBSOLETE-QUESTION",
                "SECRET-",
            ] {
                assert!(!p.body.contains(banned), "{} shows {banned}", p.path);
            }
        }
        // A table with nothing to say gets no passport section.
        let bp = body(&pages, "data-model/c/c_bpartner.md");
        for h in [
            "## What a row is",
            "## Codes",
            "## What the code assumes",
            "## What people said",
            "## Open questions",
        ] {
            assert!(!bp.contains(h), "{h} on an empty page:\n{bp}");
        }
        // But a reference into it is listed from its side too.
        assert!(bp.contains("SALESREP_ID"), "{bp}");
    }

    #[test]
    fn a_meaning_from_an_unlicensed_source_is_left_out() {
        let (mut o, r, p) = passport_fixture();
        for x in &mut o {
            if x.name == "C_ORDER.DOCSTATUS = CO" {
                x.properties.insert("sources".into(), json!(["db"]));
            }
        }
        let pages = render_passport(&o, &r, &p);
        let page = body(&pages, "data-model/c/c_order.md");
        // QA: withheld by the licence gate, not unknown.
        assert!(
            page.contains("| `CO` | _withheld: source licence unknown_ |"),
            "{page}"
        );
        assert!(!page.contains("Completed"), "{page}");
    }

    #[test]
    fn the_passport_does_not_depend_on_input_order() {
        let (mut o, mut r, p) = passport_fixture();
        let a = render_passport(&o, &r, &p);
        o.reverse();
        r.reverse();
        assert_eq!(a, render_passport(&o, &r, &p));
    }

    #[test]
    fn decisions_read_as_words() {
        let w = |v: Value| decision_words(Some(&v), false);
        assert_eq!(
            w(json!({"relationship": "confirm"})).as_deref(),
            Some("confirmed")
        );
        assert_eq!(
            w(json!({"relationship": "reject"})).as_deref(),
            Some("rejected")
        );
        assert_eq!(
            w(json!({"behaviour": "override", "fields": {}})).as_deref(),
            Some("confirmed (overridden)")
        );
        assert_eq!(decision_words(None, false), None);
        assert_eq!(
            decision_words(Some(&json!({"relationship": "confirm"})), true).as_deref(),
            Some("hypothesis (decision outdated)")
        );
    }
}
