//! RFC 0298 §4.1–4.3: the reader layer — `guide/` — written for people from the same facts as the
//! reference. Pure, deterministic, no model call (level 1 of §4.4: every sentence is a template
//! filled with ledger facts, and the facts it used are listed in the page's `.facts.json`).
//!
//! * **ranking** (§4.1): every table gets a score from what the ledger knows — read by a mart, a
//!   document lifecycle, a header of line tables, how many tables point at it, rows — gated by the
//!   scope review's class. Tier 1 (core) gets an entity page; the ranking is written to the twin;
//! * **pages** (§4.2): `guide/index.md` by reader, `areas/`, `entities/`, `questions.md`,
//!   `attention.md`; and `scope.md` for the reference (why a table is core, what is not in the
//!   lakehouse).
//!
//! Pages link to the reference with the composer's `@<generator>/<path>` links, so a link follows
//! its target wherever the profile places it; `@/<path>` is a path of the composed tree.

use super::{EstateInput, EstatePage, Model, area_of, cell, code, page, prop, strings, table_key};
use crate::narrate;
use ekos_kir::KirObject;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// What the lakehouse side tells the guide (read by the CLI from the included generator's twin).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReaderInput {
    pub marts: Vec<Mart>,
    /// Upper-case source table name → how the lakehouse loads it.
    pub loaded: BTreeMap<String, Loaded>,
    /// `[docs.reader] core`: always tier 1 (upper case).
    pub core: Vec<String>,
    /// `[docs.reader] core-size` (default 40).
    pub core_size: usize,
    /// The generator whose pages `loaded` and `marts` name (`lakehouse-docs`).
    pub generator: String,
}

/// A gold mart, as the lakehouse twin describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mart {
    pub name: String,
    /// Its page, in the generator's own tree.
    pub page: String,
    pub description: String,
    pub grain: Vec<String>,
    /// Upper-case source tables it reads, through silver and bronze.
    pub reads: BTreeSet<String>,
}

/// One source table the lakehouse loads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    pub bronze: String,
    pub load_mode: Option<String>,
    pub silver: Option<String>,
    pub silver_page: Option<String>,
    pub spec: Option<String>,
}

/// One table's place in the ranking.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rank {
    pub table: String,
    pub score: f64,
    pub tier: u8,
    pub class: String,
    pub reasons: Vec<String>,
}

/// The guide: its pages (paths under the estate's tree, `guide/…` and `scope.md`) and the ranking.
#[derive(Debug, Default)]
pub struct Guide {
    pub pages: Vec<EstatePage>,
    pub ranking: Vec<Rank>,
    /// §4.4 level 2: what `--narrate` may rewrite, one bundle per block.
    pub bundles: Vec<narrate::Bundle>,
}

/// Default number of core entities.
pub const CORE_SIZE: usize = 40;
/// The longest list of names a sentence carries before it says "and N more".
const NAMES: usize = 6;

// ── product knowledge (shipped with the profile; small) ────────────────────────────────────────

struct Product {
    /// Table prefix → business area.
    areas: &'static [(&'static str, &'static str)],
    /// `DOCSTATUS` codes along the main path, then the ways out of it.
    main_path: &'static [&'static str],
    exits: &'static [&'static str],
    /// A yes/no column that splits a document's rows: (column, what `Y` makes it, what `N` makes it).
    splits: &'static [(&'static str, &'static str, &'static str)],
    /// Known document flows (§4.2.2): name, which rows, the tables in order.
    processes: &'static [(&'static str, &'static str, &'static [&'static str])],
}

const IDEMPIERE: Product = Product {
    areas: &[
        ("A", "Fixed assets"),
        ("AD", "Application dictionary"),
        ("B", "Bidding"),
        ("C", "Partners, orders, invoices and payments"),
        ("CM", "Web content"),
        ("DD", "Distribution"),
        ("FACT", "Accounting facts"),
        ("GL", "General ledger"),
        ("HR", "Human resources and payroll"),
        ("I", "Import staging"),
        ("K", "Knowledge base"),
        ("M", "Materials and inventory"),
        ("PA", "Performance analysis"),
        ("PP", "Manufacturing"),
        ("QM", "Quality management"),
        ("R", "Requests"),
        ("RV", "Report views"),
        ("S", "Service and resources"),
        ("T", "Temporary report data"),
        ("U", "Web user interface"),
        ("W", "Web store"),
    ],
    main_path: &["DR", "IP", "CO", "CL"],
    exits: &["VO", "RE"],
    splits: &[("ISSOTRX", "sales", "purchase")],
    processes: &[
        (
            "Order to cash",
            "It follows the sales side (`ISSOTRX = Y`).",
            &[
                "C_ORDER",
                "M_INOUT",
                "C_INVOICE",
                "C_PAYMENT",
                "C_ALLOCATIONHDR",
                "FACT_ACCT",
            ],
        ),
        (
            "Procure to pay",
            "It follows the purchase side (`ISSOTRX = N`).",
            &[
                "M_REQUISITION",
                "C_ORDER",
                "M_INOUT",
                "C_INVOICE",
                "C_PAYMENT",
                "C_ALLOCATIONHDR",
                "FACT_ACCT",
            ],
        ),
        (
            "Inventory",
            "It covers stock counts, moves and production.",
            &["M_INVENTORY", "M_MOVEMENT", "M_PRODUCTION", "M_TRANSACTION"],
        ),
        (
            "Record to report",
            "It covers journals posted to the general ledger.",
            &["GL_JOURNALBATCH", "GL_JOURNAL", "FACT_ACCT"],
        ),
    ],
};

/// The product the ledger describes, when EKOS knows it: iDempiere's generated model classes.
fn product(m: &Model) -> Option<&'static Product> {
    m.model_tables
        .values()
        .any(|mt| prop(mt, "model_class").is_some_and(|c| c.starts_with("org.compiere.model.")))
        .then_some(&IDEMPIERE)
}

/// `FILM_ACTOR` → `Film actor`.
fn words_of(name: &str) -> String {
    let lower = name
        .rsplit('.')
        .next()
        .unwrap_or(name)
        .replace('_', " ")
        .to_lowercase();
    let mut c = lower.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn area_name(p: Option<&Product>, area: &str) -> String {
    p.and_then(|p| p.areas.iter().find(|(k, _)| *k == area))
        .map(|(_, n)| (*n).to_string())
        .unwrap_or_else(|| {
            if area == "OTHER" {
                "Other tables".into()
            } else {
                words_of(area)
            }
        })
}

fn slug(s: &str) -> String {
    super::slug(s)
}

// ── facts about one table ──────────────────────────────────────────────────────────────────────

struct Col<'a> {
    name: String,
    business: Option<String>,
    description: Option<String>,
    data_type: String,
    not_null: bool,
    boolean: bool,
    mandatory_in_code: bool,
    /// (code, label).
    codes: Vec<(String, Option<String>)>,
    references: Option<String>,
    #[allow(dead_code)]
    raw: &'a Value,
}

struct TableFacts<'a> {
    name: String,
    obj: &'a KirObject,
    model: Option<&'a KirObject>,
    cols: Vec<Col<'a>>,
    pk: Vec<String>,
}

fn table_facts<'a>(m: &'a Model<'a>, name: &str) -> Option<TableFacts<'a>> {
    let t = *m.tables.get(name)?;
    let mt = m.model_tables.get(name).copied();
    let model_cols = mt
        .and_then(|mt| mt.properties.get("columns"))
        .and_then(Value::as_object);
    let codes = super::passport::coded_values(m, name, t);
    let mut declared: BTreeMap<String, String> = BTreeMap::new();
    for (from, to, f) in edges(m) {
        if from == name {
            for c in super::fk_columns(f) {
                declared.entry(c).or_insert_with(|| to.clone());
            }
        }
    }
    let cols = t
        .properties
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let cname = c
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mc = model_cols.and_then(|mc| {
                mc.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&cname))
                    .map(|(_, v)| v)
            });
            let text = |v: Option<&Value>, k: &str| -> Option<String> {
                let s = v?.get(k)?.as_str()?;
                mt.and_then(|mt| m.text(mt, Some(s)))
            };
            let upper = cname.to_ascii_uppercase();
            Col {
                business: text(mc, "business_name"),
                description: c
                    .get("description")
                    .and_then(Value::as_str)
                    .and_then(|d| m.text(t, Some(d)))
                    .or_else(|| text(mc, "description")),
                data_type: c
                    .get("data_type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                not_null: c.get("not_null").and_then(Value::as_bool) == Some(true),
                boolean: mc.and_then(|v| v.get("boolean")).and_then(Value::as_bool) == Some(true)
                    || c.get("data_type").and_then(Value::as_str) == Some("boolean"),
                mandatory_in_code: mc.and_then(|v| v.get("mandatory")).and_then(Value::as_bool)
                    == Some(true),
                codes: codes
                    .get(&cname.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default(),
                references: declared.get(&upper).cloned().or_else(|| {
                    mc.and_then(|v| v.get("references"))
                        .and_then(Value::as_str)
                        .map(table_key)
                }),
                raw: c,
                name: cname,
            }
        })
        .collect();
    let mut pk: Vec<String> = strings(t, "primary_key");
    if pk.is_empty() {
        pk = t
            .properties
            .get("columns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|c| c.get("primary_key").and_then(Value::as_bool) == Some(true))
            .filter_map(|c| c.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
    }
    Some(TableFacts {
        name: name.to_string(),
        obj: t,
        model: mt,
        cols,
        pk,
    })
}

/// The table's own name, as the source spells it (`rental`, `C_ORDER`), without its schema.
fn shown(f: &TableFacts) -> String {
    let n = f.obj.name.rsplit('.').next().unwrap_or(&f.obj.name);
    n.trim_matches('"').to_string()
}

/// The business name of a table: its key column's (`C_Order_ID` → "Order"), else its name in words.
fn business_name(m: &Model, f: &TableFacts) -> String {
    let key = format!("{}_ID", f.name);
    f.cols
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(&key))
        .and_then(|c| c.business.clone())
        // A "business name" that is the column's own name says nothing.
        .filter(|b| b.contains(' ') || !b.contains('_'))
        .unwrap_or_else(|| without_module(product(m), &f.name))
}

