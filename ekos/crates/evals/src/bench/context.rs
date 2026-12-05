//! What a model is shown for one question (RFC 0240 §2.4) and the deterministic measures of it
//! (§2.5): the raw DDL, the EKOS pack rendered from a project's compiled ledger, question-time
//! value lookup, and schema-linking / join-path / value-hit measures read from the gold SQL.

use super::leakage::normalise;
use super::sqlexec::{Cell, Db, Dialect, ExecError, Row};
use anyhow::Result;
use ekos_kir::{KirObject, KirRelationship, ObjectKind, RelationshipKind};
use ekos_sqlgen::conventions::{self as conv, Conventions};
use serde::{Deserialize, Serialize};
use sqlparser::ast::{Expr, Query, TableFactor, Value, Visit, Visitor};
use sqlparser::dialect::SQLiteDialect;
use sqlparser::parser::Parser;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::ControlFlow;
use std::time::Duration;

/// `"name"` / `` `name` `` / `[name]` → `name`.
pub fn unquote(name: &str) -> String {
    let t = name.trim();
    let quoted = (t.starts_with('"') && t.ends_with('"'))
        || (t.starts_with('`') && t.ends_with('`'))
        || (t.starts_with('[') && t.ends_with(']'));
    if quoted && t.len() >= 2 {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// How identifiers are quoted in the text a model is shown (RFC 0271). SQLite accepts
/// backticks, and SQLite prompts keep them; PostgreSQL reads a backtick as an error, so its
/// prompts use double quotes — the model copies what it is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Quotes {
    #[default]
    Backtick,
    Double,
}

impl Quotes {
    pub fn for_dialect(dialect: Dialect) -> Quotes {
        match dialect {
            Dialect::Sqlite => Quotes::Backtick,
            Dialect::Postgres => Quotes::Double,
            Dialect::Mysql => Quotes::Backtick,
        }
    }

    pub fn quote(self, name: &str) -> String {
        match self {
            Quotes::Backtick => quote(name),
            Quotes::Double => super::pgexec::quote_ident(name),
        }
    }
}

// ── The database's own schema ────────────────────────────────────────────────────────────────

/// Tables and columns as the database reports them — the truth the measures are checked against.
#[derive(Debug, Clone, Default)]
pub struct SchemaInfo {
    /// Lower-case table name → its columns as `(name, declared type, pk position)`.
    pub tables: BTreeMap<String, Vec<(String, String, i64)>>,
    /// Original-case table names, in file order.
    pub table_names: Vec<String>,
}

impl SchemaInfo {
    pub fn read(db: &Db) -> Result<SchemaInfo> {
        let names = db.tables()?;
        let mut tables = BTreeMap::new();
        for t in &names {
            tables.insert(t.to_lowercase(), db.columns(t)?);
        }
        Ok(SchemaInfo {
            tables,
            table_names: names,
        })
    }

    pub fn has_table(&self, t: &str) -> bool {
        self.tables.contains_key(&t.to_lowercase())
    }

    pub fn has_column(&self, c: &str) -> bool {
        let c = c.to_lowercase();
        self.tables
            .values()
            .any(|cols| cols.iter().any(|(n, _, _)| n.to_lowercase() == c))
    }
}

/// Cell A/B: the `CREATE TABLE` statements exactly as stored in the database file. A server
/// (RFC 0271/0272) gives them from the catalogue, written the same way for every engine.
pub fn raw_ddl(db: &Db) -> Result<String> {
    if db.dialect() != Dialect::Sqlite {
        return synthesised_ddl(db);
    }
    let mut stmt = db.connection()?.prepare(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
         AND sql IS NOT NULL ORDER BY rowid",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = String::new();
    for r in rows {
        out.push_str(r?.trim());
        out.push_str(";\n\n");
    }
    Ok(out)
}

/// `CREATE TABLE` from the catalogue: columns with their declared types, the primary key, the
/// foreign keys.
fn synthesised_ddl(db: &Db) -> Result<String> {
    let quotes = Quotes::for_dialect(db.dialect());
    let dq = |n: &str| quotes.quote(n);
    let mut out = String::new();
    for t in db.tables()? {
        let cols = db.columns(&t)?;
        let mut body: Vec<String> = cols
            .iter()
            .map(|(c, ty, _)| format!("    {} {ty}", dq(c)))
            .collect();
        let mut pk: Vec<&(String, String, i64)> = cols.iter().filter(|c| c.2 > 0).collect();
        pk.sort_by_key(|c| c.2);
        if !pk.is_empty() {
            let names: Vec<String> = pk.iter().map(|c| dq(&c.0)).collect();
            body.push(format!("    PRIMARY KEY ({})", names.join(", ")));
        }
        for (from, to, to_col) in db.foreign_keys(&t)? {
            let to_col = to_col.unwrap_or_else(|| from.clone());
            body.push(format!(
                "    FOREIGN KEY ({}) REFERENCES {} ({})",
                dq(&from),
                dq(&to),
                dq(&to_col)
            ));
        }
        out.push_str(&format!(
            "CREATE TABLE {} (\n{}\n);\n\n",
            dq(&t),
            body.join(",\n")
        ));
    }
    Ok(out)
}

// ── The EKOS pack ────────────────────────────────────────────────────────────────────────────

/// A column as the compiled ledger records it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackColumn {
    pub name: String,
    pub data_type: String,
    pub primary_key: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackTable {
    pub name: String,
    pub description: Option<String>,
    pub columns: Vec<PackColumn>,
}

/// Cell C/D: one database's compiled knowledge — `Table` objects with their columns and
/// descriptions, and the `ForeignKey` edges as join paths. Built from the ledger only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DbPack {
    pub tables: Vec<PackTable>,
    /// `a.x = b.y`, one per foreign key.
    pub joins: Vec<String>,
    /// RFC 0252 §8: `a.x = b.y`, references found in the data and verified, not declared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_joins: Vec<String>,
    /// RFC 0252 §8: `(table, column)`, a measured single-column key of a table declaring none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_keys: Vec<(String, String)>,
}

impl DbPack {
    pub fn from_ledger(objects: &[KirObject], relationships: &[KirRelationship]) -> DbPack {
        let mut tables: Vec<PackTable> = objects
            .iter()
            .filter(|o| o.kind == ObjectKind::Table)
            .map(|o| PackTable {
                name: unquote(&o.name),
                description: o
                    .properties
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                columns: o
                    .properties
                    .get("columns")
                    .and_then(|v| v.as_array())
                    .map(|cols| cols.iter().filter_map(pack_column).collect())
                    .unwrap_or_default(),
            })
            .collect();
        tables.sort_by(|a, b| a.name.cmp(&b.name));
        tables.dedup_by(|a, b| a.name == b.name);
        let mut joins: Vec<String> = relationships
            .iter()
            .filter(|r| r.kind == RelationshipKind::ForeignKey)
            .filter_map(|r| r.properties.get("fk_desc").and_then(|v| v.as_str()))
            .map(|d| d.replace(['"', '`'], "").replace(" → ", " = "))
            .collect();
        joins.sort();
        joins.dedup();
        DbPack {
            tables,
            joins,
            ..Default::default()
        }
    }

    pub fn table_names(&self) -> BTreeSet<String> {
        self.tables.iter().map(|t| t.name.to_lowercase()).collect()
    }

    pub fn column_names(&self) -> BTreeSet<String> {
        self.tables
            .iter()
            .flat_map(|t| t.columns.iter().map(|c| c.name.to_lowercase()))
            .collect()
    }

    /// The pack as schema text: DDL-shaped, each column annotated with what the ledger knows.
    pub fn render(&self) -> String {
        self.render_with(None, Shown::default())
    }

    /// The pack with each column's profile (RFC 0241) appended to its comment; `examples`
    /// false leaves the example values out (one of the varied renderings).
    pub fn render_with(&self, profile: Option<&Profile>, shown: Shown) -> String {
        let q = |n: &str| shown.quotes.quote(n);
        let mut out = String::new();
        for t in &self.tables {
            if let Some(d) = &t.description {
                out.push_str(&format!("-- {}\n", one_line(d)));
            }
            if let Some(tp) = profile.and_then(|p| p.table(&t.name)) {
                out.push_str(&format!("-- {} rows\n", tp.rows));
            }
            if shown.conventions {
                out.push_str(&repeated_group_lines(t, shown.quotes));
            }
            out.push_str(&format!("CREATE TABLE {} (\n", q(&t.name)));
            let pk: Vec<&str> = t
                .columns
                .iter()
                .filter(|c| c.primary_key)
                .map(|c| c.name.as_str())
                .collect();
            for (i, c) in t.columns.iter().enumerate() {
                let comma = if i + 1 < t.columns.len() || !pk.is_empty() {
                    ","
                } else {
                    ""
                };
                out.push_str(&format!("    {} {}{comma}", q(&c.name), c.data_type));
                let mut notes = Vec::new();
                if let Some(d) = &c.description {
                    notes.push(one_line(d));
                }
                if let Some(cp) = profile.and_then(|p| p.column(&t.name, &c.name)) {
                    notes.push(cp.describe(shown));
                }
                if !notes.is_empty() {
                    out.push_str(&format!(" -- {}", notes.join(" | ")));
                }
                out.push('\n');
            }
            if !pk.is_empty() {
                let pk: Vec<String> = pk.iter().map(|c| q(c)).collect();
                out.push_str(&format!("    PRIMARY KEY ({})\n", pk.join(", ")));
            }
            out.push_str(");\n\n");
        }
        if !self.joins.is_empty() {
            out.push_str("-- Join paths (foreign keys):\n");
            for j in &self.joins {
                out.push_str(&format!("--   {j}\n"));
            }
        }
        self.render_data_signals(&mut out);
        out
    }

    /// RFC 0252 §8: the references and keys found in the data, after the declared join paths.
    fn render_data_signals(&self, out: &mut String) {
        if !self.data_joins.is_empty() {
            out.push_str(
                "-- Join paths found in the data (not declared; every value checked against the parent):\n",
            );
            for j in &self.data_joins {
                out.push_str(&format!("--   {j}\n"));
            }
        }
        if !self.data_keys.is_empty() {
            out.push_str("-- Keys measured in the data (unique, never null; not declared):\n");
            for (t, c) in &self.data_keys {
                out.push_str(&format!("--   {t}({c})\n"));
            }
        }
    }
}

fn pack_column(v: &serde_json::Value) -> Option<PackColumn> {
    Some(PackColumn {
        name: unquote(v.get("name")?.as_str()?),
        data_type: v
            .get("data_type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        primary_key: v.get("primary_key").and_then(|p| p.as_bool()) == Some(true),
        description: v
            .get("description")
            .and_then(|d| d.as_str())
            .map(str::to_string),
    })
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── Question-time value lookup ───────────────────────────────────────────────────────────────

/// The most distinct values a column may have and still be indexed for lookup.
pub const MAX_DISTINCT: i64 = 5000;
/// Longest value indexed.
pub const MAX_VALUE_CHARS: i64 = 80;
/// Most matches shown per question, and per column.
pub const MAX_MATCHES: usize = 12;
const MAX_PER_COLUMN: usize = 3;
/// Words a question uses for its own phrasing; a value spelled like one ("What" is a card name in
/// BIRD's card_games) is not evidence the question names it.
const STOP_VALUES: &[&str] = &[
    "yes", "the", "and", "none", "null", "other", "all", "not", "for", "with", "true", "false",
    "unknown", "total", "average", "number", "what", "which", "who", "whom", "whose", "how",
    "when", "where", "why", "list", "name", "names", "give", "show", "find", "among", "many",
    "much", "most", "least", "more", "less", "each", "every", "any", "are", "was", "were", "has",
    "have", "had", "did", "does", "this", "that", "these", "those", "there", "their", "from",
    "into", "than", "then", "only", "also", "both", "per", "between", "please", "need", "want",
];

/// Distinct text values per column, built once by `prepare` from the database file. Not stored
/// in any ledger: value lookup is a question-time step.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValueIndex {
    /// `(table, column, values)`.
    pub columns: Vec<(String, String, Vec<String>)>,
}

/// A database value whose text the question mentions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueMatch {
    pub table: String,
    pub column: String,
    pub value: String,
}

impl ValueIndex {
    pub fn build(db: &Db, schema: &SchemaInfo) -> Result<ValueIndex> {
        let sql = ProfileSql::for_db(db);
        let mut columns = Vec::new();
        for t in &schema.table_names {
            for (c, ty, _) in &schema.tables[&t.to_lowercase()] {
                if !is_textual(ty) {
                    continue;
                }
                let (qt, qc) = (sql.ident(t), sql.ident(c));
                let limit = Duration::from_secs(PROFILE_QUERY_SECONDS);
                let values = bounded(db, limit, &format!("values of {t}.{c}"), |q| {
                    let distinct = int(&first(q(&format!(
                        "SELECT COUNT(DISTINCT {qc}) FROM {qt}"
                    ))?));
                    if distinct == 0 || distinct > MAX_DISTINCT {
                        return Ok(Vec::new());
                    }
                    let rows = q(&sql.distinct_text_values(&qc, &qt))?;
                    Ok(rows.into_iter().filter_map(text_cell).collect())
                })
                .unwrap_or_default();
                if !values.is_empty() {
                    columns.push((t.clone(), c.clone(), values));
                }
            }
        }
        Ok(ValueIndex { columns })
    }

    /// Values the question names, longest first.
    pub fn lookup(&self, question: &str) -> Vec<ValueMatch> {
        let q = format!(" {} ", normalise(question));
        let mut found: Vec<(usize, usize, ValueMatch)> = Vec::new();
        for (table, column, values) in &self.columns {
            let mut hits: Vec<&String> = values
                .iter()
                .filter(|v| {
                    let n = normalise(v);
                    n.len() >= 3
                        && !STOP_VALUES.contains(&n.as_str())
                        && (n.chars().any(char::is_alphabetic) || n.len() >= 4)
                        && q.contains(&format!(" {n} "))
                })
                .collect();
            hits.sort_by_key(|v| std::cmp::Reverse(v.len()));
            for v in hits.into_iter().take(MAX_PER_COLUMN) {
                found.push((
                    v.len(),
                    values.len(),
                    ValueMatch {
                        table: table.clone(),
                        column: column.clone(),
                        value: v.clone(),
                    },
                ));
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        found.into_iter().take(MAX_MATCHES).map(|f| f.2).collect()
    }
}

/// The lookup result as prompt text.
pub fn render_values(matches: &[ValueMatch], quotes: Quotes) -> String {
    if matches.is_empty() {
        return String::new();
    }
    let mut out = String::from("-- Values in the database that the question mentions:\n");
    for m in matches {
        out.push_str(&format!(
            "--   {}.{} = '{}'\n",
            quotes.quote(&m.table),
            quotes.quote(&m.column),
            m.value.replace('\'', "''")
        ));
    }
    out
}

/// RFC 0276: one line per group of numbered columns of one kind in `t`.
fn repeated_group_lines(t: &PackTable, quotes: Quotes) -> String {
    let cols: Vec<(String, String)> = t
        .columns
        .iter()
        .map(|c| (c.name.clone(), c.data_type.clone()))
        .collect();
    ekos_sqlgen::conventions::repeated_groups(&cols)
        .iter()
        .map(|g| format!("-- {}\n", g.note(&|x: &str| quotes.quote(x))))
        .collect()
}

// ── Column profiles (RFC 0241) ───────────────────────────────────────────────────────────────

/// Share of a text column's distinct values that must hold a comma for it to be read as a list
/// ("Artifact,Creature"); prose columns are excluded by length.
const LIST_SHARE: f64 = 0.05;
const LIST_MAX_CHARS: usize = 60;
const EXAMPLE_CHARS: usize = 40;

/// What a column's profile line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub examples: bool,
    /// RFC 0241 profile v2: the count of empty-string values, and that they mean "missing".
    pub empties: bool,
    /// RFC 0271: identifier quoting, the database's own.
    pub quotes: Quotes,
    /// RFC 0276 (cell `profile-version = 3`): the data's conventions — placeholders, text
    /// formats, grain, twins, rows per value, sentinels, numbered column groups.
    pub conventions: bool,
    /// RFC 0277: the engine's integer cast type in convention notes (`SIGNED` on MySQL).
    pub integer_cast: &'static str,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            examples: true,
            empties: false,
            quotes: Quotes::Backtick,
            conventions: false,
            integer_cast: conv::INTEGER_CAST,
        }
    }
}

