//! RFC 0293: the source's data model at three levels — conceptual, logical, physical — and its
//! data dictionary.
//!
//! Pure over the estate [`Model`]: the in-scope tables, their columns, the declared foreign keys,
//! the application model's business names and the code lists (`EnumMeaning`). No value is ever
//! read from a row: allowed values come from code lists, booleans, check constraints and
//! references only (the RFC 0214 gate), and text passes the licence gate ([`Model::text`]).

use super::passport;
use super::{
    EstatePage, Model, area_of, cell, code, link, m_id, page, slug, strings, table, table_key,
};
use ekos_kir::KirObject;
use ekos_kir::source_capabilities::Capability;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Scope classes a conceptual model leaves out: they hold no business entity of their own.
pub(super) const NOT_ENTITIES: &[&str] = &["translation", "log", "config", "transient"];

/// One diagram draws at most this many entities.
const MAX_ENTITIES: usize = 40;

/// A column is a convention (audit columns and the like) when this share of in-scope tables have
/// it — and at least `CONVENTION_MIN` tables do.
const CONVENTION_SHARE: f64 = 0.5;
const CONVENTION_MIN: usize = 5;

/// Code values listed in a dictionary cell before "and n more".
const VALUES_SHOWN: usize = 8;

/// A dictionary page holds about this many columns; a larger area is split at table boundaries.
const DICTIONARY_ROWS: usize = 1000;

pub(super) const CONCEPTUAL: &str = "conceptual-model.md";
pub(super) const LOGICAL: &str = "logical-model.md";
pub(super) const PHYSICAL: &str = "physical-model.md";
pub(super) const DICTIONARY: &str = "data-dictionary.md";

fn logical_area_path(area: &str) -> String {
    format!("logical-model/{}.md", slug(area))
}

fn dictionary_area_path(area: &str, part: usize, parts: usize) -> String {
    if parts <= 1 {
        format!("data-dictionary/{}.md", slug(area))
    } else {
        format!("data-dictionary/{}-{part}.md", slug(area))
    }
}

/// An area's tables in pages of about [`DICTIONARY_ROWS`] columns, a table never split.
fn dictionary_parts<'t>(f: &Facts, tables: &[&'t str]) -> Vec<Vec<&'t str>> {
    let mut parts: Vec<Vec<&str>> = vec![Vec::new()];
    let mut rows = 0;
    for t in tables {
        let n = f.columns[t].len();
        if rows > 0 && rows + n > DICTIONARY_ROWS {
            parts.push(Vec::new());
            rows = 0;
        }
        parts.last_mut().expect("one part").push(t);
        rows += n;
    }
    parts
}

/// One column as the model pages see it.
struct Col {
    name: String,
    data_type: String,
    not_null: bool,
    pk: bool,
    fk: bool,
    business: Option<String>,
    description: Option<String>,
    references: Option<String>,
    boolean: bool,
    codes: Vec<(String, Option<String>)>,
}

/// One declared foreign key between two in-scope tables, with its column on the child side.
struct Link<'a> {
    child: &'a str,
    parent: &'a str,
    column: String,
}

/// What every model page reads, computed once.
struct Facts<'a> {
    /// In-scope table names, sorted.
    tables: Vec<&'a str>,
    columns: BTreeMap<&'a str, Vec<Col>>,
    links: Vec<Link<'a>>,
    /// Upper-case column names that are conventions (present in most tables).
    conventions: BTreeSet<String>,
}

/// `A.col → B.col` (the SQL analyzer's `fk_desc`): the child column.
fn fk_column(desc: &str) -> Option<String> {
    let left = desc.split('→').next()?.trim();
    let col = left.rsplit('.').next()?.trim();
    (!col.is_empty()).then(|| col.to_ascii_uppercase())
}