/// A business name the application dictionary gives its key column (`C_BPartner_ID` →
/// "Business Partner"), when it says more than the column's own name.
fn dictionary_name(m: &Model, t: &str) -> Option<String> {
    let key = format!("{t}_ID");
    let mt = *m.model_tables.get(t)?;
    let cols = mt.properties.get("columns")?.as_object()?;
    let (_, col) = cols.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key))?;
    let b = m.text(mt, Some(col.get("business_name")?.as_str()?))?;
    (b.contains(' ') || !b.contains('_')).then_some(b)
}

/// Any table's name for a heading or a list: `c_bpartner` → "Business Partner", `film_actor` →
/// "Film actor".
fn table_words(m: &Model, t: &str) -> String {
    dictionary_name(m, t).unwrap_or_else(|| without_module(product(m), t))
}

/// A table name in words without the product's module prefix when two words or more remain
/// (`A_Asset_Transfer` → "Asset transfer"; `GL_Journal` keeps its "GL").
fn without_module(p: Option<&Product>, t: &str) -> String {
    let bare = t.rsplit('.').next().unwrap_or(t);
    let module = bare.split_once('_').filter(|(prefix, _)| {
        p.is_some_and(|p| p.areas.iter().any(|(k, _)| k.eq_ignore_ascii_case(prefix)))
    });
    match module {
        Some((_, rest)) if rest.contains('_') => words_of(rest),
        // A kept prefix is an abbreviation: "GL journal".
        Some((prefix, rest)) => format!(
            "{} {}",
            prefix.to_ascii_uppercase(),
            words_of(rest).to_lowercase()
        ),
        None => words_of(bare),
    }
}

/// Any table's name inside a sentence: "business partner", "RMA line".
fn table_noun(m: &Model, t: &str) -> String {
    in_sentence(&table_words(m, t))
}

/// A name as it reads inside a sentence: a capitalised word is lowered ("Asset Disposed" → "asset
/// disposed"); an acronym or a mixed-case word keeps its spelling ("RMA", "BPartner").
fn in_sentence(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) if f.is_uppercase() && c.clone().all(|x| !x.is_uppercase()) => {
                    f.to_lowercase().collect::<String>() + c.as_str()
                }
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The indefinite article for a noun inside a sentence: "an asset", "a business partner".
fn a(word: &str) -> &'static str {
    let plain = word.trim_start_matches('[');
    let first = plain.split([' ', ']']).next().unwrap_or(plain);
    // An acronym is read letter by letter: "an RMA", "an MRP run".
    let acronym = first.len() > 1 && first.chars().all(char::is_uppercase);
    if acronym && first.starts_with(['A', 'E', 'F', 'H', 'I', 'L', 'M', 'N', 'O', 'R', 'S', 'X']) {
        "an"
    } else if acronym {
        "a"
    } else if plain.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) {
        "an"
    } else {
        "a"
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) if !s.chars().nth(1).is_some_and(char::is_uppercase) => {
            f.to_lowercase().collect::<String>() + c.as_str()
        }
        _ => s.to_string(),
    }
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn names_list(items: &[String]) -> String {
    let mut s = items[..items.len().min(NAMES)].join(", ");
    if items.len() > NAMES {
        s.push_str(&format!(" and {} more", items.len() - NAMES));
    }
    s
}

// ── ranking (§4.1) ─────────────────────────────────────────────────────────────────────────────

/// A class the ranking scores: `business`, or not reviewed yet. Configuration, translation, log
/// and transient tables (and any other class the review gives) score 0.
fn ranked(class: &str) -> bool {
    matches!(class, "business" | "unclassified")
}

/// The class a table's scope review gives it; only `business` tables are ranked.
fn class_of(m: &Model, t: &str) -> String {
    m.scope(t).class
}

/// A partition's parent: the longest partitioned table whose name begins the partition's
/// (`PAYMENT_P2022_01` → `PAYMENT`). The catalog marks both kinds but does not name the parent.
fn parent_of(m: &Model, t: &str) -> Option<String> {
    if !is_partition(m, t) {
        return None;
    }
    m.tables
        .iter()
        .filter(|(k, o)| {
            o.properties.get("partitioned").and_then(Value::as_bool) == Some(true)
                && t.starts_with(&format!("{k}_"))
        })
        .map(|(k, _)| k.clone())
        .max_by_key(String::len)
}

/// The references between tables, a partition's lifted to its parent: (from, to, the reference).
fn edges<'a>(m: &'a Model<'a>) -> Vec<(String, String, &'a super::Fk<'a>)> {
    let lift = |t: &str| parent_of(m, t).unwrap_or_else(|| t.to_string());
    let mut seen = BTreeSet::new();
    m.fks
        .iter()
        .map(|f| (lift(&f.from), lift(&f.to), f))
        .filter(|(a, b, f)| a != b && seen.insert((a.clone(), b.clone(), super::fk_columns(f))))
        .collect()
}