/// The profile file's format; `prepare` rebuilds a file older than this.
/// Version 4 (RFC 0276) adds [`ColumnProfile::conventions`]; 5 narrows them (no sign placeholders
/// in numeric text, no id or same-name twins, no date grains).
/// 6 shows rows per value only for 1.5 to 10 rows.
pub const PROFILE_VERSION: u32 = 6;

/// The oldest profile file whose conventions a `profile-version = 3` cell may use.
pub const CONVENTIONS_PROFILE_VERSION: u32 = 6;

/// What the data says about one column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ColumnProfile {
    pub nulls: u64,
    /// Text values that are empty or blank: a second way a value is missing ("no Q3 time" is
    /// `''` in BIRD's formula_1, not NULL). Profile v2.
    #[serde(default)]
    pub empty: u64,
    pub distinct: u64,
    pub unique: bool,
    pub examples: Vec<String>,
    /// Values are comma-separated lists: match an element with `LIKE`, never `=`.
    pub list_valued: bool,
    /// RFC 0242, profile v3: numeric values that stand for "unknown" (`0` or `-1`) with their row
    /// counts. Not shown in the pack text (cells keep their prompts); the checks read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sentinels: Vec<(String, u64)>,
    /// RFC 0276, profile v4: what the data's conventions are. Shown only with
    /// [`Shown::conventions`].
    #[serde(default, skip_serializing_if = "Conventions::is_empty")]
    pub conventions: Conventions,
}