fn columns_of<'a>(
    m: &Model<'a>,
    name: &str,
    t: &'a KirObject,
    fk_cols: &BTreeSet<String>,
) -> Vec<Col> {
    let mt = m.model_tables.get(name).copied();
    let model_cols = mt
        .and_then(|mt| mt.properties.get("columns"))
        .and_then(Value::as_object);
    let pk: BTreeSet<String> = strings(t, "primary_key")
        .into_iter()
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let mut codes = passport::coded_values(m, name, t);
    t.properties
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let cname = c.get("name").and_then(Value::as_str)?;
            let mc = model_cols.and_then(|mc| {
                mc.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(cname))
                    .map(|(_, v)| v)
            });
            let model_text = |k: &str| {
                mc.and_then(|v| v.get(k))
                    .and_then(Value::as_str)
                    .and_then(|s| mt.and_then(|mt| m.text(mt, Some(s))))
            };
            let upper = cname.to_ascii_uppercase();
            Some(Col {
                data_type: c
                    .get("data_type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                not_null: c.get("not_null").and_then(Value::as_bool) == Some(true),
                pk: pk.contains(&upper)
                    || c.get("primary_key").and_then(Value::as_bool) == Some(true),
                fk: fk_cols.contains(&upper),
                business: model_text("business_name"),
                description: m
                    .text(t, c.get("description").and_then(Value::as_str))
                    .or_else(|| model_text("description")),
                references: mc
                    .and_then(|v| v.get("references"))
                    .and_then(Value::as_str)
                    .map(table_key),
                boolean: mc.and_then(|v| v.get("boolean")).and_then(Value::as_bool) == Some(true),
                codes: codes
                    .remove(&cname.to_ascii_lowercase())
                    .unwrap_or_default(),
                name: cname.to_string(),
            })
        })
        .collect()
}

impl<'a> Facts<'a> {
    fn new(m: &'a Model<'a>) -> Self {
        let tables: Vec<&str> = m
            .tables
            .keys()
            .filter(|t| m.in_scope(t))
            .map(String::as_str)
            .collect();
        let in_scope: BTreeSet<&str> = tables.iter().copied().collect();
        let mut fk_cols: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        let mut links = Vec::new();
        let mut seen = BTreeSet::new();
        for f in &m.fks {
            let (Some(child), Some(parent)) = (
                in_scope.get(f.from.as_str()).copied(),
                in_scope.get(f.to.as_str()).copied(),
            ) else {
                continue;
            };
            let desc = f.rel.properties.get("fk_desc").and_then(Value::as_str);
            let Some(column) = desc.and_then(fk_column) else {
                continue;
            };
            fk_cols.entry(child).or_default().insert(column.clone());
            if seen.insert((child, parent, column.clone())) {
                links.push(Link {
                    child,
                    parent,
                    column,
                });
            }
        }
        let mut columns = BTreeMap::new();
        for t in &tables {
            let empty = BTreeSet::new();
            let cols = columns_of(m, t, m.tables[*t], fk_cols.get(t).unwrap_or(&empty));
            columns.insert(*t, cols);
        }
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for cols in columns.values() {
            for c in cols {
                *count.entry(c.name.to_ascii_uppercase()).or_default() += 1;
            }
        }
        let n = tables.len();
        let conventions = count
            .into_iter()
            .filter(|(_, k)| *k >= CONVENTION_MIN && (*k as f64) >= CONVENTION_SHARE * n as f64)
            .map(|(c, _)| c)
            .collect();
        Facts {
            tables,
            columns,
            links,
            conventions,
        }
    }

    fn col(&self, table: &str, column: &str) -> Option<&Col> {
        self.columns
            .get(table)?
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(column))
    }

    /// The child column is the child's whole primary key: one child per parent at most.
    fn one_to_one(&self, l: &Link) -> bool {
        let cols = &self.columns[l.child];
        let pks: Vec<&Col> = cols.iter().filter(|c| c.pk).collect();
        pks.len() == 1 && pks[0].name.eq_ignore_ascii_case(&l.column)
    }
}