fn is_partition(m: &Model, t: &str) -> bool {
    m.tables
        .get(t)
        .and_then(|o| o.properties.get("partition"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Is `t` the header of a line table (`<T>LINE` / `<T>_LINE` with a key to it)?
fn is_header(m: &Model, t: &str) -> bool {
    m.fks
        .iter()
        .any(|f| f.to == t && (f.from == format!("{t}LINE") || f.from == format!("{t}_LINE")))
}

pub(super) fn rank(m: &Model, r: &ReaderInput) -> Vec<Rank> {
    let mut indegree: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (from, to, _) in edges(m) {
        indegree.entry(to).or_default().insert(from);
    }
    let core: BTreeSet<String> = r
        .core
        .iter()
        .map(|c| table_key(c.rsplit('.').next().unwrap_or(c)))
        .collect();
    let mut out: Vec<Rank> = m
        .tables
        .keys()
        .filter(|t| m.in_scope(t))
        .map(|t| {
            let class = class_of(m, t);
            let mut score = 0.0;
            let mut reasons = Vec::new();
            let marts: Vec<String> = r
                .marts
                .iter()
                .filter(|x| x.reads.contains(t))
                .map(|x| x.name.clone())
                .collect();
            if !marts.is_empty() {
                score += 5.0;
                reasons.push(format!("read by the mart(s) {}", marts.join(", ")));
            }
            if m.model_tables
                .get(t)
                .is_some_and(|mt| mt.properties.contains_key("document_lifecycle"))
            {
                score += 4.0;
                reasons.push("a document with a lifecycle".into());
            }
            if is_header(m, t) {
                score += 2.0;
                reasons.push("the header of line records".into());
            }
            let refs = indegree.get(t).map_or(0, BTreeSet::len);
            if refs > 0 {
                // 1 → 1, 3 → 2, 7 or more → 3.
                score += (refs as f64 + 1.0).log2().min(3.0);
                reasons.push(format!("{refs} table(s) point to it"));
            }
            if let Some(rows) = m.tables[t]
                .properties
                .get("profile")
                .and_then(|p| p.get("row_count"))
                .and_then(Value::as_u64)
                .filter(|r| *r > 0)
            {
                score += ((rows as f64).log10() / 6.0).min(1.0);
                reasons.push(format!("{rows} row(s) when profiled"));
            }
            if !ranked(&class) {
                reasons.insert(0, format!("class {class}: not ranked"));
                score = 0.0;
            } else if is_partition(m, t) {
                reasons.insert(0, "a partition: its rows are its parent table's".into());
                score = 0.0;
            }
            Rank {
                table: t.clone(),
                score: (score * 100.0).round() / 100.0,
                tier: 3,
                class,
                reasons,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.table.cmp(&b.table))
    });
    let size = if r.core_size == 0 {
        CORE_SIZE
    } else {
        r.core_size
    };
    let mut tier1 = 0;
    for x in &mut out {
        if core.contains(&x.table) {
            x.tier = 1;
            x.reasons.insert(0, "named core in [docs.reader]".into());
        }
    }
    let named = out.iter().filter(|x| x.tier == 1).count();
    for x in &mut out {
        if x.tier == 1 {
            continue;
        }
        if is_partition(m, &x.table) {
            continue;
        }
        if ranked(&x.class) && x.score > 0.0 && tier1 + named < size {
            x.tier = 1;
            tier1 += 1;
        } else if ranked(&x.class) {
            x.tier = 2;
        }
    }
    out
}

// ── pages ──────────────────────────────────────────────────────────────────────────────────────

/// Facts a page's prose used, block by block (§4.4 level 1).
#[derive(Default, Serialize)]
struct Facts {
    page: String,
    blocks: Vec<FactBlock>,
}

#[derive(Serialize)]
struct FactBlock {
    block: String,
    facts: Vec<String>,
}

impl Facts {
    fn new(page: &str) -> Self {
        Self {
            page: page.to_string(),
            blocks: Vec::new(),
        }
    }
    fn add(&mut self, block: &str, facts: impl IntoIterator<Item = String>) {
        let mut f: Vec<String> = facts.into_iter().collect();
        f.sort();
        f.dedup();
        self.blocks.push(FactBlock {
            block: block.into(),
            facts: f,
        });
    }
    fn page(&self) -> EstatePage {
        EstatePage {
            path: format!("{}.facts.json", self.page.trim_end_matches(".md")),
            title: String::new(),
            body: serde_json::to_string_pretty(self).unwrap_or_default() + "\n",
        }
    }
}

fn tid(f: &TableFacts) -> String {
    format!("table:{}", f.obj.id)
}

fn cid(f: &TableFacts, c: &str) -> String {
    format!("column:{}.{c}", f.name)
}

fn entity_path(t: &str) -> String {
    format!("guide/entities/{}.md", slug(t))
}

fn other_link(r: &ReaderInput, text: &str, path: &str) -> String {
    format!("[{text}](@{}/{path})", r.generator)
}

/// What a column is called for a reader: its business name, the column in parentheses.
fn field(c: &Col) -> String {
    match &c.business {
        Some(b) => format!("{b} ({})", code(&c.name)),
        None => code(&c.name),
    }
}

fn labelled(codes: &[(String, Option<String>)], max: usize) -> String {
    // No value labelled (a database enum type): the values alone, without a note on each.
    if codes.iter().all(|(_, l)| l.is_none()) {
        let mut s: Vec<String> = codes.iter().take(max).map(|(v, _)| code(v)).collect();
        if codes.len() > max {
            s.push(format!("and {} more", codes.len() - max));
        }
        return format!("one of {}", s.join(", "));
    }
    let mut s: Vec<String> = codes
        .iter()
        .take(max)
        .map(|(v, l)| match l {
            Some(l) => format!("{} {}", code(v), cell(l)),
            None => format!("{} (label unknown)", code(v)),
        })
        .collect();
    if codes.len() > max {
        s.push(format!("and {} more", codes.len() - max));
    }
    s.join(", ")
}

/// A test over a column, for grouping the key fields.
type ColTest<'a> = dyn Fn(&Col) -> bool + 'a;

const AUDIT: &[&str] = &[
    "AD_CLIENT_ID",
    "AD_ORG_ID",
    "ISACTIVE",
    "CREATED",
    "CREATEDBY",
    "UPDATED",
    "UPDATEDBY",
    "LAST_UPDATE",
];

fn is_money(c: &Col) -> bool {
    let n = c.name.to_ascii_lowercase();
    let b = c.business.clone().unwrap_or_default().to_ascii_lowercase();
    let numeric = ["numeric", "number", "decimal", "money", "double", "float"]
        .iter()
        .any(|t| c.data_type.to_ascii_lowercase().starts_with(t));
    numeric
        && ["amt", "amount", "total", "price", "cost", "revenue", "rate"]
            .iter()
            .any(|w| n.contains(w) || b.contains(w))
}

fn is_date(c: &Col) -> bool {
    let t = c.data_type.to_ascii_lowercase();
    (t.starts_with("date") || t.starts_with("timestamp"))
        && !AUDIT.contains(&c.name.to_ascii_uppercase().as_str())
}

/// What every section of an entity page reads.
struct Ctx<'a> {
    m: &'a Model<'a>,
    r: &'a ReaderInput,
    p: Option<&'a Product>,
    f: &'a TableFacts<'a>,
    ranks: &'a BTreeMap<&'a str, &'a Rank>,
    path: String,
    bn: String,
    one: String,
}

/// A section's text and the facts it used.
type Section = (String, Vec<String>);

fn fact(source: String, text: String) -> narrate::Fact {
    narrate::Fact {
        id: String::new(),
        source,
        text,
    }
}

/// 1. What it is: the grain and the column that splits the rows; the narration bundle.
fn what_it_is(c: &Ctx) -> (Section, narrate::Bundle) {
    let (f, one, bn) = (c.f, &c.one, &c.bn);
    let mut level1 = match f.pk.as_slice() {
        [] => "The table declares no key: one row cannot be told from a copy of it.".to_string(),
        [k] => format!("One row is one {one}, identified by {}.", code(k)),
        ks => format!(
            "One row per combination of {}.",
            ks.iter().map(|k| code(k)).collect::<Vec<_>>().join(", ")
        ),
    };
    let mut what = vec![tid(f)];
    what.extend(f.pk.iter().map(|k| cid(f, k)));
    let key = if f.pk.is_empty() {
        "none declared".to_string()
    } else {
        f.pk.join(", ")
    };
    let mut bundle_facts = vec![fact(
        tid(f),
        format!(
            "Table {} is the {bn} table; one row is one {one}; key {key}.",
            shown(f)
        ),
    )];
    if let Some(d) = c.m.text(f.obj, prop(f.obj, "description")) {
        bundle_facts.push(fact(
            tid(f),
            format!("The database describes {}: {d}", shown(f)),
        ));
    }
    for (col, y, n) in c.p.map_or(&[][..], |p| p.splits) {
        let Some(x) = f.cols.iter().find(|x| x.name.eq_ignore_ascii_case(col)) else {
            continue;
        };
        level1.push_str(&format!(
            " {} splits the records: `Y` is {} {y} {one}, `N` {} {n} {one} — filter on it to count one side only.",
            field(x),
            a(y),
            a(n)
        ));
        what.push(cid(f, &x.name));
        bundle_facts.push(fact(
            cid(f, &x.name),
            format!(
                "Column {} ({}) is Y for {} {y} {one} and N for {} {n} {one}.",
                x.name,
                x.business.clone().unwrap_or_default(),
                a(y),
                a(n)
            ),
        ));
    }
    let parents: BTreeSet<String> = f
        .cols
        .iter()
        .filter(|x| x.not_null)
        .filter_map(|x| x.references.clone())
        .collect();
    if !parents.is_empty() {
        let names: Vec<String> = parents
            .iter()
            .map(|t| table_noun(c.m, t))
            .map(|n| format!("{} {n}", a(&n)))
            .collect();
        bundle_facts.push(fact(
            tid(f),
            format!("Each {one} must refer to {}.", and_list(&names)),
        ));
    }
    for x in c.r.marts.iter().filter(|x| x.reads.contains(&f.name)) {
        let first = x.description.lines().next().unwrap_or("");
        bundle_facts.push(fact(
            format!("mart:{}", x.name),
            format!("The mart {} reads it: {first}", x.name),
        ));
    }
    for (i, fc) in bundle_facts.iter_mut().enumerate() {
        fc.id = format!("F{}", i + 1);
    }
    let bundle = narrate::Bundle {
        key: format!("{}#what-it-is", c.path),
        subject: format!("{bn} ({})", shown(f)),
        facts: bundle_facts,
        fallback: level1,
    };
    let text = format!(
        "\n\n## What it is\n\n{}\n",
        narrate::template_block(&bundle)
    );
    ((text, what), bundle)
}

/// A status code with its label: `Completed (`CO`)`.
fn status_label(status: &Col, v: &str) -> Option<String> {
    status
        .codes
        .iter()
        .find(|(c, _)| c == v)
        .map(|(c, l)| match l {
            Some(l) => format!("{} ({})", cell(l), code(c)),
            None => format!("{} (label unknown)", code(c)),
        })
}

fn article(word: &str) -> &'static str {
    if a(word) == "an" { "An" } else { "A" }
}

/// 2. Lifecycle: the statuses in their order, with labels.
fn lifecycle(c: &Ctx) -> Option<Section> {
    let status =
        c.f.cols
            .iter()
            .find(|x| x.name.eq_ignore_ascii_case("DOCSTATUS") && !x.codes.is_empty())?;
    let mut b = String::from("\n## Lifecycle\n\n");
    let path = |pick: fn(&Product) -> &'static [&'static str]| -> Vec<String> {
        c.p.map_or(&[][..], pick)
            .iter()
            .filter_map(|v| status_label(status, v))
            .collect()
    };
    let main = path(|p| p.main_path);
    let exits = path(|p| p.exits);
    if !main.is_empty() {
        b.push_str(&format!(
            "{} {} moves {}.",
            article(&c.one),
            c.one,
            main.join(" → ")
        ));
        if !exits.is_empty() {
            b.push_str(&format!(" It leaves that path as {}.", exits.join(" or ")));
        }
        b.push_str("\n\n");
    }
    let named: BTreeSet<&str> =
        c.p.map(|p| p.main_path.iter().chain(p.exits).copied().collect())
            .unwrap_or_default();
    let rows: Vec<Vec<String>> = status
        .codes
        .iter()
        .map(|(v, l)| {
            let role = if named.contains(v.as_str()) {
                "main path or exit"
            } else {
                ""
            };
            vec![
                code(v),
                l.as_deref().map_or_else(|| "label unknown".into(), cell),
                role.to_string(),
            ]
        })
        .collect();
    b.push_str(&format!("Every status of {}:\n\n", field(status)));
    b.push_str(&super::table(&["status", "meaning", "role"], &rows));
    let marts = reading_marts(c);
    if !marts.is_empty() {
        b.push_str(&format!(
            "\nThe marts that read it ({}) state in their definitions which statuses they count.\n",
            marts.join(", ")
        ));
    }
    Some((b, vec![cid(c.f, &status.name)]))
}

fn reading_marts(c: &Ctx) -> Vec<String> {
    c.r.marts
        .iter()
        .filter(|x| x.reads.contains(&c.f.name))
        .map(|x| other_link(c.r, &x.name, &x.page))
        .collect()
}

/// What a key field means: its labelled values, the table it points to, or its description.
fn meaning(m: &Model, x: &Col) -> String {
    if !x.codes.is_empty() {
        labelled(&x.codes, 4)
    } else if let Some(t) = &x.references {
        format!("→ {}", table_words(m, t))
    } else {
        x.description
            .as_deref()
            .map(|d| cell(d.split(". ").next().unwrap_or(d)))
            .unwrap_or_default()
    }
}