impl ColumnProfile {
    /// `12% null; 6412 distinct; examples: 'a', 'b'` (or `unique`, `list of values: …`).
    pub fn describe(&self, shown: Shown) -> String {
        let mut parts = Vec::new();
        if self.nulls > 0 {
            parts.push(format!("{} null", self.nulls));
        }
        if shown.empties && self.empty > 0 {
            parts.push(format!(
                "{} empty strings ('' also means missing: exclude with <> '' as well as IS NOT NULL)",
                self.empty
            ));
        }
        parts.push(if self.unique {
            format!("unique ({} values)", self.distinct)
        } else {
            format!("{} distinct", self.distinct)
        });
        if self.list_valued {
            parts.push("comma-separated list: match one element with LIKE '%x%'".into());
        }
        if shown.conventions {
            for (v, n) in &self.sentinels {
                parts.push(format!("{n} rows hold {v} (likely 'unknown')"));
            }
            parts.extend(
                self.conventions
                    .notes(&|x: &str| shown.quotes.quote(x), shown.integer_cast),
            );
        }
        if shown.examples && !self.examples.is_empty() {
            let ex: Vec<String> = self
                .examples
                .iter()
                .map(|e| format!("'{}'", e.replace('\'', "''")))
                .collect();
            parts.push(format!("e.g. {}", ex.join(", ")));
        }
        parts.join("; ")
    }
}

/// A column of comma-separated lists ("Artifact,Creature"): at least [`LIST_SHARE`] of its
/// distinct values hold a comma, values are short, and most elements of those values also occur
/// as values on their own — which is what tells a list from a name with a comma in it
/// ("Kaiso, Memory of Loyalty") or a serialised object.
fn is_list_column(distinct_values: &[String]) -> bool {
    if distinct_values.is_empty()
        || distinct_values
            .iter()
            .any(|v| v.chars().count() > LIST_MAX_CHARS)
    {
        return false;
    }
    let with_comma: Vec<&String> = distinct_values.iter().filter(|v| v.contains(',')).collect();
    if (with_comma.len() as f64) < LIST_SHARE * distinct_values.len() as f64 {
        return false;
    }
    let single: BTreeSet<&str> = distinct_values
        .iter()
        .filter(|v| !v.contains(','))
        .map(|v| v.trim())
        .collect();
    let elements: Vec<&str> = with_comma
        .iter()
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    let known = elements.iter().filter(|e| single.contains(*e)).count();
    known * 2 >= elements.len()
}

/// Longest one profile or value-index query may run (RFC 0244: BIRD's test set holds giant
/// databases, and `prepare` must finish).
pub const PROFILE_QUERY_SECONDS: u64 = 60;

/// Runs one statement inside a [`bounded`] block.
type Run<'a> = dyn Fn(&str) -> Result<Vec<Row>, ExecError> + 'a;

/// Runs `f` with a deadline on `db`; `None` (logged) when it fails or runs out of time. `f`
/// runs its statements through the function it is given, all under the one deadline.
fn bounded<T>(
    db: &Db,
    limit: Duration,
    what: &str,
    f: impl FnOnce(&Run<'_>) -> Result<T, ExecError>,
) -> Option<T> {
    let result = db.with_deadline(limit, |deadline| {
        let run = |sql: &str| db.query_until(sql, deadline);
        f(&run)
    });
    match result {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!("{what}: left out ({e})");
            None
        }
    }
}

/// The first row of a result (empty when there is none).
fn first(rows: Vec<Row>) -> Row {
    rows.into_iter().next().unwrap_or_default()
}

fn int(row: &Row) -> i64 {
    int_at(row, 0)
}

fn int_at(row: &Row, i: usize) -> i64 {
    match row.get(i) {
        Some(Cell::Int(n)) => *n,
        Some(Cell::Real(bits)) => f64::from_bits(*bits) as i64,
        _ => 0,
    }
}