/// The logical type of a column (RFC 0293 §Logical model), from its role, then its engine type
/// and name.
fn logical_type(c: &Col) -> &'static str {
    let name = c.name.to_ascii_uppercase();
    let ty = c.data_type.to_ascii_lowercase();
    let numeric = [
        "number", "numeric", "decimal", "int", "float", "double", "real", "serial",
    ]
    .iter()
    .any(|k| ty.contains(k));
    if c.pk || c.fk || (numeric && name.ends_with("_ID")) {
        return "identifier";
    }
    if c.boolean
        || ((ty.starts_with("char(1)") || ty == "boolean" || ty == "bool")
            && name.starts_with("IS"))
    {
        return "flag";
    }
    if !c.codes.is_empty() {
        return "code";
    }
    if ty.contains("time") {
        return "timestamp";
    }
    if ty.starts_with("date") {
        return "date";
    }
    if numeric {
        let has = |ks: &[&str]| ks.iter().any(|k| name.contains(k));
        return if has(&["AMT", "AMOUNT", "PRICE", "COST", "TOTAL", "BALANCE"]) {
            "amount"
        } else if has(&["QTY", "QUANTITY"]) {
            "quantity"
        } else {
            "number"
        };
    }
    if ["char", "text", "clob", "string"]
        .iter()
        .any(|k| ty.contains(k))
    {
        return "text";
    }
    "other"
}

const LOGICAL_TYPES: &str = "| logical type | rule |\n|---|---|\n\
| identifier | a primary or foreign key column, or a numeric column named `…_ID` |\n\
| flag | a yes/no column: the application model's boolean, or a one-character column named `IS…` |\n\
| code | a column with a code list (see the table's *Codes*) |\n\
| timestamp / date | an engine type with a time, or a date type |\n\
| amount / quantity | a numeric column named for an amount (`AMT`, `PRICE`, `COST`, `TOTAL`, `BALANCE`) or a quantity (`QTY`) |\n\
| number | any other numeric column |\n\
| text | a character column |\n";

/// A Mermaid string: no quotes or line breaks.
fn label(s: &str) -> String {
    s.chars()
        .map(|c| if c == '"' || c.is_control() { '\'' } else { c })
        .collect()
}

fn page_body_counts(rows: &[(&str, String)]) -> String {
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|(k, v)| vec![(*k).to_string(), v.clone()])
        .collect();
    table(&["", "count"], &rows)
}

// ── conceptual ───────────────────────────────────────────────────────────────────────────────

/// Tables that are entities, and each table's entity (a line table → its header).
fn entities<'a>(m: &Model, f: &Facts<'a>) -> (BTreeMap<&'a str, &'a str>, Vec<(String, usize)>) {
    let mut excluded: BTreeMap<String, usize> = BTreeMap::new();
    let mut entity: BTreeMap<&str, &str> = BTreeMap::new();
    for t in &f.tables {
        let class = m.scope(t).class;
        if NOT_ENTITIES.contains(&class.as_str()) {
            *excluded.entry(class).or_default() += 1;
        } else {
            entity.insert(t, t);
        }
    }
    // Header/line pairs: `<HEADER>LINE` or `<HEADER>_LINE` with a key to the header.
    for l in &f.links {
        let line =
            l.child == format!("{}LINE", l.parent) || l.child == format!("{}_LINE", l.parent);
        if line && entity.contains_key(l.child) && entity.get(l.parent) == Some(&l.parent) {
            entity.insert(l.child, l.parent);
        }
    }
    (entity, excluded.into_iter().collect())
}

/// Relationship labels per (parent entity, child entity): the key columns' business names.
type Rels<'a> = BTreeMap<(&'a str, &'a str), BTreeSet<String>>;

fn entity_relationships<'a>(f: &Facts<'a>, entity: &BTreeMap<&'a str, &'a str>) -> Rels<'a> {
    let mut rels: Rels = BTreeMap::new();
    for l in &f.links {
        let (Some(p), Some(c)) = (entity.get(l.parent), entity.get(l.child)) else {
            continue;
        };
        if p == c {
            continue;
        }
        let name = f
            .col(l.child, &l.column)
            .and_then(|c| c.business.clone())
            .unwrap_or_else(|| l.column.clone());
        rels.entry((p, c)).or_default().insert(name);
    }
    rels
}