fn audit(x: &Col) -> bool {
    AUDIT.contains(&x.name.to_ascii_uppercase().as_str())
}

/// 3. Key fields, grouped; yes/no flags counted in a sentence (R5).
fn key_fields(c: &Ctx) -> Section {
    let f = c.f;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut key_facts = Vec::new();
    let identity = |x: &Col| {
        f.pk.iter().any(|k| k.eq_ignore_ascii_case(&x.name))
            || ["DOCUMENTNO", "VALUE", "NAME"].contains(&x.name.to_ascii_uppercase().as_str())
    };
    let groups: [(&str, &ColTest); 5] = [
        ("identity", &identity),
        ("refers to", &|x: &Col| x.references.is_some()),
        ("money", &is_money),
        ("dates", &is_date),
        ("codes", &|x: &Col| !x.codes.is_empty() && !x.boolean),
    ];
    for (group, test) in groups {
        let picked: Vec<&Col> = f
            .cols
            .iter()
            .filter(|x| !used.contains(x.name.as_str()) && !audit(x) && test(x))
            .take(4)
            .collect();
        for x in picked {
            if rows.len() >= 14 {
                break;
            }
            rows.push(vec![
                group.to_string(),
                x.business.as_deref().map(cell).unwrap_or_default(),
                code(&x.name),
                meaning(c.m, x),
            ]);
            key_facts.push(cid(f, &x.name));
            used.insert(x.name.as_str());
        }
    }
    let flags: Vec<&Col> = f
        .cols
        .iter()
        .filter(|x| x.boolean && !used.contains(x.name.as_str()) && !audit(x))
        .collect();
    let mut b = format!(
        "\n## Key fields\n\nThe fields a reader needs first, {} of {} columns; every column is on the [reference page](@estate/{}).\n\n",
        rows.len(),
        f.cols.len(),
        c.m.table_path(&f.name)
    );
    b.push_str(&super::table(
        &["group", "field", "column", "meaning"],
        &rows,
    ));
    if !flags.is_empty() {
        let names: Vec<String> = flags.iter().map(|x| field(x)).collect();
        b.push_str(&format!(
            "\n{} yes/no flags (`Y`/`N`, booleans in silver): {}.\n",
            flags.len(),
            names_list(&names)
        ));
        key_facts.extend(flags.iter().map(|x| cid(f, &x.name)));
    }
    (b, key_facts)
}

/// A table named in a sentence: linked when it has an entity page.
fn entity_ref(c: &Ctx, t: &str) -> String {
    let words = table_noun(c.m, t);
    match c.ranks.get(t).filter(|r| r.tier == 1) {
        Some(_) => format!("[{words}](@estate/{})", entity_path(t)),
        None => words,
    }
}

/// The sentences about the tables a row refers to.
fn parent_sentences(c: &Ctx, facts: &mut Vec<String>) -> Vec<String> {
    let (f, one) = (c.f, &c.one);
    let mut parents: BTreeMap<&str, Vec<&Col>> = BTreeMap::new();
    for x in &f.cols {
        if let Some(t) = x.references.as_deref().filter(|t| *t != f.name) {
            parents.entry(t).or_default().push(x);
        }
    }
    let mut order: Vec<(&str, &Vec<&Col>)> = parents.iter().map(|(k, v)| (*k, v)).collect();
    order.sort_by_key(|(t, cols)| {
        (
            c.ranks.get(t).map_or(9, |r| r.tier),
            !cols.iter().any(|x| x.not_null),
            *t,
        )
    });
    let mut out = Vec::new();
    for (t, cols) in order.iter().take(5) {
        let target = entity_ref(c, t);
        let via: Vec<String> = cols.iter().map(|x| code(&x.name)).collect();
        out.push(if cols.len() > 1 {
            format!(
                "Each {one} refers to {} {target} in {} roles ({}).",
                a(&target),
                cols.len(),
                names_list(&via)
            )
        } else if cols.iter().any(|x| x.not_null) {
            format!("Each {one} belongs to one {target} ({}).", via[0])
        } else {
            format!(
                "{} {one} may refer to {} {target} ({}).",
                article(one),
                a(&target),
                via[0]
            )
        });
        facts.extend(cols.iter().map(|x| cid(f, &x.name)));
    }
    if order.len() > 5 {
        out.push(format!("It refers to {} more tables.", order.len() - 5));
    }
    out
}

/// 4. Relationships, in sentences.
fn relationships(c: &Ctx) -> Option<Section> {
    let (m, f, one) = (c.m, c.f, &c.one);
    let mut rel_facts = vec![tid(f)];
    let mut sentences = parent_sentences(c, &mut rel_facts);
    let all = edges(m);
    let children: BTreeSet<&str> = all
        .iter()
        .filter(|(from, to, _)| *to == f.name && *from != f.name && !is_partition(m, from))
        .map(|(from, _, _)| from.as_str())
        .collect();
    let is_line = |t: &str| t == format!("{}LINE", f.name) || t == format!("{}_LINE", f.name);
    for l in children.iter().filter(|t| is_line(t)) {
        sentences.push(format!(
            "{} {one} has many lines ({}).",
            article(one),
            code(l)
        ));
    }
    let mut others: Vec<&str> = children.iter().copied().filter(|t| !is_line(t)).collect();
    others.sort_by_key(|t| (c.ranks.get(t).map_or(9, |r| r.tier), *t));
    if !others.is_empty() {
        let names: Vec<String> = others.iter().map(|t| table_noun(m, t)).collect();
        sentences.push(format!(
            "{} table(s) point to it, among them {}.",
            others.len(),
            names_list(&names)
        ));
    }
    rel_facts.extend(
        m.fks
            .iter()
            .filter(|x| x.to == f.name || x.from == f.name)
            .map(|x| format!("fk:{}", x.rel.id)),
    );
    (!sentences.is_empty()).then(|| {
        (
            format!("\n## Relationships\n\n{}\n", sentences.join(" ")),
            rel_facts,
        )
    })
}

/// 5. In the lakehouse.
fn in_lakehouse(c: &Ctx) -> Section {
    let Some(l) = c.r.loaded.get(&c.f.name) else {
        return (
            "\n## In the lakehouse\n\nNot loaded into the lakehouse: see [what is not in the lakehouse](@estate/scope.md#not-in-the-lakehouse).\n".into(),
            Vec::new(),
        );
    };
    let mode = l
        .load_mode
        .as_deref()
        .map(|m| format!(" ({m} load)"))
        .unwrap_or_default();
    let mut s = format!("Loaded into bronze as {}{mode}", code(&l.bronze));
    if let (Some(model), Some(page)) = (&l.silver, &l.silver_page) {
        s.push_str(&format!(
            ", conformed in silver as {}",
            other_link(c.r, model, page)
        ));
    }
    if let Some(spec) = &l.spec {
        s.push_str(&format!(" ({})", other_link(c.r, "how it is built", spec)));
    }
    s.push('.');
    let marts = reading_marts(c);
    if marts.is_empty() {
        s.push_str(" No gold mart reads it yet.");
    } else {
        s.push_str(&format!(" Read by the mart(s) {}.", marts.join(", ")));
    }
    (
        format!("\n## In the lakehouse\n\n{s}\n"),
        vec![format!("load:{}", c.f.name)],
    )
}

/// A column named like personal data, said for the reader.
fn personal(x: &Col) -> Option<String> {
    let p = ekos_common::pii::classify_name(&x.name)?;
    let class = serde_json::to_value(p.class)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_default();
    Some(if x.boolean {
        format!(
            "{} is named like personal data ({class}) but is a yes/no flag",
            code(&x.name)
        )
    } else {
        format!("{} may hold personal data ({class})", code(&x.name))
    })
}

/// Watch out (section 6): personal data, application-required columns the database allows
/// empty, conflicts.
fn watch_out(c: &Ctx) -> Section {
    let (m, f) = (c.m, c.f);
    let mut watch = Vec::new();
    let mut facts = Vec::new();
    let named: Vec<String> = f
        .cols
        .iter()
        .filter_map(|x| {
            let s = personal(x)?;
            facts.push(cid(f, &x.name));
            Some(s)
        })
        .collect();
    watch.push(if named.is_empty() {
        "No column is named like personal data.".to_string()
    } else {
        format!(
            "Columns that may hold personal data: {}. Masking is decided per column in the lakehouse settings.",
            named.join("; ")
        )
    });
    let loose: Vec<String> = f
        .cols
        .iter()
        .filter(|x| x.mandatory_in_code && !x.not_null)
        .map(|x| code(&x.name))
        .collect();
    if !loose.is_empty() {
        watch.push(format!(
            "The application requires {} but the database allows NULL there: rows written outside the application may lack them.",
            names_list(&loose)
        ));
    }
    if let Some(cs) = m.conflicts.get(&f.name) {
        let first: Vec<String> = cs
            .iter()
            .take(3)
            .filter_map(|x| prop(x, "explanation").map(cell))
            .collect();
        let example = if first.is_empty() {
            String::new()
        } else {
            format!(", for example: {}", first.join("; "))
        };
        watch.push(format!(
            "{} open conflict(s) between sources about this table{example}.",
            cs.len()
        ));
        facts.extend(cs.iter().map(|x| format!("conflict:{}", x.id)));
    }
    (format!("\n## Watch out\n\n{}\n", watch.join("\n\n")), facts)
}