fn float_at(row: &Row, i: usize) -> Option<f64> {
    match row.get(i) {
        Some(Cell::Int(n)) => Some(*n as f64),
        Some(Cell::Real(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}

/// The first cell of a row when it is text.
fn text_cell(row: Row) -> Option<String> {
    match row.into_iter().next() {
        Some(Cell::Text(t)) => Some(t),
        _ => None,
    }
}

/// A declared type that holds text (SQLite affinity rules; PostgreSQL `text`, `character …`).
fn is_textual(ty: &str) -> bool {
    let ty = ty.to_uppercase();
    ty.is_empty() || ["CHAR", "TEXT", "CLOB"].iter().any(|k| ty.contains(k))
}

/// A PostgreSQL or MySQL declared type that holds numbers.
fn is_server_numeric(ty: &str) -> bool {
    let ty = ty.to_lowercase();
    ["int", "numeric", "decimal", "real", "double", "float"]
        .iter()
        .any(|k| ty.contains(k))
}

/// How the profile and value-index statements are written for one engine (RFC 0271, 0272). (In
/// PostgreSQL `ORDER BY 1 COLLATE "C"` collates the literal 1, not the first column, and a
/// `DISTINCT` query may only order by what it selects: the collation is on the selected value.) SQLite's
/// text is the text profiles were always built with; PostgreSQL has no `typeof`, so the declared
/// type decides what is text and what is a number.
struct ProfileSql {
    dialect: Dialect,
}

impl ProfileSql {
    fn for_db(db: &Db) -> ProfileSql {
        ProfileSql {
            dialect: db.dialect(),
        }
    }

    fn ident(&self, name: &str) -> String {
        match self.dialect {
            Dialect::Sqlite => quote(name),
            Dialect::Postgres => super::pgexec::quote_ident(name),
            Dialect::Mysql => super::myexec::quote_ident(name),
        }
    }

    fn distinct_text_values(&self, qc: &str, qt: &str) -> String {
        match self.dialect {
            Dialect::Sqlite => format!(
                "SELECT DISTINCT {qc} FROM {qt} WHERE typeof({qc}) = 'text' \
                 AND length({qc}) BETWEEN 1 AND {MAX_VALUE_CHARS} ORDER BY {qc}"
            ),
            Dialect::Postgres => format!(
                "SELECT DISTINCT {qc}::text COLLATE \"C\" AS v FROM {qt} WHERE length({qc}) \
                 BETWEEN 1 AND {MAX_VALUE_CHARS} ORDER BY v"
            ),
            Dialect::Mysql => format!(
                "SELECT DISTINCT CAST({qc} AS CHAR) COLLATE utf8mb4_bin AS v FROM {qt} \
                 WHERE CHAR_LENGTH({qc}) BETWEEN 1 AND {MAX_VALUE_CHARS} ORDER BY v"
            ),
        }
    }

    fn counts(&self, qc: &str, qt: &str, ty: &str) -> String {
        let empty = match self.dialect {
            Dialect::Sqlite => {
                format!("COALESCE(SUM(typeof({qc}) = 'text' AND trim({qc}) = ''), 0)")
            }
            Dialect::Postgres if is_textual(ty) => {
                format!("COALESCE(SUM(CASE WHEN trim({qc}) = '' THEN 1 ELSE 0 END), 0)")
            }
            Dialect::Postgres => "0".to_string(),
            Dialect::Mysql if is_textual(ty) => format!("COALESCE(SUM(TRIM({qc}) = ''), 0)"),
            Dialect::Mysql => "0".to_string(),
        };
        // MySQL's default collation is case-insensitive: distinct text is counted byte for byte,
        // as SQLite and PostgreSQL count it.
        let distinct = match self.dialect {
            Dialect::Mysql if is_textual(ty) => {
                format!("COUNT(DISTINCT CAST({qc} AS CHAR) COLLATE utf8mb4_bin)")
            }
            _ => format!("COUNT(DISTINCT {qc})"),
        };
        let spaces = match self.dialect {
            Dialect::Sqlite => format!(
                "COALESCE(SUM(typeof({qc}) = 'text' AND length({qc}) > 0 AND trim({qc}) = ''), 0)"
            ),
            Dialect::Postgres if is_textual(ty) => format!(
                "COALESCE(SUM(CASE WHEN length({qc}) > 0 AND trim({qc}) = '' THEN 1 ELSE 0 END), 0)"
            ),
            Dialect::Mysql if is_textual(ty) => {
                format!("COALESCE(SUM(CHAR_LENGTH({qc}) > 0 AND TRIM({qc}) = ''), 0)")
            }
            Dialect::Postgres | Dialect::Mysql => "0".to_string(),
        };
        format!("SELECT COUNT(*) - COUNT({qc}), {distinct}, {empty}, {spaces} FROM {qt}")
    }

    /// RFC 0276: a text column's most frequent short values, the candidates for a placeholder.
    fn short_value_counts(&self, qc: &str, qt: &str) -> String {
        match self.dialect {
            Dialect::Sqlite => format!(
                "SELECT {qc}, COUNT(*) FROM {qt} WHERE typeof({qc}) = 'text' \
                 AND length(trim({qc})) BETWEEN 1 AND 7 GROUP BY {qc} ORDER BY 2 DESC, 1 LIMIT 10"
            ),
            Dialect::Postgres => format!(
                "SELECT {qc}::text, COUNT(*) FROM {qt} WHERE length(trim({qc}::text)) \
                 BETWEEN 1 AND 7 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 10"
            ),
            Dialect::Mysql => format!(
                "SELECT CAST({qc} AS CHAR), COUNT(*) FROM {qt} WHERE CHAR_LENGTH(TRIM({qc})) \
                 BETWEEN 1 AND 7 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 10"
            ),
        }
    }

    /// RFC 0276: per value of `code`, its rows and how many rows fill each of `others`.
    fn grain_counts(&self, code: &str, others: &[String], qt: &str) -> String {
        let filled: Vec<String> = others.iter().map(|o| format!("COUNT({o})")).collect();
        let key = match self.dialect {
            Dialect::Sqlite => code.to_string(),
            Dialect::Postgres => format!("{code}::text"),
            Dialect::Mysql => format!("CAST({code} AS CHAR)"),
        };
        format!(
            "SELECT {key}, COUNT(*), {} FROM {qt} GROUP BY 1 ORDER BY 1",
            filled.join(", ")
        )
    }

    fn sample(&self, qc: &str, qt: &str) -> String {
        match self.dialect {
            Dialect::Sqlite => format!(
                "SELECT DISTINCT CAST({qc} AS TEXT) FROM {qt} WHERE {qc} IS NOT NULL LIMIT 2000"
            ),
            Dialect::Postgres => format!(
                "SELECT DISTINCT CAST({qc} AS TEXT) COLLATE \"C\" AS v FROM {qt} \
                 WHERE {qc} IS NOT NULL ORDER BY v LIMIT 2000"
            ),
            Dialect::Mysql => format!(
                "SELECT DISTINCT CAST({qc} AS CHAR) COLLATE utf8mb4_bin AS v FROM {qt} \
                 WHERE {qc} IS NOT NULL ORDER BY v LIMIT 2000"
            ),
        }
    }

    /// `None` when the column cannot hold numbers.
    fn sentinel_counts(&self, qc: &str, qt: &str, ty: &str) -> Option<String> {
        let (num, min) = match self.dialect {
            Dialect::Sqlite => (
                format!("typeof({qc}) IN ('integer', 'real')"),
                format!(
                    "MIN(CASE WHEN typeof({qc}) IN ('integer', 'real') AND {qc} > 0 THEN {qc} END)"
                ),
            ),
            Dialect::Postgres if is_server_numeric(ty) => (
                "TRUE".to_string(),
                format!("MIN(CASE WHEN {qc} > 0 THEN {qc} END)::float8"),
            ),
            Dialect::Mysql if is_server_numeric(ty) => (
                "TRUE".to_string(),
                format!("CAST(MIN(CASE WHEN {qc} > 0 THEN {qc} END) AS DOUBLE)"),
            ),
            Dialect::Postgres | Dialect::Mysql => return None,
        };
        Some(match self.dialect {
            Dialect::Sqlite => format!(
                "SELECT COALESCE(SUM({num} AND {qc} = 0), 0), \
                 COALESCE(SUM({num} AND {qc} = -1), 0), \
                 COALESCE(SUM({num} AND {qc} < 0 AND {qc} <> -1), 0), \
                 {min} FROM {qt}"
            ),
            Dialect::Postgres | Dialect::Mysql => format!(
                "SELECT COALESCE(SUM(CASE WHEN {qc} = 0 THEN 1 ELSE 0 END), 0), \
                 COALESCE(SUM(CASE WHEN {qc} = -1 THEN 1 ELSE 0 END), 0), \
                 COALESCE(SUM(CASE WHEN {qc} < 0 AND {qc} <> -1 THEN 1 ELSE 0 END), 0), \
                 {min} FROM {qt}"
            ),
        })
    }
}

/// One column's statistics, and its distinct values as text (at most 2000).
fn column_profile(
    q: &Run<'_>,
    sql: &ProfileSql,
    (qt, qc, ty): (&str, &str, &str),
    rows: i64,
) -> Result<(ColumnProfile, Vec<String>), ExecError> {
    let counts = first(q(&sql.counts(qc, qt, ty))?);
    let (nulls, distinct, empty) = (int_at(&counts, 0), int_at(&counts, 1), int_at(&counts, 2));
    let blank_spaces = int_at(&counts, 3).max(0) as u64;
    let sample: Vec<String> = q(&sql.sample(qc, qt))?
        .into_iter()
        .filter_map(text_cell)
        .collect();
    let list_valued = is_list_column(&sample);
    let sentinels = match sql.sentinel_counts(qc, qt, ty) {
        Some(stmt) => sentinels(&first(q(&stmt)?), rows),
        None => Vec::new(),
    };
    let examples = sample
        .iter()
        .filter(|v| !v.trim().is_empty())
        .take(3)
        .map(|v| v.chars().take(EXAMPLE_CHARS).collect())
        .collect();
    let unique = distinct > 0 && distinct == rows - nulls && nulls == 0;
    let mut conventions = Conventions {
        blank_spaces,
        ..Default::default()
    };
    if is_textual(ty) {
        let name = qc.trim_matches(|c| c == '"' || c == '`');
        if !list_valued {
            conventions.format = conv::classify_format(name, &sample, unique);
        }
        // In a column of numbers, a sign or a dash is a result ('-' negative), not a gap.
        if conventions.format.is_none() && distinct as u64 >= conv::PLACEHOLDER_MIN_DISTINCT {
            let short: Vec<(String, u64)> = q(&sql.short_value_counts(qc, qt))?
                .into_iter()
                .filter_map(|r| match r.first() {
                    Some(Cell::Text(v)) => Some((v.clone(), int_at(&r, 1).max(0) as u64)),
                    _ => None,
                })
                .collect();
            conventions.placeholders =
                conv::placeholders(&short, rows.max(0) as u64, distinct as u64);
        }
        if !unique {
            conventions.rows_per_value_tenths =
                conv::rows_per_value(rows.max(0) as u64, nulls as u64, distinct as u64);
        }
    }
    let profile = ColumnProfile {
        nulls: nulls as u64,
        empty: empty as u64,
        distinct: distinct as u64,
        unique,
        examples,
        list_valued,
        sentinels,
        conventions,
    };
    Ok((profile, sample))
}

/// Most distinct values a column may have for its value set to be compared for twins (the
/// sample holds every value up to this many).
const TWIN_MAX_VALUES: u64 = 2000;

/// RFC 0276: the grain columns of one table — text columns of 2 to 6 values with no NULLs —
/// with what each of their values never fills.
fn table_grain(
    q: &Run<'_>,
    sql: &ProfileSql,
    qt: &str,
    columns: &[(String, String, i64)],
    profiles: &BTreeMap<String, ColumnProfile>,
) -> Result<BTreeMap<String, Vec<conv::GrainPart>>, ExecError> {
    let mut out = BTreeMap::new();
    for (c, ty, _) in columns {
        let Some(cp) = profiles.get(&c.to_lowercase()) else {
            continue;
        };
        let values = cp.distinct as usize;
        if !is_textual(ty) || cp.nulls > 0 || !(2..=conv::GRAIN_MAX_VALUES).contains(&values) {
            continue;
        }
        let others: Vec<&String> = columns
            .iter()
            .map(|o| &o.0)
            .filter(|o| *o != c && profiles.contains_key(&o.to_lowercase()))
            .collect();
        if others.is_empty() {
            continue;
        }
        let quoted: Vec<String> = others.iter().map(|o| sql.ident(o)).collect();
        let counts: Vec<conv::ValueCounts> = q(&sql.grain_counts(&sql.ident(c), &quoted, qt))?
            .into_iter()
            .map(|r| {
                let value = cell_text(r.first());
                let rows = int_at(&r, 1).max(0) as u64;
                let filled = others
                    .iter()
                    .enumerate()
                    .map(|(i, o)| (o.to_string(), int_at(&r, i + 2).max(0) as u64))
                    .collect();
                (value, rows, filled)
            })
            .collect();
        let parts = conv::grain(&counts);
        if !parts.is_empty() {
            out.insert(c.to_lowercase(), parts);
        }
    }
    Ok(out)
}

fn cell_text(c: Option<&Cell>) -> String {
    match c {
        Some(Cell::Text(t)) => t.clone(),
        Some(Cell::Int(n)) => n.to_string(),
        Some(Cell::Real(bits)) => f64::from_bits(*bits).to_string(),
        _ => String::new(),
    }
}

/// RFC 0276: text columns in different tables holding the same values. `sets`: (table, column)
/// → its non-blank distinct values.
fn mark_twins(
    tables: &mut BTreeMap<String, TableProfile>,
    sets: &BTreeMap<(String, String), (String, String, BTreeSet<String>)>,
) {
    let keys: Vec<&(String, String)> = sets.keys().collect();
    for (i, a) in keys.iter().enumerate() {
        for b in &keys[i + 1..] {
            if a.0 == b.0 {
                continue;
            }
            let (ta, ca, va) = &sets[*a];
            let (tb, cb, vb) = &sets[*b];
            if !conv::twin_names(ca, cb) || !conv::is_twin(va, vb) {
                continue;
            }
            for (key, (ot, oc)) in [(*a, (tb, cb)), (*b, (ta, ca))] {
                if let Some(cp) = tables
                    .get_mut(&key.0)
                    .and_then(|tp| tp.columns.get_mut(&key.1))
                    && cp.conventions.twins.len() < 3
                {
                    cp.conventions.twins.push((ot.clone(), oc.clone()));
                }
            }
        }
    }
}

/// Share of a table's rows a sentinel must hold.
const SENTINEL_SHARE: f64 = 0.01;
/// A `0` is a sentinel only when the column's real values start well above it (heights,
/// weights, years), so a count column whose zeros are real counts is never flagged.
const SENTINEL_GAP: f64 = 10.0;

/// `0` or `-1` used for "unknown" in a numeric column (RFC 0242): `0` when it holds at least
/// [`SENTINEL_SHARE`] of the rows, nothing is negative and the smallest positive value is at least
/// [`SENTINEL_GAP`]; `-1` when it holds that share and no other value is negative. `counts` is
/// the row of [`ProfileSql::sentinel_counts`].
fn sentinels(counts: &Row, rows: i64) -> Vec<(String, u64)> {
    let (zeros, minus_one, other_negative) =
        (int_at(counts, 0), int_at(counts, 1), int_at(counts, 2));
    let min_positive = float_at(counts, 3);
    let enough = |n: i64| n >= 2 && n as f64 >= SENTINEL_SHARE * rows as f64;
    let mut out = Vec::new();
    if enough(zeros)
        && minus_one == 0
        && other_negative == 0
        && min_positive.is_some_and(|m| m >= SENTINEL_GAP)
    {
        out.push(("0".to_string(), zeros as u64));
    }
    if enough(minus_one) && other_negative == 0 && min_positive.is_some() {
        out.push(("-1".to_string(), minus_one as u64));
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TableProfile {
    pub rows: u64,
    /// Lower-case column name → profile.
    pub columns: BTreeMap<String, ColumnProfile>,
}

/// Row counts and column profiles of one database, built by `prepare` from the database file
/// and kept beside the value index — never in a ledger.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// [`PROFILE_VERSION`] when built; files from before versioning read as 1.
    #[serde(default = "profile_v1")]
    pub version: u32,
    /// Lower-case table name → profile.
    pub tables: BTreeMap<String, TableProfile>,
}

fn profile_v1() -> u32 {
    1
}

impl Profile {
    pub fn build(db: &Db, schema: &SchemaInfo) -> Result<Profile> {
        Self::build_within(db, schema, Duration::from_secs(PROFILE_QUERY_SECONDS))
    }

    /// [`Profile::build`] with each table's row count and each column's statistics bounded by
    /// `limit` (RFC 0244): what does not finish in time is left out of the profile (and logged)
    /// rather than holding up `prepare` on a giant table.
    pub fn build_within(db: &Db, schema: &SchemaInfo, limit: Duration) -> Result<Profile> {
        let sql = ProfileSql::for_db(db);
        let mut tables = BTreeMap::new();
        let mut sets = BTreeMap::new();
        for t in &schema.table_names {
            let qt = sql.ident(t);
            let Some(rows) = bounded(db, limit, &format!("row count of {t}"), |q| {
                Ok(int(&first(q(&format!("SELECT COUNT(*) FROM {qt}"))?)))
            }) else {
                continue;
            };
            let mut columns = BTreeMap::new();
            for (c, ty, _) in &schema.tables[&t.to_lowercase()] {
                let qc = sql.ident(c);
                if let Some((cp, sample)) =
                    bounded(db, limit, &format!("profile of {t}.{c}"), |q| {
                        column_profile(q, &sql, (&qt, &qc, ty), rows)
                    })
                {
                    if is_textual(ty) && !cp.unique && (1..=TWIN_MAX_VALUES).contains(&cp.distinct)
                    {
                        let set: BTreeSet<String> = sample
                            .into_iter()
                            .filter(|v| !v.trim().is_empty())
                            .collect();
                        sets.insert(
                            (t.to_lowercase(), c.to_lowercase()),
                            (t.clone(), c.clone(), set),
                        );
                    }
                    columns.insert(c.to_lowercase(), cp);
                }
            }
            let cols = &schema.tables[&t.to_lowercase()];
            if let Some(grains) = bounded(db, limit, &format!("grain of {t}"), |q| {
                table_grain(q, &sql, &qt, cols, &columns)
            }) {
                for (c, parts) in grains {
                    if let Some(cp) = columns.get_mut(&c) {
                        cp.conventions.grain = parts;
                    }
                }
            }
            tables.insert(
                t.to_lowercase(),
                TableProfile {
                    rows: rows as u64,
                    columns,
                },
            );
        }
        mark_twins(&mut tables, &sets);
        Ok(Profile {
            version: PROFILE_VERSION,
            tables,
        })
    }

    pub fn table(&self, t: &str) -> Option<&TableProfile> {
        self.tables.get(&t.to_lowercase())
    }

    /// The profile as a cell below `profile-version = 3` sees it (RFC 0276): no conventions, so
    /// its checks and agent tools answer as they did before version 4 files.
    pub fn without_conventions(mut self) -> Profile {
        for tp in self.tables.values_mut() {
            for cp in tp.columns.values_mut() {
                cp.conventions = Conventions::default();
            }
        }
        self
    }

    pub fn column(&self, t: &str, c: &str) -> Option<&ColumnProfile> {
        self.table(t)?.columns.get(&c.to_lowercase())
    }

    /// The profiles as a comment block, to follow raw DDL.
    pub fn render_block(&self, schema: &SchemaInfo, shown: Shown) -> String {
        let mut out = String::from("-- Column profiles:\n");
        for t in &schema.table_names {
            let Some(tp) = self.table(t) else { continue };
            out.push_str(&format!(
                "-- {} ({} rows)\n",
                shown.quotes.quote(t),
                tp.rows
            ));
            for (c, _, _) in &schema.tables[&t.to_lowercase()] {
                if let Some(cp) = tp.columns.get(&c.to_lowercase()) {
                    out.push_str(&format!(
                        "--   {}: {}\n",
                        shown.quotes.quote(c),
                        cp.describe(shown)
                    ));
                }
            }
        }
        out
    }
}

// ── Value lookup v2 (RFC 0241) ───────────────────────────────────────────────────────────────

/// One value the question names, with every column it occurs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueGroup {
    pub value: String,
    /// `(table, column, list_valued)`.
    pub columns: Vec<(String, String, bool)>,
}

impl ValueIndex {
    /// Value lookup v2: elements of list columns are matched one by one; a one-word value counts
    /// only when the question spells it exactly as stored (not as its first word) or quotes it;
    /// one group per value; rarest (fewest columns) first, then longest.
    pub fn lookup_v2(&self, question: &str, profile: Option<&Profile>) -> Vec<ValueGroup> {
        let q = format!(" {} ", normalise(question));
        let mut groups: BTreeMap<String, Vec<(String, String, bool)>> = BTreeMap::new();
        for (table, column, values) in &self.columns {
            let list = profile
                .and_then(|p| p.column(table, column))
                .is_some_and(|c| c.list_valued);
            let mut candidates: BTreeSet<&str> = BTreeSet::new();
            for v in values {
                if list {
                    candidates.extend(v.split(',').map(str::trim));
                } else {
                    candidates.insert(v.as_str());
                }
            }
            for v in candidates {
                let n = normalise(v);
                if n.len() < 3
                    || STOP_VALUES.contains(&n.as_str())
                    || !(n.chars().any(char::is_alphabetic) || n.len() >= 4)
                    || !q.contains(&format!(" {n} "))
                {
                    continue;
                }
                if !n.contains(' ') && !named_in(question, v) {
                    continue;
                }
                let cols = groups.entry(v.to_string()).or_default();
                if !cols.iter().any(|(t, c, _)| t == table && c == column) {
                    cols.push((table.clone(), column.clone(), list));
                }
            }
        }
        let mut out: Vec<ValueGroup> = groups
            .into_iter()
            .map(|(value, columns)| ValueGroup { value, columns })
            .collect();
        out.sort_by(|a, b| {
            a.columns
                .len()
                .cmp(&b.columns.len())
                .then(b.value.len().cmp(&a.value.len()))
                .then(a.value.cmp(&b.value))
        });
        // The same text in several spellings ('From the Vault' / 'From The Vault') is one idea.
        let mut seen = BTreeSet::new();
        out.retain(|g| seen.insert(g.value.to_lowercase()));
        out.truncate(MAX_MATCHES);
        out
    }
}

/// Whether the question names a one-word value: spelled exactly as stored (case included)
/// somewhere other than as its first word, or inside quotes, or a value with digits.
fn named_in(question: &str, value: &str) -> bool {
    let lower_q = question.to_lowercase();
    let lower_v = value.to_lowercase();
    let mut from = 0;
    while let Some(pos) = lower_q[from..].find(&lower_v) {
        let start = from + pos;
        let end = start + lower_v.len();
        from = end;
        let before = question[..start].chars().next_back();
        let after = question[end..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if !boundary(before) || !boundary(after) {
            continue;
        }
        if matches!(before, Some('\'') | Some('"')) && matches!(after, Some('\'') | Some('"')) {
            return true;
        }
        let first_word = question[..start].trim().is_empty()
            || question[..start].trim_end().ends_with(['.', '?', '!']);
        if question.get(start..end) == Some(value) && !first_word {
            return true;
        }
        if value.chars().any(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

/// Value lookup v2 as prompt text.
pub fn render_value_groups(groups: &[ValueGroup], quotes: Quotes) -> String {
    if groups.is_empty() {
        return String::new();
    }
    let mut out = String::from("-- Values in the database that the question mentions:\n");
    for g in groups {
        let cols: Vec<String> = g
            .columns
            .iter()
            .map(|(t, c, list)| {
                if *list {
                    format!(
                        "{}.{} (list column: {} LIKE '%{}%')",
                        quotes.quote(t),
                        quotes.quote(c),
                        quotes.quote(c),
                        g.value.replace('\'', "''")
                    )
                } else {
                    format!("{}.{}", quotes.quote(t), quotes.quote(c))
                }
            })
            .collect();
        out.push_str(&format!(
            "--   '{}' in {}\n",
            g.value.replace('\'', "''"),
            cols.join(", ")
        ));
    }
    out
}

// ── The checks' view of a database (RFC 0242) ──────────────────────────────────────────────

/// What `ekos-sqlgen`'s checks and agent tools know about one database: the pack's tables,
/// columns, descriptions and join paths when there is a pack (else the file's own schema and
/// foreign keys), each column's profile, and the value index.
pub fn sqlgen_schema(
    db: &Db,
    schema: &SchemaInfo,
    pack: Option<&DbPack>,
    profile: Option<&Profile>,
    values: Option<&ValueIndex>,
) -> Result<ekos_sqlgen::Schema> {
    use ekos_sqlgen::schema::parse_fk_desc;
    let stats = |t: &str, c: &str| {
        profile
            .and_then(|p| p.column(t, c))
            .map(|cp| ekos_sqlgen::ColumnStats {
                nulls: cp.nulls,
                empty: cp.empty,
                distinct: cp.distinct,
                unique: cp.unique,
                examples: cp.examples.clone(),
                list_valued: cp.list_valued,
                sentinels: cp.sentinels.clone(),
                conventions: cp.conventions.clone(),
            })
    };
    let rows = |t: &str| profile.and_then(|p| p.table(t)).map(|tp| tp.rows);
    let (tables, foreign_keys) = match pack {
        Some(pack) => (
            pack.tables
                .iter()
                .map(|t| ekos_sqlgen::Table {
                    name: t.name.clone(),
                    schema: None,
                    database: None,
                    description: t.description.clone(),
                    rows: rows(&t.name),
                    columns: t
                        .columns
                        .iter()
                        .map(|c| ekos_sqlgen::Column {
                            name: c.name.clone(),
                            data_type: c.data_type.clone(),
                            primary_key: c.primary_key,
                            description: c.description.clone(),
                            stats: stats(&t.name, &c.name),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                })
                .collect(),
            pack.joins
                .iter()
                .chain(&pack.data_joins)
                .filter_map(|j| parse_fk_desc(j))
                .collect(),
        ),
        None => {
            let mut fks = Vec::new();
            let mut tables = Vec::new();
            for t in &schema.table_names {
                let cols = &schema.tables[&t.to_lowercase()];
                tables.push(ekos_sqlgen::Table {
                    name: t.clone(),
                    schema: None,
                    database: None,
                    description: None,
                    rows: rows(t),
                    columns: cols
                        .iter()
                        .map(|(c, ty, pk)| ekos_sqlgen::Column {
                            name: c.clone(),
                            data_type: ty.clone(),
                            primary_key: *pk > 0,
                            description: None,
                            stats: stats(t, c),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                });
                let found = db.foreign_keys(t)?;
                for (from, to, to_col) in found {
                    let to_col = to_col.unwrap_or_else(|| {
                        schema
                            .tables
                            .get(&to.to_lowercase())
                            .and_then(|cs| cs.iter().find(|c| c.2 > 0).map(|c| c.0.clone()))
                            .unwrap_or_default()
                    });
                    fks.push(ekos_sqlgen::ForeignKey {
                        from_table: t.clone(),
                        from_column: from,
                        to_table: to,
                        to_column: to_col,
                    });
                }
            }
            (tables, fks)
        }
    };
    let mut indexed = BTreeMap::new();
    for (t, c, vs) in values.map(|v| v.columns.as_slice()).unwrap_or_default() {
        indexed.insert((t.to_lowercase(), c.to_lowercase()), vs.clone());
    }
    Ok(ekos_sqlgen::Schema {
        tables,
        foreign_keys,
        values: indexed,
        ..Default::default()
    })
}

// ── Reading SQL ──────────────────────────────────────────────────────────────────────────────

/// The SQL a model answered with (RFC 0242 moved it into `ekos-sqlgen`, which the agent uses).
pub use ekos_sqlgen::extract_sql;

/// Tables, columns, join pairs and string literals one SQL statement names (lower-cased).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SqlShape {
    pub tables: BTreeSet<String>,
    pub columns: BTreeSet<String>,
    /// Unordered pairs of tables joined by an equality between their columns.
    pub joins: BTreeSet<(String, String)>,
    pub literals: BTreeSet<String>,
}

#[derive(Default)]
struct ShapeVisitor {
    tables: BTreeSet<String>,
    ctes: BTreeSet<String>,
    alias: HashMap<String, String>,
    columns: BTreeSet<String>,
    qualified_eq: Vec<(String, String)>,
    literals: BTreeSet<String>,
}

impl Visitor for ShapeVisitor {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        if let Some(with) = &q.with {
            for cte in &with.cte_tables {
                self.ctes.insert(cte.alias.name.value.to_lowercase());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, f: &TableFactor) -> ControlFlow<()> {
        if let TableFactor::Table { name, alias, .. } = f {
            let table = name
                .0
                .last()
                .map(|i| i.value.to_lowercase())
                .unwrap_or_default();
            self.tables.insert(table.clone());
            self.alias.insert(table.clone(), table.clone());
            if let Some(a) = alias {
                self.alias.insert(a.name.value.to_lowercase(), table);
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        match e {
            Expr::Identifier(i) => {
                self.columns.insert(i.value.to_lowercase());
            }
            Expr::CompoundIdentifier(parts) => {
                if let Some(c) = parts.last() {
                    self.columns.insert(c.value.to_lowercase());
                }
            }
            Expr::BinaryOp {
                left,
                op: sqlparser::ast::BinaryOperator::Eq,
                right,
            } => {
                if let (Expr::CompoundIdentifier(l), Expr::CompoundIdentifier(r)) =
                    (left.as_ref(), right.as_ref())
                    && l.len() >= 2
                    && r.len() >= 2
                {
                    self.qualified_eq.push((
                        l[l.len() - 2].value.to_lowercase(),
                        r[r.len() - 2].value.to_lowercase(),
                    ));
                }
            }
            Expr::Value(Value::SingleQuotedString(s)) => {
                self.literals.insert(s.clone());
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

/// `None` when the statement does not parse as SQLite.
pub fn sql_shape(sql: &str) -> Option<SqlShape> {
    let stmts = Parser::parse_sql(&SQLiteDialect {}, sql).ok()?;
    let mut v = ShapeVisitor::default();
    let _ = stmts.visit(&mut v);
    let resolve = |q: &str| v.alias.get(q).cloned().unwrap_or_else(|| q.to_string());
    let joins = v
        .qualified_eq
        .iter()
        .map(|(a, b)| {
            let (a, b) = (resolve(a), resolve(b));
            if a <= b { (a, b) } else { (b, a) }
        })
        .filter(|(a, b)| a != b)
        .collect();
    let tables = v.tables.difference(&v.ctes).cloned().collect();
    Some(SqlShape {
        tables,
        columns: v.columns,
        joins,
        literals: v.literals,
    })
}

/// Join pairs the context offers: from `a.x = b.y` lines.
pub fn join_pairs(joins: &[String]) -> BTreeSet<(String, String)> {
    joins
        .iter()
        .filter_map(|j| {
            let (l, r) = j.split_once(" = ")?;
            let a = l.split('.').next()?.trim().to_lowercase();
            let b = r.split('.').next()?.trim().to_lowercase();
            Some(if a <= b { (a, b) } else { (b, a) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 0244: a statistic past its deadline is left out; `prepare` does not wait for it.
    #[test]
    fn a_profile_query_past_its_deadline_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.sqlite");
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE big (id INTEGER PRIMARY KEY, v TEXT);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200000)
             INSERT INTO big SELECT i, 'v' || (i % 977) FROM n;",
        )
        .unwrap();
        drop(c);
        let db = Db::open(&path).unwrap();
        let schema = SchemaInfo::read(&db).unwrap();
        let quick = Profile::build_within(&db, &schema, Duration::ZERO).unwrap();
        assert!(
            quick.table("big").is_none_or(|t| t.columns.is_empty()),
            "nothing finishes with no time"
        );
        let full = Profile::build_within(&db, &schema, Duration::from_secs(60)).unwrap();
        assert_eq!(full.column("big", "v").unwrap().distinct, 977);
    }

    #[test]
    fn extracts_the_last_sql_block() {
        let a = "Let me think.\n```sql\nSELECT 1;\n```\nBetter:\n```sql\n-- final\nSELECT a FROM t;\n```";
        assert_eq!(extract_sql(a).as_deref(), Some("SELECT a FROM t"));
        assert_eq!(
            extract_sql("The query is SELECT x FROM y;").as_deref(),
            Some("SELECT x FROM y")
        );
        assert_eq!(extract_sql("I don't know."), None);
    }

    #[test]
    fn the_shape_of_a_join_resolves_aliases_and_skips_ctes() {
        let s = sql_shape(
            "WITH c AS (SELECT 1 AS x) SELECT T1.name FROM customers AS T1 \
             INNER JOIN orders AS T2 ON T1.id = T2.customer_id WHERE T2.city = 'Paris'",
        )
        .unwrap();
        assert_eq!(
            s.tables,
            ["customers", "orders"]
                .map(String::from)
                .into_iter()
                .collect()
        );
        assert!(s.columns.contains("customer_id") && s.columns.contains("city"));
        assert_eq!(
            s.joins,
            [("customers".to_string(), "orders".to_string())].into()
        );
        assert_eq!(s.literals, ["Paris".to_string()].into());
        assert!(sql_shape("SELEC nonsense FROM").is_none());
    }

    #[test]
    fn a_pack_reads_tables_columns_and_foreign_keys_from_the_ledger() {
        let mut t = KirObject::new("\"orders\"", ObjectKind::Table);
        t.properties.insert(
            "columns".into(),
            serde_json::json!([
                {"name": "\"id\"", "data_type": "INTEGER", "primary_key": true},
                {"name": "\"city\"", "data_type": "TEXT", "description": "delivery city"}
            ]),
        );
        let c = KirObject::new("customers", ObjectKind::Table);
        let mut fk = KirRelationship::new(RelationshipKind::ForeignKey, t.id, c.id);
        fk.properties.insert(
            "fk_desc".into(),
            serde_json::json!("\"orders\".\"customer_id\" → \"customers\".\"id\""),
        );
        let pack = DbPack::from_ledger(&[t, c], &[fk]);
        assert_eq!(pack.joins, vec!["orders.customer_id = customers.id"]);
        let text = pack.render();
        assert!(text.contains("`city` TEXT, -- delivery city"), "{text}");
        assert!(text.contains("PRIMARY KEY (`id`)"), "{text}");
        assert_eq!(
            join_pairs(&pack.joins),
            [("customers".to_string(), "orders".to_string())].into()
        );
    }

    #[test]
    fn a_profile_marks_list_columns_counts_and_uniqueness() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.sqlite");
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE cards (id INTEGER PRIMARY KEY, name TEXT, types TEXT, text TEXT);
             INSERT INTO cards VALUES
               (1,'Fireball','Sorcery',NULL),(2,'Fireball','Sorcery',NULL),
               (3,'Ogre','Creature','A big ogre, angry and slow, who likes to smash things all day long'),
               (4,'Golem','Artifact,Creature',NULL),(5,'Elf','Creature',NULL),
               (6,'Kaiso, Memory of Loyalty','Artifact',NULL);",
        )
        .unwrap();
        drop(c);
        let db = Db::open(&path).unwrap();
        let schema = SchemaInfo::read(&db).unwrap();
        let p = Profile::build(&db, &schema).unwrap();
        assert_eq!(p.table("cards").unwrap().rows, 6);
        assert!(p.column("cards", "id").unwrap().unique);
        let name = p.column("cards", "name").unwrap();
        assert_eq!((name.distinct, name.unique), (5, false));
        // A name with a comma in it is not a list.
        assert!(!name.list_valued);
        assert!(p.column("cards", "types").unwrap().list_valued);
        // Prose with commas is not a list.
        assert!(!p.column("cards", "text").unwrap().list_valued);
        assert_eq!(p.column("cards", "text").unwrap().nulls, 5);
        let pack = DbPack {
            tables: vec![PackTable {
                name: "cards".into(),
                description: None,
                columns: vec![PackColumn {
                    name: "types".into(),
                    data_type: "TEXT".into(),
                    primary_key: false,
                    description: Some("card types".into()),
                }],
            }],
            joins: vec![],
            ..Default::default()
        };
        let text = pack.render_with(Some(&p), Shown::default());
        assert!(text.contains("-- 6 rows"), "{text}");
        assert!(
            text.contains("card types | 4 distinct; comma-separated list"),
            "{text}"
        );
        assert!(text.contains("e.g. 'Sorcery'"), "{text}");
        let no_examples = Shown {
            examples: false,
            ..Shown::default()
        };
        assert!(!pack.render_with(Some(&p), no_examples).contains("e.g."));
        assert!(
            p.render_block(&schema, Shown::default())
                .contains("-- `cards` (6 rows)")
        );
    }

    #[test]
    fn profile_v2_counts_empty_strings_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q.sqlite");
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE qualifying (id INTEGER PRIMARY KEY, q3 TEXT);
             INSERT INTO qualifying VALUES (1,'1:35.554'),(2,''),(3,NULL),(4,'  '),(5,'1:36.001');",
        )
        .unwrap();
        drop(c);
        let db = Db::open(&path).unwrap();
        let schema = SchemaInfo::read(&db).unwrap();
        let p = Profile::build(&db, &schema).unwrap();
        assert_eq!(p.version, PROFILE_VERSION);
        let q3 = p.column("qualifying", "q3").unwrap();
        assert_eq!((q3.nulls, q3.empty), (1, 2));
        assert!(q3.examples.iter().all(|e| !e.trim().is_empty()), "{q3:?}");
        let v2 = Shown {
            empties: true,
            ..Shown::default()
        };
        assert!(
            q3.describe(v2)
                .contains("2 empty strings ('' also means missing")
        );
        // Profile v1 rendering is unchanged, so earlier cells stay reproducible.
        assert!(!q3.describe(Shown::default()).contains("empty"));
        // A file written before versioning reads as v1.
        let old: Profile = serde_json::from_str(r#"{"tables":{}}"#).unwrap();
        assert_eq!(old.version, 1);
    }

    /// RFC 0276: a database whose data follows the conventions K2's tune failures missed.
    fn conventions_db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite");
        let c = rusqlite::Connection::open(&path).unwrap();
        let mut sql = String::from(
            "CREATE TABLE hero (id INTEGER PRIMARY KEY, full_name TEXT, lap TEXT, grade TEXT, kind TEXT);
             CREATE TABLE score (cds TEXT, rtype TEXT, sname TEXT, dname TEXT, school_type TEXT,
                                 code TEXT);
             CREATE TABLE game (id INTEGER PRIMARY KEY, p_1 INTEGER, p_2 INTEGER, p_3 INTEGER);",
        );
        for i in 0..60 {
            let name = if i % 4 == 0 {
                "-".to_string()
            } else {
                format!("Person {}", i / 2)
            };
            let lap = format!("{}:{:02}.{:03}", 1 + i % 2, i % 60, i);
            let grade = if i % 10 == 0 {
                "K".to_string()
            } else {
                (i % 12).to_string()
            };
            let kind = ["High", "Elementary", "Middle", "K-12"][i % 4];
            sql.push_str(&format!(
                "INSERT INTO hero VALUES ({i}, '{name}', '{lap}', '{grade}', '{kind}');"
            ));
            let (rtype, sname) = if i % 3 == 0 {
                ("D", "NULL".to_string())
            } else {
                ("S", format!("'S{i}'"))
            };
            let code = if i % 5 == 0 { " " } else { "UROK" };
            sql.push_str(&format!(
                "INSERT INTO score VALUES ('0{i}', '{rtype}', {sname}, 'D{}', '{kind}', '{code}');",
                i % 7
            ));
        }
        c.execute_batch(&sql).unwrap();
        drop(c);
        (dir, Db::open(&path).unwrap())
    }

    #[test]
    fn profile_v4_finds_the_datas_conventions() {
        let (_dir, db) = conventions_db();
        let schema = SchemaInfo::read(&db).unwrap();
        let p = Profile::build(&db, &schema).unwrap();
        let col = |t: &str, c: &str| p.column(t, c).unwrap().conventions.clone();
        assert_eq!(
            col("hero", "full_name").placeholders,
            vec![("-".to_string(), 15)]
        );
        assert_eq!(
            col("hero", "lap").format.map(|f| f.kind),
            Some(conv::FormatKind::Time)
        );
        let grade = col("hero", "grade").format.unwrap();
        assert_eq!(
            (grade.kind, grade.exceptions),
            (conv::FormatKind::Integer, vec!["K".to_string()])
        );
        // `cds` codes have leading zeros: an identifier, not a number.
        assert!(col("score", "cds").format.is_none());
        let rtype = col("score", "rtype").grain;
        assert_eq!(rtype[0].value, "D");
        assert_eq!(rtype[0].never_filled, vec!["sname".to_string()]);
        assert_eq!(col("score", "code").blank_spaces, 12);
        assert!(
            col("score", "school_type")
                .twins
                .contains(&("hero".to_string(), "kind".to_string()))
        );
        assert!(
            col("hero", "kind")
                .twins
                .contains(&("score".to_string(), "school_type".to_string()))
        );
        // Unique and numeric columns carry nothing.
        assert!(col("hero", "id").is_empty());
    }

    #[test]
    fn conventions_show_only_for_profile_v3_cells_and_v2_text_is_unchanged() {
        let (_dir, db) = conventions_db();
        let schema = SchemaInfo::read(&db).unwrap();
        let p = Profile::build(&db, &schema).unwrap();
        let pack = DbPack {
            tables: ["hero", "score", "game"]
                .iter()
                .map(|t| PackTable {
                    name: t.to_string(),
                    description: None,
                    columns: schema.tables[*t]
                        .iter()
                        .map(|(c, ty, pk)| PackColumn {
                            name: c.clone(),
                            data_type: ty.clone(),
                            primary_key: *pk > 0,
                            description: None,
                        })
                        .collect(),
                })
                .collect(),
            ..Default::default()
        };
        let v2 = Shown {
            empties: true,
            ..Shown::default()
        };
        let v3 = Shown {
            conventions: true,
            ..v2
        };
        let old = pack.render_with(Some(&p.clone().without_conventions()), v2);
        assert_eq!(
            pack.render_with(Some(&p), v2),
            old,
            "v2 text must not change"
        );
        let new = pack.render_with(Some(&p), v3);
        for expected in [
            "'-' on 15 rows mean missing",
            "text times 'M:SS.mmm'",
            "text holding whole numbers (also 'K')",
            "'D' (20 rows) never fill sname",
            "12 values of only spaces",
            "same values as `hero`.`kind`",
            "-- `p_1` … `p_3`: one kind of value in 3 columns",
        ] {
            assert!(new.contains(expected), "{expected}\n{new}");
            assert!(!old.contains(expected));
        }
        // The agent's view carries the same facts.
        let s = sqlgen_schema(&db, &schema, Some(&pack), Some(&p), None).unwrap();
        assert!(s.describe("hero").unwrap().contains("mean missing"));
        // RFC 0276: the bench never offers examples (BIRD allows none from the same databases).
        assert!(s.examples.is_empty());
        let s2 = sqlgen_schema(
            &db,
            &schema,
            Some(&pack),
            Some(&p.without_conventions()),
            None,
        )
        .unwrap();
        assert!(!s2.describe("hero").unwrap().contains("mean missing"));
    }

    #[test]
    fn value_lookup_v2_groups_splits_lists_and_wants_names() {
        let idx = ValueIndex {
            columns: vec![
                (
                    "cards".into(),
                    "types".into(),
                    vec![
                        "Artifact,Creature".into(),
                        "Creature".into(),
                        "Sorcery".into(),
                    ],
                ),
                (
                    "cards".into(),
                    "name".into(),
                    vec!["Order".into(), "Fireball".into()],
                ),
                ("sets".into(), "name".into(), vec!["Fireball".into()]),
            ],
        };
        let mut profile = Profile::default();
        profile.tables.insert(
            "cards".into(),
            TableProfile {
                rows: 3,
                columns: [(
                    "types".to_string(),
                    ColumnProfile {
                        list_valued: true,
                        ..Default::default()
                    },
                )]
                .into(),
            },
        );
        // 'creature' is not spelled as stored ('Creature'); 'Fireball' is; 'order' is not.
        let g = idx.lookup_v2(
            "In what order were the Fireball cards printed, counting each creature once?",
            Some(&profile),
        );
        assert_eq!(g.len(), 1, "{g:?}");
        assert_eq!(g[0].value, "Fireball");
        assert_eq!(g[0].columns.len(), 2, "one line, both columns");
        // Quoted list elements are found inside the list column.
        let g = idx.lookup_v2("How many 'Creature' cards are there?", Some(&profile));
        assert_eq!(g[0].value, "Creature");
        assert!(g[0].columns[0].2, "marked as a list column");
        let text = render_value_groups(&g, Quotes::Backtick);
        // RFC 0271: a PostgreSQL prompt shows the identifiers as PostgreSQL reads them.
        let pg = render_value_groups(&g, Quotes::Double);
        assert!(!pg.contains('`'), "{pg}");
        assert!(pg.contains("\"types\" LIKE '%Creature%'"), "{pg}");
        assert!(text.contains("`types` LIKE '%Creature%'"), "{text}");
        // As the first word of a question, a capital means nothing.
        assert!(idx.lookup_v2("Fireball is a card?", None).is_empty());
    }

    #[test]
    fn value_lookup_finds_whole_words_only() {
        let idx = ValueIndex {
            columns: vec![
                (
                    "client".into(),
                    "city".into(),
                    vec!["Paris".into(), "Par".into(), "New York".into()],
                ),
                ("client".into(), "flag".into(), vec!["yes".into()]),
            ],
        };
        let m = idx.lookup("How many clients in new york or Paris said yes?");
        let what = ValueIndex {
            columns: vec![("cards".into(), "faceName".into(), vec!["What".into()])],
        };
        assert!(what.lookup("What are the cards in deck a?").is_empty());
        let values: Vec<&str> = m.iter().map(|m| m.value.as_str()).collect();
        assert_eq!(values, vec!["New York", "Paris"]);
    }
}