/// One Mermaid relationship line: up to two names, then how many more.
fn entity_edge((p, c): &(&str, &str), names: &BTreeSet<String>) -> String {
    let joined = names.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(2);
    let extra = if more > 0 {
        format!(" +{more}")
    } else {
        String::new()
    };
    format!(
        "  {} ||--o{{ {} : \"{}{extra}\"\n",
        m_id(p),
        m_id(c),
        label(&joined)
    )
}

/// An `erDiagram` of `entities` (the best connected, at most [`MAX_ENTITIES`]) and the
/// relationships among them; how many were left out.
fn entity_diagram(entities: &BTreeSet<&str>, rels: &Rels) -> (String, usize) {
    let edges: Vec<(&(&str, &str), &BTreeSet<String>)> = rels
        .iter()
        .filter(|((p, c), _)| entities.contains(p) && entities.contains(c))
        .collect();
    let mut degree: BTreeMap<&str, usize> = entities.iter().map(|e| (*e, 0)).collect();
    for ((p, c), _) in &edges {
        *degree.entry(p).or_default() += 1;
        *degree.entry(c).or_default() += 1;
    }
    let mut ranked: Vec<(&str, usize)> = degree.into_iter().collect();
    ranked.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    let drawn: BTreeSet<&str> = ranked.iter().take(MAX_ENTITIES).map(|x| x.0).collect();
    let mut b = String::from("```mermaid\nerDiagram\n");
    let mut linked = BTreeSet::new();
    for (k, names) in edges {
        if drawn.contains(k.0) && drawn.contains(k.1) {
            b.push_str(&entity_edge(k, names));
            linked.insert(k.0);
            linked.insert(k.1);
        }
    }
    for e in drawn.iter().filter(|e| !linked.contains(*e)) {
        b.push_str(&format!("  {} {{\n  }}\n", m_id(e)));
    }
    b.push_str("```\n");
    (b, entities.len() - drawn.len())
}

/// Above [`MAX_ENTITIES`]: the relationships between areas, then one diagram per area.
fn area_diagrams(roots: &BTreeSet<&str>, rels: &Rels) -> String {
    let mut between: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (p, c) in rels.keys() {
        let (a, z) = (area_of(p), area_of(c));
        if a != z {
            *between.entry((a, z)).or_default() += 1;
        }
    }
    let mut b = format!(
        "\n## Functional areas\n\n{} entities are drawn per functional area; this overview shows how many relationships run between areas.\n\n```mermaid\nflowchart LR\n",
        roots.len()
    );
    let areas: BTreeSet<String> = roots.iter().map(|e| area_of(e)).collect();
    let node = |a: &str| m_id(&format!("area_{a}"));
    for a in &areas {
        b.push_str(&format!("  {}[\"{}\"]\n", node(a), label(a)));
    }
    for ((a, z), n) in &between {
        b.push_str(&format!("  {} -->|{n}| {}\n", node(a), node(z)));
    }
    b.push_str("```\n");
    for a in &areas {
        let mine: BTreeSet<&str> = roots.iter().copied().filter(|e| &area_of(e) == a).collect();
        let (diagram, left) = entity_diagram(&mine, rels);
        b.push_str(&format!("\n### {a}\n\n{diagram}"));
        if left > 0 {
            b.push_str(&format!(
                "\n{left} more entit(ies) of this area are not drawn (the best connected are).\n"
            ));
        }
    }
    b
}