/// 7. For engineers (collapsed).
fn for_engineers(c: &Ctx) -> String {
    let (m, f) = (c.m, c.f);
    let model = f
        .model
        .and_then(|mt| prop(mt, "model_class"))
        .map(|x| format!("; application model {}", code(x)))
        .unwrap_or_default();
    format!(
        "\n<details><summary>For engineers</summary>\n\nPhysical name {}; {} column(s), {} declared reference(s){model}. Every column, key, code and check: the [reference page](@estate/{}). The machine-readable copy is the twin's dataset for this table under `_model/datasets/`.\n\n</details>\n",
        code(&shown(f)),
        f.cols.len(),
        m.fks.iter().filter(|x| x.from == f.name).count(),
        m.table_path(&f.name)
    )
}

/// The entity page (§4.2.1), level 1.
fn entity_page(
    m: &Model,
    r: &ReaderInput,
    p: Option<&Product>,
    f: &TableFacts,
    ranks: &BTreeMap<&str, &Rank>,
    bundles: &mut Vec<narrate::Bundle>,
) -> (EstatePage, Facts) {
    let bn = business_name(m, f);
    let c = Ctx {
        m,
        r,
        p,
        f,
        ranks,
        path: entity_path(&f.name),
        one: in_sentence(&bn),
        bn,
    };
    let mut facts = Facts::new(&c.path);
    let mut b = format!(
        "{} ({}) is a core entity of this data: this page says what one row is, how it changes, which fields matter and where it goes in the lakehouse.",
        c.bn,
        code(&shown(f))
    );
    if let Some(d) = m.text(f.obj, prop(f.obj, "description")) {
        b.push_str(&format!(" The database describes it as: {}", cell(&d)));
    }
    let ((what, what_facts), bundle) = what_it_is(&c);
    b.push_str(&what);
    facts.add("what-it-is", what_facts);
    bundles.push(bundle);
    for (name, section) in [
        ("lifecycle", lifecycle(&c)),
        ("key-fields", Some(key_fields(&c))),
        ("relationships", relationships(&c)),
        ("lakehouse", Some(in_lakehouse(&c))),
        ("watch-out", Some(watch_out(&c))),
    ] {
        if let Some((text, used)) = section {
            b.push_str(&text);
            if !used.is_empty() {
                facts.add(name, used);
            }
        }
    }
    b.push_str(&for_engineers(&c));
    b.push_str("\n## Notes\n\n");
    b.push_str(&super::manual(
        &format!("guide.entity.{}.notes", slug(&f.name)),
        "_Who owns this data, and the quirks a newcomer should know._",
    ));
    let title = format!("{} ({})", c.bn, shown(f));
    (page(c.path.clone(), &title, 10, b), facts)
}

fn area_page(
    m: &Model,
    p: Option<&Product>,
    area: &str,
    core: &[&TableFacts],
    tier2: usize,
) -> (EstatePage, Facts) {
    let name = area_name(p, area);
    let path = format!("guide/areas/{}.md", slug(area));
    let mut facts = Facts::new(&path);
    let mut b = format!(
        "The {} area groups {} core entit{} described in this guide; {} other business table(s) of the area are in the reference.\n\n",
        lower_first(&name),
        core.len(),
        if core.len() == 1 { "y" } else { "ies" },
        tier2
    );
    b.push_str("## Core entities\n\n");
    for f in core {
        b.push_str(&format!(
            "- [{}](@estate/{}) — {} column(s)\n",
            business_name(m, f),
            entity_path(&f.name),
            f.cols.len()
        ));
    }
    facts.add("core", core.iter().map(|f| tid(f)));
    // A diagram of the core entities and the references between them, at most 9.
    let drawn: Vec<&&TableFacts> = core.iter().take(9).collect();
    let names: BTreeSet<&str> = drawn.iter().map(|f| f.name.as_str()).collect();
    let edges: BTreeSet<(&str, &str)> = m
        .fks
        .iter()
        .filter(|x| {
            x.from != x.to && names.contains(x.from.as_str()) && names.contains(x.to.as_str())
        })
        .map(|x| (x.to.as_str(), x.from.as_str()))
        .collect();
    if drawn.len() > 1 {
        b.push_str("\n```mermaid\nflowchart LR\n");
        for f in &drawn {
            b.push_str(&format!(
                "  {}[\"{}\"]\n",
                super::m_id(&f.name),
                business_name(m, f).replace('"', "'")
            ));
        }
        for (a, c) in &edges {
            b.push_str(&format!("  {} --> {}\n", super::m_id(a), super::m_id(c)));
        }
        b.push_str("```\n\nAn arrow points from a record to the records that refer to it.\n");
    }
    b.push_str(&format!(
        "\n## Other tables (tier 2 and 3)\n\nThe area's every table, with its columns and keys: [{}](@estate/{}).\n",
        name,
        super::Model::area_path(area)
    ));
    (page(path, &name, 5, b), facts)
}

fn questions_page(
    m: &Model,
    r: &ReaderInput,
    ranks: &BTreeMap<&str, &Rank>,
) -> (EstatePage, Facts) {
    let path = "guide/questions.md".to_string();
    let mut facts = Facts::new(&path);
    let mut b = format!(
        "The business questions the {} gold mart(s) answer, each with the mart that answers it and the source tables it reads. Ask a new question by describing a mart; the pipeline drafts it.\n\n",
        r.marts.len()
    );
    if r.marts.is_empty() {
        b.push_str("No gold mart is defined yet.\n");
    }
    for x in &r.marts {
        let first = x
            .description
            .split(['\n', '.'])
            .find(|s| !s.trim().is_empty())
            .unwrap_or(&x.name)
            .trim()
            .to_string();
        b.push_str(&format!("## {}\n\n", cell(&first)));
        let reads: Vec<String> = x
            .reads
            .iter()
            .map(|t| match ranks.get(t.as_str()).filter(|r| r.tier == 1) {
                Some(_) => format!("[{}](@estate/{})", table_noun(m, t), entity_path(t)),
                None => table_noun(m, t),
            })
            .collect();
        b.push_str(&format!(
            "Answered by the mart {}{}. It reads {}.\n\n",
            other_link(r, &x.name, &x.page),
            if x.grain.is_empty() {
                String::new()
            } else {
                format!(", one row per {}", x.grain.join(" and "))
            },
            if reads.is_empty() {
                "no source table EKOS could trace".into()
            } else {
                reads.join(", ")
            }
        ));
        facts.add(&slug(&x.name), [format!("mart:{}", x.name)]);
    }
    (page(path, "Questions the data answers", 3, b), facts)
}

fn attention_page(m: &Model, r: &ReaderInput, ranking: &[Rank]) -> (EstatePage, Facts) {
    let path = "guide/attention.md".to_string();
    let mut facts = Facts::new(&path);
    let mut b = String::from(
        "What needs a person: disagreements between sources ranked by what they touch, personal data not yet masked, sign-offs still missing and sections waiting to be written.\n\n",
    );
    let read: BTreeSet<&str> = r
        .marts
        .iter()
        .flat_map(|x| x.reads.iter().map(String::as_str))
        .collect();
    let tier: BTreeMap<&str, u8> = ranking.iter().map(|x| (x.table.as_str(), x.tier)).collect();
    let mut cs: Vec<(&String, usize)> = m.conflicts.iter().map(|(t, v)| (t, v.len())).collect();
    let total: usize = cs.iter().map(|(_, n)| n).sum();
    cs.sort_by_key(|(t, n)| {
        (
            !read.contains(t.as_str()),
            tier.get(t.as_str()).copied().unwrap_or(9),
            std::cmp::Reverse(*n),
            (*t).clone(),
        )
    });
    b.push_str("## Conflicts between sources\n\n");
    if total == 0 {
        b.push_str("None open.\n\n");
    } else {
        let on_marts: usize = cs
            .iter()
            .filter(|(t, _)| read.contains(t.as_str()))
            .map(|(_, n)| n)
            .sum();
        b.push_str(&format!(
            "{total} open conflict(s) on {} table(s); {on_marts} of them are on tables the marts read — review these first.\n\n",
            cs.len()
        ));
        // Grouped by why they matter, in sentences (a ranked table repeats itself, R5).
        let group = |pick: &dyn Fn(&str) -> bool| -> Vec<String> {
            cs.iter()
                .filter(|(t, _)| pick(t))
                .map(|(t, n)| format!("[{}](@estate/{}) ({n})", table_words(m, t), m.table_path(t)))
                .collect()
        };
        let marts = group(&|t| read.contains(t));
        let core = group(&|t| !read.contains(t) && tier.get(t) == Some(&1));
        let rest = cs
            .iter()
            .filter(|(t, _)| !read.contains(t.as_str()) && tier.get(t.as_str()) != Some(&1))
            .count();
        if !marts.is_empty() {
            b.push_str(&format!(
                "On tables a mart reads, so its numbers may be affected: {}.\n\n",
                names_list(&marts)
            ));
        }
        if !core.is_empty() {
            b.push_str(&format!(
                "On other core entities: {}.\n\n",
                names_list(&core)
            ));
        }
        if rest > 0 {
            b.push_str(&format!(
                "On {rest} reference table(s) the guide does not describe: their pages list them.\n\n"
            ));
        }
        facts.add(
            "conflicts",
            cs.iter().map(|(t, _)| format!("conflicts:{t}")),
        );
    }
    let personal: Vec<String> = ranking
        .iter()
        .filter(|x| x.tier == 1)
        .filter_map(|x| {
            let t = m.tables.get(&x.table)?;
            let n = t
                .properties
                .get("columns")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("name").and_then(Value::as_str))
                .filter(|c| ekos_common::pii::classify_name(c).is_some())
                .count();
            (n > 0).then(|| format!("{} ({n})", table_words(m, &x.table)))
        })
        .collect();
    b.push_str("\n## Personal data\n\n");
    if personal.is_empty() {
        b.push_str("No core entity has a column named like personal data.\n");
    } else {
        b.push_str(&format!(
            "{} core entit{} have columns named like personal data: {}. Each entity page's *Watch out* lists them; the lakehouse masks only the columns a person approves.\n",
            personal.len(),
            if personal.len() == 1 { "y" } else { "ies" },
            names_list(&personal)
        ));
    }
    b.push_str("\n## Sign-offs\n\n");
    let open: Vec<String> = m
        .input
        .subjects
        .iter()
        .filter(|s| s.state != "valid")
        .map(|s| {
            format!(
                "{} ({} item(s), {})",
                s.subject,
                s.items,
                if s.state == "none" {
                    "not signed"
                } else {
                    s.state.as_str()
                }
            )
        })
        .collect();
    if open.is_empty() {
        b.push_str("Every review subject is signed off.\n");
    } else {
        b.push_str(&format!(
            "{} review subject(s) are not signed off: {}. Until they are, what they decide is a proposal ({}).\n",
            open.len(),
            names_list(&open),
            "`ekos review show <subject>`"
        ));
    }
    b.push_str("\n## Sections waiting for a person\n\n");
    b.push_str(TO_FILL_MARK);
    b.push('\n');
    (page(path, "What needs attention", 2, b), facts)
}

/// Replaced, after the tree is written, by the count of sections nobody filled yet.
pub const TO_FILL_MARK: &str = "<!-- ekos:guide-to-fill -->";

fn index_page(
    r: &ReaderInput,
    project_has_split: bool,
    core: &[(String, String)],
    processes: &[String],
) -> EstatePage {
    let path = "guide/index.md".to_string();
    let mut b = String::from(
        "Start here: this guide explains the data for people, by what you came to do. The reference behind it holds every table, column and rule.\n\n",
    );
    b.push_str("## If you analyse the data\n\n");
    b.push_str("- [The questions the marts answer](@estate/guide/questions.md)\n");
    if !core.is_empty() {
        let list: Vec<String> = core
            .iter()
            .take(8)
            .map(|(t, n)| format!("[{n}](@estate/{})", entity_path(t)))
            .collect();
        b.push_str(&format!("- Core entities: {}\n", list.join(", ")));
    }
    if project_has_split {
        b.push_str("- Sales and purchases share tables: each entity page's *What it is* names the column that splits them\n");
    }
    if !processes.is_empty() {
        let list: Vec<String> = processes
            .iter()
            .map(|n| format!("[{n}](@estate/guide/processes/{}.md)", slug(n)))
            .collect();
        b.push_str(&format!("- How documents flow: {}\n", list.join(", ")));
    }
    b.push_str("- [Code values and their meanings](@estate/data-dictionary.md)\n");
    b.push_str("\n## If you join the engineering team\n\n");
    b.push_str(&format!(
        "- {}\n- {}\n- {}\n",
        other_link(r, "How data flows", "architecture/data-flow.md"),
        other_link(
            r,
            "The standard silver pattern and its exceptions",
            "lineage/stm/bronze-to-silver.md"
        ),
        other_link(r, "Runbooks", "operations/runbooks/index.md")
    ));
    b.push_str("\n## If you look after the data\n\n");
    b.push_str("- [What needs attention](@estate/guide/attention.md)\n- [Glossary](@/business/glossary.md)\n");
    b.push_str(&format!(
        "- {}\n",
        other_link(
            r,
            "Personal data and security",
            "governance/pii-and-security.md"
        )
    ));
    b.push_str("\n## If you review the architecture\n\n");
    b.push_str(&format!(
        "- {}\n- {}\n- [Risks](@/architecture/decisions/risks.md)\n- [Why these tables are core, and what is not in the lakehouse](@estate/scope.md)\n- [Documentation coverage](@/coverage.md)\n",
        other_link(r, "Architecture", "architecture/index.md"),
        other_link(r, "Decisions", "architecture/decisions/index.md"),
    ));
    page(path, "Guide", 1, b)
}

/// `scope.md`: the ranking for the reference, and what is not in the lakehouse.
fn scope_page(m: &Model, r: &ReaderInput, ranking: &[Rank]) -> EstatePage {
    let mut b = String::from(
        "Why each table is, or is not, a core entity of the guide, and which source objects the lakehouse does not load and why.\n\n",
    );
    b.push_str("## Core entities and why\n\n");
    let rows: Vec<Vec<String>> = ranking
        .iter()
        .filter(|x| x.tier == 1)
        .map(|x| {
            vec![
                format!("[{}](@estate/{})", x.table, entity_path(&x.table)),
                format!("{:.1}", x.score),
                cell(&x.reasons.join("; ")),
            ]
        })
        .collect();
    b.push_str(&super::table(&["table", "score", "why"], &rows));
    let t2 = ranking.iter().filter(|x| x.tier == 2).count();
    let parts = ranking.iter().filter(|x| is_partition(m, &x.table)).count();
    let t3 = ranking.iter().filter(|x| x.tier == 3).count() - parts;
    let parts = if parts > 0 {
        format!(" {parts} partition(s) are documented with their parent table.")
    } else {
        String::new()
    };
    b.push_str(&format!(
        "\n{t2} other business table(s) are tier 2 (a reference page each); {t3} table(s) of other classes (configuration, logs, translations, transient data) are tier 3.{parts} The score adds 5 for a table a mart reads, 4 for a document with a lifecycle, 2 for the header of line records, up to 3 for the tables that point to it and up to 1 for its rows; only business tables (and tables no review has classed yet) are ranked. The whole ranking is `_model/ranking.json`.\n"
    ));
    b.push_str("\n## Not in the lakehouse\n\n");
    if r.loaded.is_empty() {
        b.push_str("No lakehouse pipeline is documented here, so nothing is loaded.\n");
        return page("scope.md".into(), "Scope", 2, b);
    }
    let views: Vec<String> = m
        .input
        .objects
        .iter()
        .filter(|o| super::custom(o) == Some("View"))
        .map(|o| table_key(&o.name))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut partitions = Vec::new();
    let mut left = Vec::new();
    for (t, o) in &m.tables {
        if r.loaded.contains_key(t) || !m.in_scope(t) {
            continue;
        }
        if o.properties.get("partition").and_then(Value::as_bool) == Some(true) {
            partitions.push(t.clone());
        } else {
            left.push(t.clone());
        }
    }
    let out_of_scope = m.tables.keys().filter(|t| !m.in_scope(t)).count();
    let mut lines = Vec::new();
    if !views.is_empty() {
        lines.push(format!(
            "- **{} view(s)** are not loaded: the lakehouse loads tables, and silver and gold rebuild what a view computes. Among them: {}.",
            views.len(),
            names_list(&views.iter().map(|v| code(v)).collect::<Vec<_>>())
        ));
    }
    if !partitions.is_empty() {
        lines.push(format!(
            "- **{} partition(s)** are not loaded on their own: a partition's rows are read through its parent table. Among them: {}.",
            partitions.len(),
            names_list(&partitions.iter().map(|v| code(v)).collect::<Vec<_>>())
        ));
    }
    if out_of_scope > 0 {
        lines.push(format!(
            "- **{out_of_scope} table(s)** are out of scope by the scope review."
        ));
    }
    if !left.is_empty() {
        lines.push(format!(
            "- **{} table(s)** in scope are not in the extraction plan (the plan refused them or they came after it): {}. The pipeline's {} says why a table was refused.",
            left.len(),
            names_list(&left.iter().map(|v| code(v)).collect::<Vec<_>>()),
            other_link(r, "source overview", "source/index.md")
        ));
    }
    if lines.is_empty() {
        b.push_str("Every in-scope source table is loaded.\n");
    } else {
        b.push_str(&lines.join("\n"));
        b.push('\n');
    }
    page("scope.md".into(), "Scope", 2, b)
}

// ── processes (§4.2.2) ─────────────────────────────────────────────────────────────────────────

/// A document flow: its name, which rows it follows, its tables in order.
struct Flow {
    name: String,
    note: String,
    tables: Vec<String>,
}

/// A date that marks an event (not a record's own creation or update).
fn event_date(c: &Col) -> bool {
    let n = c.name.to_ascii_lowercase();
    is_date(c)
        && !n.starts_with("create")
        && !n.starts_with("last_upd")
        && !n.starts_with("updated")
}

/// The flows of this estate: the product's known ones whose tables exist (two at least), else
/// chains detected among core entities that are events — documents with a lifecycle, or, where no
/// table has one, tables with an event date — linked by their references, unnamed.
fn flows(
    m: &Model,
    p: Option<&Product>,
    core: &[TableFacts],
    ranks: &BTreeMap<&str, &Rank>,
) -> Vec<Flow> {
    if let Some(p) = p {
        return p
            .processes
            .iter()
            .map(|(name, note, chain)| Flow {
                name: (*name).to_string(),
                note: (*note).to_string(),
                tables: chain
                    .iter()
                    .filter(|t| m.tables.contains_key(**t))
                    .map(|t| (*t).to_string())
                    .collect(),
            })
            .filter(|f| f.tables.len() >= 2)
            .collect();
    }
    let lifecycles = core.iter().any(|f| {
        f.model
            .is_some_and(|mt| mt.properties.contains_key("document_lifecycle"))
    });
    let events: BTreeSet<&str> = core
        .iter()
        .filter(|f| {
            if lifecycles {
                f.model
                    .is_some_and(|mt| mt.properties.contains_key("document_lifecycle"))
            } else {
                f.cols.iter().any(event_date)
            }
        })
        .map(|f| f.name.as_str())
        .collect();
    // child → its event parents, best ranked first.
    let all_edges = edges(m);
    let mut parents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, to, _) in &all_edges {
        if let (Some(a), Some(b)) = (events.get(from.as_str()), events.get(to.as_str())) {
            parents.entry(*a).or_default().push(*b);
        }
    }
    for v in parents.values_mut() {
        v.sort_by(|a, b| {
            ranks
                .get(b)
                .map_or(0.0, |r| r.score)
                .total_cmp(&ranks.get(a).map_or(0.0, |r| r.score))
                .then(a.cmp(b))
        });
        v.dedup();
    }
    let referenced: BTreeSet<&str> = parents.values().flatten().copied().collect();
    let mut out: Vec<Vec<String>> = Vec::new();
    for last in events
        .iter()
        .filter(|e| !referenced.contains(**e) && parents.contains_key(**e))
    {
        let mut chain = vec![(*last).to_string()];
        let mut at = *last;
        while let Some(next) = parents
            .get(at)
            .and_then(|v| v.iter().find(|p| !chain.iter().any(|c| c == *p)))
        {
            chain.push((*next).to_string());
            at = next;
        }
        chain.reverse();
        out.push(chain);
    }
    out.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    out.into_iter()
        .enumerate()
        .map(|(i, tables)| Flow {
            name: format!("Document flow {}", i + 1),
            note: "EKOS found this flow in the references between tables that record events; a person can give it a name.".into(),
            tables,
        })
        .collect()
}