fn conceptual_page(m: &Model, f: &Facts) -> EstatePage {
    let (entity, excluded) = entities(m, f);
    let roots: BTreeSet<&str> = entity.values().copied().collect();
    let merged: Vec<String> = entity
        .iter()
        .filter(|(t, e)| t != e)
        .map(|(t, e)| format!("{} → {}", code(t), code(e)))
        .collect();
    let rels = entity_relationships(f, &entity);
    let mut b = String::from(
        "The business entities of the source and how they relate: no attributes, no keys. Built from the in-scope tables of the scope review and their declared foreign keys.\n\n",
    );
    b.push_str(&page_body_counts(&[
        ("entities", roots.len().to_string()),
        ("relationships", rels.len().to_string()),
        (
            "line tables folded into their header",
            merged.len().to_string(),
        ),
    ]));
    b.push_str("\n## How the entities were chosen\n\n");
    b.push_str(&format!(
        "- Tables the scope review classes as {} are not entities.\n- A line table (`<HEADER>LINE` or `<HEADER>_LINE`) with a foreign key to its header is part of the header's entity.\n- Foreign keys between two entities are one relationship, named after the key column's business name (else the column).\n",
        NOT_ENTITIES.iter().map(|c| format!("*{c}*")).collect::<Vec<_>>().join(", ")
    ));
    if !excluded.is_empty() {
        let list: Vec<String> = excluded.iter().map(|(c, n)| format!("{c} {n}")).collect();
        b.push_str(&format!("\nLeft out by class: {}.\n", list.join(", ")));
    }
    if !merged.is_empty() {
        b.push_str(&format!("\nFolded: {}.\n", merged.join(", ")));
    }
    if roots.len() <= MAX_ENTITIES {
        b.push_str("\n## Diagram\n\n");
        b.push_str(&entity_diagram(&roots, &rels).0);
    } else {
        b.push_str(&area_diagrams(&roots, &rels));
    }
    page(CONCEPTUAL.into(), "Source conceptual data model", 5, b)
}

// ── logical ──────────────────────────────────────────────────────────────────────────────────

/// `PARENT ||--o{ CHILD`: the parent side `||` when the key column is mandatory, `|o` when it
/// may be empty; the child side `o|` when the key is the child's whole primary key, else `o{`.
fn cardinality(f: &Facts, l: &Link) -> &'static str {
    let mandatory = f
        .col(l.child, &l.column)
        .is_some_and(|c| c.not_null || c.pk);
    match (mandatory, f.one_to_one(l)) {
        (true, true) => "||--o|",
        (true, false) => "||--o{",
        (false, true) => "|o--o|",
        (false, false) => "|o--o{",
    }
}