fn process_page(
    m: &Model,
    r: &ReaderInput,
    p: Option<&Product>,
    flow: &Flow,
    ranks: &BTreeMap<&str, &Rank>,
) -> (EstatePage, Facts) {
    let path = format!("guide/processes/{}.md", slug(&flow.name));
    let mut facts = Facts::new(&path);
    let facts_of: Vec<Option<TableFacts>> = flow.tables.iter().map(|t| table_facts(m, t)).collect();
    let named: Vec<String> = flow
        .tables
        .iter()
        .zip(&facts_of)
        .map(|(t, f)| match f {
            Some(f) => format!("{} ({})", business_name(m, f), code(&shown(f))),
            None => code(t),
        })
        .collect();
    let mut b = format!(
        "{}: how one document leads to the next, from {} to {}, step by step, and the marts that measure it. {}\n\n",
        flow.name,
        lower_first(&named[0]),
        lower_first(named.last().unwrap_or(&named[0])),
        flow.note
    );
    b.push_str(&format!("**The chain:** {}\n\n", named.join(" → ")));
    facts.add("chain", facts_of.iter().flatten().map(tid));
    b.push_str("```mermaid\nflowchart LR\n");
    for (t, f) in flow.tables.iter().zip(&facts_of).take(9) {
        let label = f
            .as_ref()
            .map_or_else(|| table_words(m, t), |f| business_name(m, f))
            .replace('"', "'");
        b.push_str(&format!("  {}[\"{label}\"]\n", super::m_id(t)));
    }
    for w in flow.tables.windows(2).take(8) {
        b.push_str(&format!(
            "  {} --> {}\n",
            super::m_id(&w[0]),
            super::m_id(&w[1])
        ));
    }
    b.push_str("```\n\n## Steps\n\n");
    let mut step_facts = Vec::new();
    for (i, (t, f)) in flow.tables.iter().zip(&facts_of).enumerate() {
        let Some(f) = f else { continue };
        let mut s = format!(
            "{}. **{}** ({})",
            i + 1,
            business_name(m, f),
            code(&shown(f))
        );
        if i > 0 {
            let prev = &flow.tables[i - 1];
            let via: Vec<String> = f
                .cols
                .iter()
                .filter(|c| c.references.as_deref() == Some(prev.as_str()))
                .map(|c| code(&c.name))
                .collect();
            let back = m.fks.iter().any(|x| x.from == *prev && x.to == *t);
            if !via.is_empty() {
                s.push_str(&format!(
                    ": created from the {} it refers to ({}).",
                    table_noun(m, prev),
                    via.join(", ")
                ));
                step_facts.extend(via.iter().map(|c| cid(f, c.trim_matches('`'))));
            } else if back {
                s.push_str(&format!(": the {} refers to it.", table_noun(m, prev)));
            } else {
                s.push_str(&format!(
                    ": follows the {}; no declared reference joins them (the application links them).",
                    table_noun(m, prev)
                ));
            }
        } else {
            s.push_str(": where the flow starts.");
        }
        let also: Vec<String> = f
            .cols
            .iter()
            .filter(|c| {
                c.not_null
                    && c.references
                        .as_ref()
                        .is_some_and(|x| !flow.tables.contains(x))
            })
            .filter_map(|c| c.references.as_deref())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|x| match ranks.get(x).filter(|r| r.tier == 1) {
                Some(_) => format!("[{}](@estate/{})", table_noun(m, x), entity_path(x)),
                None => table_noun(m, x),
            })
            .collect();
        if !also.is_empty() {
            s.push_str(&format!(" Each one names its {}.", and_list(&also)));
        }
        if let Some(status) = f
            .cols
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("DOCSTATUS") && !c.codes.is_empty())
        {
            let main: Vec<String> = p
                .map_or(&[][..], |p| p.main_path)
                .iter()
                .filter_map(|v| status.codes.iter().find(|(c, _)| c == v))
                .map(|(c, l)| l.as_deref().map_or_else(|| code(c), str::to_string))
                .collect();
            if !main.is_empty() {
                s.push_str(&format!(" Its status moves {}.", main.join(" → ")));
            }
        }
        if ranks.get(t.as_str()).is_some_and(|r| r.tier == 1) {
            s.push_str(&format!(" [More about it](@estate/{}).", entity_path(t)));
        }
        step_facts.push(tid(f));
        b.push_str(&s);
        b.push('\n');
    }
    facts.add("steps", step_facts);
    let marts: Vec<String> = r
        .marts
        .iter()
        .filter(|x| flow.tables.iter().any(|t| x.reads.contains(t)))
        .map(|x| other_link(r, &x.name, &x.page))
        .collect();
    b.push_str("\n## Measured by\n\n");
    if marts.is_empty() {
        b.push_str("No gold mart reads these tables yet: describe one to measure this flow.\n");
    } else {
        b.push_str(&format!(
            "The mart(s) {} read tables of this flow.\n",
            marts.join(", ")
        ));
        facts.add(
            "marts",
            r.marts
                .iter()
                .filter(|x| flow.tables.iter().any(|t| x.reads.contains(t)))
                .map(|x| format!("mart:{}", x.name)),
        );
    }
    (page(path, &flow.name, 6, b), facts)
}

/// The reader layer for one estate.
pub fn build(input: &EstateInput<'_>, r: &ReaderInput) -> Guide {
    let m = Model::new(input);
    let p = product(&m);
    let ranking = rank(&m, r);
    let ranks: BTreeMap<&str, &Rank> = ranking.iter().map(|x| (x.table.as_str(), x)).collect();
    let mut pages = Vec::new();
    let core: Vec<TableFacts> = ranking
        .iter()
        .filter(|x| x.tier == 1)
        .filter_map(|x| table_facts(&m, &x.table))
        .collect();
    let mut has_split = false;
    let mut bundles = Vec::new();
    for f in &core {
        let (pg, facts) = entity_page(&m, r, p, f, &ranks, &mut bundles);
        has_split |= p.is_some_and(|p| {
            p.splits
                .iter()
                .any(|(c, _, _)| f.cols.iter().any(|x| x.name.eq_ignore_ascii_case(c)))
        });
        pages.push(pg);
        pages.push(facts.page());
    }
    let mut by_area: BTreeMap<String, Vec<&TableFacts>> = BTreeMap::new();
    for f in &core {
        by_area.entry(area_of(&f.name)).or_default().push(f);
    }
    for (area, list) in &by_area {
        let tier2 = ranking
            .iter()
            .filter(|x| x.tier == 2 && area_of(&x.table) == *area)
            .count();
        let (pg, facts) = area_page(&m, p, area, list, tier2);
        pages.push(pg);
        pages.push(facts.page());
    }
    let flows = flows(&m, p, &core, &ranks);
    for flow in &flows {
        let (pg, facts) = process_page(&m, r, p, flow, &ranks);
        pages.push(pg);
        pages.push(facts.page());
    }
    let (q, qf) = questions_page(&m, r, &ranks);
    pages.push(q);
    pages.push(qf.page());
    let (a, af) = attention_page(&m, r, &ranking);
    pages.push(a);
    pages.push(af.page());
    let names: Vec<(String, String)> = core
        .iter()
        .map(|f| (f.name.clone(), business_name(&m, f)))
        .collect();
    let processes: Vec<String> = flows.iter().map(|f| f.name.clone()).collect();
    let index = index_page(r, has_split, &names, &processes);
    let mut idx_facts = Facts::new(&index.path);
    idx_facts.add("core", core.iter().map(tid));
    pages.push(index);
    pages.push(idx_facts.page());
    pages.push(scope_page(&m, r, &ranking));
    pages.sort_by(|a, b| a.path.cmp(&b.path));
    Guide {
        pages,
        ranking,
        bundles,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PassportInput, Provenance, ScopeEntry};
    use super::*;

    #[test]
    fn values_with_no_label_are_listed_without_a_note_on_each() {
        let enum_values: Vec<(String, Option<String>)> = ["G", "PG", "PG-13", "R", "NC-17"]
            .iter()
            .map(|v| (v.to_string(), None))
            .collect();
        assert_eq!(
            labelled(&enum_values, 4),
            "one of `G`, `PG`, `PG-13`, `R`, and 1 more"
        );
        let mixed = vec![
            ("CO".to_string(), Some("Completed".to_string())),
            ("XX".to_string(), None),
        ];
        assert_eq!(labelled(&mixed, 4), "`CO` Completed, `XX` (label unknown)");
    }

    #[test]
    fn names_read_as_words_inside_a_sentence() {
        assert_eq!(in_sentence("Business Partner"), "business partner");
        assert_eq!(in_sentence("Asset Disposed"), "asset disposed");
        assert_eq!(in_sentence("RMA Line"), "RMA line");
        assert_eq!(in_sentence("BPartner"), "BPartner");
        assert_eq!(a("asset"), "an");
        assert_eq!(a("[order](@estate/x.md)"), "an");
        assert_eq!(a("business partner"), "a");
        assert_eq!(article("asset"), "An");
        assert_eq!(a("[RMA](@estate/x.md)"), "an");
        assert_eq!(a("GL category"), "a");
        assert_eq!(
            without_module(Some(&IDEMPIERE), "A_Asset_Transfer"),
            "Asset transfer"
        );
        assert_eq!(without_module(Some(&IDEMPIERE), "GL_Journal"), "GL journal");
        assert_eq!(without_module(None, "film_actor"), "Film actor");
    }
    use ekos_kir::{KirId, KirRelationship, ObjectKind, RelationshipKind};
    use serde_json::json;

    fn uuid_for(a: &str) -> uuid::Uuid {
        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, a.as_bytes())
    }

    fn table(name: &str, cols: Value, extra: Value) -> KirObject {
        let mut o = KirObject::new(name, ObjectKind::Table);
        o.id = KirId(uuid_for(name));
        o.properties.insert("origin".into(), json!("live"));
        o.properties.insert("source".into(), json!("db"));
        o.properties.insert("columns".into(), cols);
        for (k, v) in extra.as_object().unwrap() {
            o.properties.insert(k.clone(), v.clone());
        }
        o
    }

    fn fk(from: &KirObject, to: &KirObject, desc: &str) -> KirRelationship {
        let mut r = KirRelationship::new(RelationshipKind::ForeignKey, from.id, to.id);
        r.id = KirId(uuid_for(desc));
        r.properties.insert("fk_desc".into(), json!(desc));
        r
    }

    /// A rental shop: rental → payment are events, customer and inventory are referenced, and
    /// a configuration table and a partition sit beside them.
    fn shop() -> (Vec<KirObject>, Vec<KirRelationship>) {
        let c = |n: &str, t: &str, nn: bool| json!({"name": n, "data_type": t, "not_null": nn});
        let customer = table(
            "CUSTOMER",
            json!([
                c("customer_id", "integer", true),
                c("email", "text", false),
                c("create_date", "date", true)
            ]),
            json!({"primary_key": ["customer_id"], "profile": {"row_count": 999}}),
        );
        let inventory = table(
            "INVENTORY",
            json!([c("inventory_id", "integer", true)]),
            json!({"primary_key": ["inventory_id"]}),
        );
        let rental = table(
            "RENTAL",
            json!([
                c("rental_id", "integer", true),
                c("rental_date", "timestamp", true),
                c("customer_id", "integer", true),
                c("inventory_id", "integer", true)
            ]),
            json!({"primary_key": ["rental_id"], "profile": {"row_count": 16000}}),
        );
        let payment = table(
            "PAYMENT",
            json!([
                c("payment_id", "integer", true),
                c("payment_date", "timestamp", true),
                c("rental_id", "integer", true),
                c("amount", "numeric(5,2)", true)
            ]),
            json!({"primary_key": ["payment_id"], "partitioned": true}),
        );
        let part = table(
            "PAYMENT_P2022_01",
            json!([
                c("payment_id", "integer", true),
                c("rental_id", "integer", true)
            ]),
            json!({"partition": true}),
        );
        let config = table(
            "AD_SYSCONFIG",
            json!([c("ad_sysconfig_id", "integer", true)]),
            json!({"primary_key": ["ad_sysconfig_id"]}),
        );
        let rels = vec![
            fk(
                &rental,
                &customer,
                "rental.customer_id → customer.customer_id",
            ),
            fk(
                &rental,
                &inventory,
                "rental.inventory_id → inventory.inventory_id",
            ),
            fk(
                &part,
                &rental,
                "payment_p2022_01.rental_id → rental.rental_id",
            ),
            fk(
                &config,
                &customer,
                "ad_sysconfig.ad_sysconfig_id → customer.customer_id",
            ),
        ];
        (
            vec![customer, inventory, rental, payment, part, config],
            rels,
        )
    }

    fn run(r: &ReaderInput) -> Guide {
        let (o, rels) = shop();
        let scope = BTreeMap::from([(
            "ad_sysconfig".to_string(),
            ScopeEntry {
                in_scope: true,
                class: "config".into(),
                decided: true,
            },
        )]);
        let licences = BTreeMap::from([("db".to_string(), "PostgreSQL".to_string())]);
        let prov = Provenance::default();
        build(
            &EstateInput {
                objects: &o,
                relationships: &rels,
                scope: &scope,
                subjects: &[],
                licences: &licences,
                provenance: &prov,
                current_conflicts: None,
                max_er_tables: 30,
                integrity: None,
                passport: &PassportInput::default(),
            },
            r,
        )
    }

    fn reader() -> ReaderInput {
        ReaderInput {
            marts: vec![Mart {
                name: "revenue_by_month".into(),
                page: "target/gold/marts/revenue.md".into(),
                description: "What each customer paid per month.\nMore.".into(),
                grain: vec!["customer".into(), "month".into()],
                reads: BTreeSet::from(["PAYMENT".to_string()]),
            }],
            loaded: BTreeMap::from([(
                "RENTAL".to_string(),
                Loaded {
                    bronze: "bronze.rental".into(),
                    load_mode: Some("incremental".into()),
                    silver: Some("public__rental".into()),
                    silver_page: Some("target/silver/tables/public__rental.md".into()),
                    spec: Some("target/transformations/TR-001-rental.md".into()),
                },
            )]),
            generator: "lakehouse-docs".into(),
            ..Default::default()
        }
    }

    fn body<'a>(g: &'a Guide, path: &str) -> &'a str {
        &g.pages
            .iter()
            .find(|p| p.path == path)
            .unwrap_or_else(|| {
                panic!(
                    "no {path} in {:?}",
                    g.pages.iter().map(|p| &p.path).collect::<Vec<_>>()
                )
            })
            .body
    }

    #[test]
    fn the_ranking_is_deterministic_and_gated_by_class() {
        let g = run(&reader());
        let again = run(&reader());
        assert_eq!(g.ranking, again.ranking);
        let tier = |t: &str| g.ranking.iter().find(|r| r.table == t).unwrap().tier;
        assert_eq!(
            g.ranking[0].table, "PAYMENT",
            "a table a mart reads comes first"
        );
        assert_eq!(tier("AD_SYSCONFIG"), 3, "a config table is never core");
        assert_eq!(tier("PAYMENT_P2022_01"), 3, "a partition is its parent's");
        assert_eq!(tier("RENTAL"), 1);
        // The partition's reference counts for its parent.
        let rental = g.ranking.iter().find(|r| r.table == "RENTAL").unwrap();
        assert!(
            rental.reasons.iter().any(|r| r == "1 table(s) point to it"),
            "{rental:?}"
        );
    }

    #[test]
    fn a_core_override_wins_and_the_size_is_kept() {
        let mut r = reader();
        r.core_size = 1;
        r.core = vec!["public.inventory".into()];
        let g = run(&r);
        let core: Vec<&str> = g
            .ranking
            .iter()
            .filter(|x| x.tier == 1)
            .map(|x| x.table.as_str())
            .collect();
        assert_eq!(core, vec!["INVENTORY"], "{:?}", g.ranking);
    }

    #[test]
    fn entity_pages_say_what_a_row_is_and_where_it_goes() {
        let g = run(&reader());
        let rental = body(&g, "guide/entities/rental.md");
        assert!(
            rental.contains("One row is one rental, identified by `rental_id`."),
            "{rental}"
        );
        assert!(rental.contains("Each rental belongs to one [customer](@estate/guide/entities/customer.md) (`customer_id`)."), "{rental}");
        assert!(
            rental.contains("Loaded into bronze as `bronze.rental` (incremental load)"),
            "{rental}"
        );
        assert!(
            rental.contains(
                "[public__rental](@lakehouse-docs/target/silver/tables/public__rental.md)"
            )
        );
        let customer = body(&g, "guide/entities/customer.md");
        assert!(
            customer.contains("`email` may hold personal data (email)"),
            "{customer}"
        );
        assert!(
            customer.contains("Not loaded into the lakehouse"),
            "{customer}"
        );
        // Every guide page with prose has its fact list.
        for p in g
            .pages
            .iter()
            .filter(|p| p.path.starts_with("guide/") && p.path.ends_with(".md"))
        {
            let sidecar = format!("{}.facts.json", p.path.trim_end_matches(".md"));
            assert!(g.pages.iter().any(|x| x.path == sidecar), "{sidecar}");
        }
    }

    #[test]
    fn a_flow_is_detected_from_event_tables_and_partition_references() {
        let g = run(&reader());
        let flow = body(&g, "guide/processes/document-flow-1.md");
        assert!(
            flow.contains("**The chain:** Rental (`RENTAL`) → Payment (`PAYMENT`)"),
            "{flow}"
        );
        assert!(
            flow.contains("created from the rental it refers to (`rental_id`)"),
            "{flow}"
        );
        assert!(flow.contains("[revenue_by_month](@lakehouse-docs/target/gold/marts/revenue.md)"));
        let q = body(&g, "guide/questions.md");
        assert!(q.contains("## What each customer paid per month"), "{q}");
        let scope = body(&g, "scope.md");
        assert!(
            scope.contains("**1 partition(s)** are not loaded on their own"),
            "{scope}"
        );
    }
}