fn logical_area_page(m: &Model, f: &Facts, area: &str, tables: &[&str]) -> EstatePage {
    let path = logical_area_path(area);
    let mine: BTreeSet<&str> = tables.iter().copied().collect();
    let links: Vec<&Link> = f
        .links
        .iter()
        .filter(|l| mine.contains(l.child) && mine.contains(l.parent))
        .collect();
    let mut degree: BTreeMap<&str, usize> = mine.iter().map(|t| (*t, 0)).collect();
    for l in &links {
        *degree.entry(l.child).or_default() += 1;
        *degree.entry(l.parent).or_default() += 1;
    }
    let mut ranked: Vec<(&str, usize)> = degree.into_iter().collect();
    ranked.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    let cap = m.input.max_er_tables;
    let drawn: BTreeSet<&str> = ranked.iter().take(cap).map(|x| x.0).collect();
    let mut b = format!(
        "Entities of area **{area}** with their attributes and relationships, independent of the engine: a logical type instead of the engine's, no indexes. The columns every table carries are on the [logical model]({}) page, not repeated here.\n\n```mermaid\nerDiagram\n",
        format_args!("{}{LOGICAL}", "../")
    );
    for t in &drawn {
        b.push_str(&format!("  {} {{\n", m_id(t)));
        for c in f.columns[t]
            .iter()
            .filter(|c| !f.conventions.contains(&c.name.to_ascii_uppercase()) || c.pk)
        {
            let key = match (c.pk, c.fk) {
                (true, true) => " PK, FK",
                (true, false) => " PK",
                (false, true) => " FK",
                _ => "",
            };
            let comment = c
                .business
                .as_deref()
                .map(|n| format!(" \"{}\"", label(n)))
                .unwrap_or_default();
            b.push_str(&format!(
                "    {} {}{key}{comment}\n",
                logical_type(c),
                m_id(&c.name)
            ));
        }
        b.push_str("  }\n");
    }
    for l in &links {
        if drawn.contains(l.child) && drawn.contains(l.parent) {
            let name = f
                .col(l.child, &l.column)
                .and_then(|c| c.business.clone())
                .unwrap_or_else(|| l.column.clone());
            b.push_str(&format!(
                "  {} {} {} : \"{}\"\n",
                m_id(l.parent),
                cardinality(f, l),
                m_id(l.child),
                label(&name)
            ));
        }
    }
    b.push_str("```\n");
    let left: Vec<&str> = ranked.iter().skip(cap).map(|x| x.0).collect();
    if !left.is_empty() {
        b.push_str(&format!(
            "\n{} more table(s) of this area are not drawn (the best connected are): {}.\n",
            left.len(),
            left.iter()
                .map(|t| m.table_ref(&path, t))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let coded: Vec<String> = tables
        .iter()
        .flat_map(|t| {
            f.columns[t]
                .iter()
                .filter(|c| !c.codes.is_empty())
                .map(|c| {
                    format!(
                        "[{}]({}#codes)",
                        cell(&format!("{t}.{}", c.name)),
                        link_target(&path, &m.table_path(t))
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    if !coded.is_empty() {
        b.push_str("\n**Coded columns** (their values and meanings are on the table page): ");
        b.push_str(&coded.join(", "));
        b.push_str(".\n");
    }
    page(path, &format!("Logical model — {area}"), 1, b)
}

/// The relative target `link` would write from `from` to `to`.
fn link_target(from: &str, to: &str) -> String {
    format!("{}{to}", "../".repeat(from.matches('/').count()))
}

fn logical_page(m: &Model, f: &Facts, areas: &BTreeMap<String, Vec<&str>>) -> EstatePage {
    let mut b = String::from(
        "Entities, attributes, relationships and cardinality of the source, independent of the engine. One diagram per functional area; the [physical model](physical-model.md) has the engine's types and constraints.\n\n## Logical types\n\n",
    );
    b.push_str(LOGICAL_TYPES);
    b.push_str("\n## Cardinality\n\n`||` the parent is required (the key column is not null), `|o` it may be missing; `o{` a parent has any number of children, `o|` at most one (the key is the child's whole primary key).\n\n## Columns every table carries\n\n");
    if f.conventions.is_empty() {
        b.push_str("None: no column appears in most tables.\n");
    } else {
        b.push_str(&format!(
            "These columns appear in at least half of the {} tables and are left out of the diagrams: {}.\n",
            f.tables.len(),
            f.conventions.iter().map(|c| code(c)).collect::<Vec<_>>().join(", ")
        ));
    }
    b.push_str("\n## Areas\n\n");
    let rows: Vec<Vec<String>> = areas
        .iter()
        .map(|(a, ts)| {
            let attrs: usize = ts.iter().map(|t| f.columns[t].len()).sum();
            vec![
                link(LOGICAL, &logical_area_path(a), a),
                ts.len().to_string(),
                attrs.to_string(),
            ]
        })
        .collect();
    b.push_str(&table(&["area", "tables", "attributes"], &rows));
    let _ = m;
    page(LOGICAL.into(), "Source logical data model", 6, b)
}

// ── physical ─────────────────────────────────────────────────────────────────────────────────

fn physical_page(m: &Model, f: &Facts, areas: &BTreeMap<String, Vec<&str>>) -> EstatePage {
    let mut b = String::from(
        "The source as the database states it: engine types, nullability and declared constraints. Each table's page under [data model](data-model/index.md) is the detail.\n\n",
    );
    b.push_str(&passport::engine_limit(
        m.input.objects,
        Capability::DeclaredKeys,
    ));
    b.push_str("\nIndexes, partitions and tablespaces are not recorded by EKOS's catalog readers, so they are not listed here.\n\n## Areas\n\n");
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let rows: Vec<Vec<String>> = areas
        .iter()
        .map(|(a, ts)| {
            let cols: usize = ts.iter().map(|t| f.columns[t].len()).sum();
            let pks = ts
                .iter()
                .filter(|t| f.columns[*t].iter().any(|c| c.pk))
                .count();
            let fks = f.links.iter().filter(|l| ts.contains(&l.child)).count();
            let checks: usize = ts
                .iter()
                .map(|t| {
                    m.tables[*t]
                        .properties
                        .get("check_constraints")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len)
                })
                .sum();
            for t in ts {
                for c in &f.columns[t] {
                    let head = c
                        .data_type
                        .split('(')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    *types.entry(head).or_default() += 1;
                }
            }
            vec![
                link(PHYSICAL, &format!("data-model/{}/index.md", slug(a)), a),
                ts.len().to_string(),
                cols.to_string(),
                pks.to_string(),
                fks.to_string(),
                checks.to_string(),
            ]
        })
        .collect();
    b.push_str(&table(
        &[
            "area",
            "tables",
            "columns",
            "with a primary key",
            "foreign keys",
            "check constraints",
        ],
        &rows,
    ));
    b.push_str("\n## Engine types in use\n\n");
    let mut types: Vec<(String, usize)> =
        types.into_iter().filter(|(t, _)| !t.is_empty()).collect();
    types.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
    let rows: Vec<Vec<String>> = types
        .iter()
        .map(|(t, n)| vec![code(t), n.to_string()])
        .collect();
    b.push_str(&table(&["type", "columns"], &rows));
    page(PHYSICAL.into(), "Source physical data model", 7, b)
}

// ── dictionary ───────────────────────────────────────────────────────────────────────────────

/// The allowed values of a column: its code list, yes/no, the check constraints that name it, and
/// the table it references. Never a value read from a row.
fn allowed(m: &Model, f: &Facts, path: &str, table: &str, c: &Col) -> String {
    let mut parts = Vec::new();
    if !c.codes.is_empty() {
        let shown: Vec<String> = c
            .codes
            .iter()
            .take(VALUES_SHOWN)
            .map(|(v, meaning)| match meaning {
                Some(x) => format!("{} = {}", code(v), cell(x)),
                None => code(v),
            })
            .collect();
        let more = c.codes.len().saturating_sub(VALUES_SHOWN);
        let mut s = shown.join("; ");
        if more > 0 {
            s.push_str(&format!(
                "; [and {more} more]({}#codes)",
                link_target(path, &m.table_path(table))
            ));
        }
        parts.push(s);
    } else if c.boolean {
        parts.push("`Y`, `N`".into());
    }
    let t = m.tables[table];
    for chk in t
        .properties
        .get("check_constraints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(expr) = m.text(t, chk.get("expression").and_then(Value::as_str)) else {
            continue;
        };
        if expr
            .to_ascii_uppercase()
            .contains(&c.name.to_ascii_uppercase())
        {
            parts.push(format!("check {}", code(&expr)));
        }
    }
    let target = f
        .links
        .iter()
        .find(|l| l.child == table && l.column.eq_ignore_ascii_case(&c.name))
        .map(|l| l.parent.to_string())
        .or_else(|| c.references.clone());
    if let Some(r) = target {
        parts.push(format!("→ {}", m.table_ref(path, &r)));
    }
    parts.join("<br>")
}

fn dictionary_area_page(
    m: &Model,
    f: &Facts,
    area: &str,
    tables: &[&str],
    (part, parts): (usize, usize),
) -> EstatePage {
    let path = dictionary_area_path(area, part, parts);
    let mut rows = Vec::new();
    for t in tables {
        for c in &f.columns[t] {
            rows.push(vec![
                m.table_ref(&path, t),
                code(&c.name),
                cell(&c.data_type),
                if c.not_null || c.pk {
                    "no".into()
                } else {
                    "yes".into()
                },
                logical_type(c).to_string(),
                cell(c.business.as_deref().unwrap_or("")),
                cell(c.description.as_deref().unwrap_or("")),
                allowed(m, f, &path, t, c),
            ]);
        }
    }
    let mut b = format!(
        "Every column of area **{area}**. Allowed values come from code lists, the application model's yes/no columns, check constraints and references; no value is ever read from a row.\n\n"
    );
    b.push_str(&table(
        &[
            "table",
            "column",
            "type",
            "nullable",
            "logical type",
            "business name",
            "description",
            "allowed values",
        ],
        &rows,
    ));
    let title = if parts > 1 {
        format!("Data dictionary — {area} ({part} of {parts})")
    } else {
        format!("Data dictionary — {area}")
    };
    page(path, &title, part, b)
}

fn dictionary_page(f: &Facts, areas: &BTreeMap<String, Vec<&str>>) -> EstatePage {
    let mut b = String::from(
        "Every in-scope column of the source with its business name, meaning and allowed values, one page per functional area. Business names and descriptions come from the application model and the database's comments, shown only from sources with a known licence.\n\n",
    );
    let described = f
        .columns
        .values()
        .flatten()
        .filter(|c| c.business.is_some() || c.description.is_some())
        .count();
    let coded = f
        .columns
        .values()
        .flatten()
        .filter(|c| !c.codes.is_empty())
        .count();
    let total: usize = f.columns.values().map(Vec::len).sum();
    b.push_str(&page_body_counts(&[
        ("columns", total.to_string()),
        ("with a business name or description", described.to_string()),
        ("with a code list", coded.to_string()),
    ]));
    b.push_str("\n## Areas\n\n");
    let rows: Vec<Vec<String>> = areas
        .iter()
        .map(|(a, ts)| {
            let n = dictionary_parts(f, ts).len();
            let pages: Vec<String> = (1..=n)
                .map(|i| {
                    let text = if n == 1 {
                        a.clone()
                    } else {
                        format!("{a} {i}")
                    };
                    link(DICTIONARY, &dictionary_area_path(a, i, n), &text)
                })
                .collect();
            vec![
                pages.join(", "),
                ts.len().to_string(),
                ts.iter()
                    .map(|t| f.columns[t].len())
                    .sum::<usize>()
                    .to_string(),
            ]
        })
        .collect();
    b.push_str(&table(&["area", "tables", "columns"], &rows));
    page(DICTIONARY.into(), "Source data dictionary", 8, b)
}

/// The model and dictionary pages; returns how many entities the conceptual model has.
pub(super) fn pages(m: &Model, out: &mut Vec<EstatePage>) -> usize {
    let f = Facts::new(m);
    let mut areas: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for t in &f.tables {
        areas.entry(area_of(t)).or_default().push(t);
    }
    let concept = conceptual_page(m, &f);
    let entities = entities(m, &f).0.values().collect::<BTreeSet<_>>().len();
    out.push(concept);
    out.push(logical_page(m, &f, &areas));
    out.push(physical_page(m, &f, &areas));
    out.push(dictionary_page(&f, &areas));
    for (a, ts) in &areas {
        out.push(logical_area_page(m, &f, a, ts));
        let parts = dictionary_parts(&f, ts);
        let n = parts.len();
        for (i, part) in parts.iter().enumerate() {
            out.push(dictionary_area_page(m, &f, a, part, (i + 1, n)));
        }
    }
    entities
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, ty: &str) -> Col {
        Col {
            name: name.into(),
            data_type: ty.into(),
            not_null: false,
            pk: false,
            fk: false,
            business: None,
            description: None,
            references: None,
            boolean: false,
            codes: vec![],
        }
    }

    #[test]
    fn logical_types_follow_role_then_type_and_name() {
        let mut c = col("C_ORDER_ID", "NUMBER(10,0)");
        assert_eq!(logical_type(&c), "identifier");
        c = col("ISACTIVE", "CHAR(1)");
        assert_eq!(logical_type(&c), "flag");
        c = col("DOCSTATUS", "CHAR(2)");
        c.codes = vec![("CO".into(), None)];
        assert_eq!(logical_type(&c), "code");
        assert_eq!(logical_type(&col("GRANDTOTAL", "NUMBER")), "amount");
        assert_eq!(
            logical_type(&col("QTYORDERED", "numeric(12,2)")),
            "quantity"
        );
        assert_eq!(logical_type(&col("CREATED", "TIMESTAMP(6)")), "timestamp");
        assert_eq!(logical_type(&col("DATEORDERED", "date")), "date");
        assert_eq!(logical_type(&col("LINE", "NUMBER")), "number");
        assert_eq!(logical_type(&col("NAME", "VARCHAR2(60)")), "text");
    }

    #[test]
    fn the_child_column_comes_from_the_fk_description() {
        assert_eq!(
            fk_column("C_ORDERLINE.C_ORDER_ID → C_ORDER.C_ORDER_ID").as_deref(),
            Some("C_ORDER_ID")
        );
        assert_eq!(fk_column(""), None);
    }
}
