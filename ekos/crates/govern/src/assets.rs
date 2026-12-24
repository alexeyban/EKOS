//! The asset index (RFC 0315 §3): one asset per object a person may want to find, trust or control, with a
//! qualified name that survives a recompile and an id derived from it. A view, never a copy: each asset points at
//! the object behind it.

use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};

/// The object downstream of `of` through `r`, when `r` carries data away from it: a model that depends on it, what it
/// feeds, code that reads it.
pub fn downstream(r: &KirRelationship, of: &KirId) -> Option<KirId> {
    if (is(&r.kind, "DependsOn") || is(&r.kind, "ReadsFrom")) && r.to == *of && r.from != *of {
        Some(r.from)
    } else if is(&r.kind, "FeedsInto") && r.from == *of && r.to != *of {
        Some(r.to)
    } else {
        None
    }
}

/// A relationship kind by name: `ReadsFrom`, `WritesTo` and `FeedsInto` are custom kinds.
pub fn is(k: &RelationshipKind, name: &str) -> bool {
    match k {
        RelationshipKind::Custom(c) => c == name,
        other => format!("{other:?}") == name,
    }
}
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    System,
    Table,
    View,
    Column,
    Routine,
    Mart,
    Code,
    /// A BI dashboard (RFC 0319 P7.10).
    Dashboard,
    /// A BI chart: it reads tables and feeds dashboards.
    Chart,
}

impl AssetType {
    pub fn name(self) -> &'static str {
        match self {
            AssetType::System => "system",
            AssetType::Table => "table",
            AssetType::View => "view",
            AssetType::Column => "column",
            AssetType::Routine => "routine",
            AssetType::Mart => "mart",
            AssetType::Code => "code",
            AssetType::Dashboard => "dashboard",
            AssetType::Chart => "chart",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::System,
            Self::Table,
            Self::View,
            Self::Column,
            Self::Routine,
            Self::Mart,
            Self::Code,
            Self::Dashboard,
            Self::Chart,
        ]
        .into_iter()
        .find(|t| t.name() == s)
    }
}

/// Where an asset sits: a source system, a script, a lakehouse layer, an application's code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// Read from a live database catalog (`[[databases]]`).
    Source,
    /// Declared in a DDL script, not read from a database.
    Script,
    Bronze,
    Silver,
    Gold,
    /// An application's code that reads or writes data.
    Application,
    /// A source system or platform.
    Platform,
    /// A dataset another tool reported over OpenLineage that no catalog asset stands for (RFC 0317 §5).
    External,
    /// Where data is shown: BI dashboards and charts (RFC 0319 P7.10).
    Bi,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    /// UUID v5 of the type and the qualified name: the same asset keeps it across recompiles.
    pub id: Uuid,
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    /// `<system>/<schema>.<table>[.<column>]`, `lakehouse/<layer>/<name>`, `script/<dialect>/<name>`,
    /// `mart/<name>`, `code/<language>/<symbol>`, `bi/<tool>/dashboard/<id>`, `bi/<tool>/chart/<id>`, or the
    /// system's own name.
    pub qualified_name: String,
    pub name: String,
    pub system: String,
    pub layer: Layer,
    /// The object behind it (for a column, its table).
    pub object: KirId,
    /// The object's kind, as the ledger names it.
    pub kind: String,
    /// Other current objects that claim the same qualified name: the same table declared in two scripts of one
    /// dialect, for instance. Kept, never dropped in silence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<KirId>,
}

/// The namespace of asset ids. Fixed: changing it changes every id.
const NAMESPACE: Uuid = Uuid::from_bytes([
    0x5a, 0x0e, 0x6b, 0x2c, 0x7d, 0x41, 0x4f, 0x13, 0x9a, 0x1e, 0x3b, 0x8c, 0x52, 0x60, 0xd4, 0x15,
]);

pub fn asset_id(t: AssetType, qualified_name: &str) -> Uuid {
    Uuid::new_v5(
        &NAMESPACE,
        format!("{}:{qualified_name}", t.name()).as_bytes(),
    )
}

fn text<'a>(o: &'a KirObject, k: &str) -> Option<&'a str> {
    o.properties
        .get(k)
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Code kinds that are assets when they read or write a table.
const CODE_KINDS: &[(&str, &str)] = &[
    ("JavaType", "java"),
    ("JavaMethod", "java"),
    ("PhpClass", "php"),
    ("PhpSymbol", "php"),
    ("PythonSymbol", "python"),
    ("PythonModule", "python"),
    ("PerlSymbol", "perl"),
    ("RustSymbol", "rust"),
    ("JsSymbol", "javascript"),
    ("ElixirSymbol", "elixir"),
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Index {
    pub assets: Vec<Asset>,
    /// Per object kind: how many objects shared a qualified name with an asset already listed (they are in its
    /// `also`).
    pub duplicates: BTreeMap<String, usize>,
    #[serde(skip)]
    by_id: HashMap<Uuid, usize>,
    #[serde(skip)]
    by_name: BTreeMap<String, usize>,
    #[serde(skip)]
    by_object: HashMap<KirId, Vec<usize>>,
}

impl Index {
    /// An index from its assets, as read back from a cache: the lookups are rebuilt.
    pub fn from_parts(assets: Vec<Asset>, duplicates: BTreeMap<String, usize>) -> Self {
        let mut i = Index {
            duplicates,
            ..Index::default()
        };
        for a in assets {
            i.insert(a);
        }
        i
    }
    pub fn get(&self, id: &Uuid) -> Option<&Asset> {
        self.by_id.get(id).map(|i| &self.assets[*i])
    }
    pub fn by_qualified_name(&self, qn: &str) -> Option<&Asset> {
        self.by_name.get(qn).map(|i| &self.assets[*i])
    }
    /// The assets an object stands behind: a table and its columns.
    pub fn of_object(&self, id: &KirId) -> impl Iterator<Item = &Asset> {
        self.by_object
            .get(id)
            .into_iter()
            .flatten()
            .map(|i| &self.assets[*i])
    }
    /// The table, view, routine, mart or code asset an object is (not its columns).
    pub fn main_of(&self, id: &KirId) -> Option<&Asset> {
        self.of_object(id)
            .find(|a| a.asset_type != AssetType::Column)
    }
    pub fn duplicate_total(&self) -> usize {
        self.duplicates.values().sum()
    }

    fn insert(&mut self, a: Asset) {
        let i = self.assets.len();
        self.by_id.insert(a.id, i);
        self.by_name.insert(a.qualified_name.clone(), i);
        self.by_object.entry(a.object).or_default().push(i);
        for o in &a.also {
            self.by_object.entry(*o).or_default().push(i);
        }
        self.assets.push(a);
    }

    fn push(&mut self, a: Asset) {
        if let Some(&i) = self.by_name.get(&a.qualified_name) {
            *self.duplicates.entry(a.kind.clone()).or_default() += 1;
            if !self.assets[i].also.contains(&a.object) && self.assets[i].object != a.object {
                self.assets[i].also.push(a.object);
                self.by_object.entry(a.object).or_default().push(i);
            }
            return;
        }
        self.insert(a);
    }
}

/// The dialect a script at a path is read with (`[recover.sql]`'s rules): for objects that do not state one.
pub type DialectOf<'a> = &'a dyn Fn(&str) -> Option<String>;

/// What the qualified name and layer of a table-like object are. Views and routines carry `source_path` but no
/// dialect: theirs is the one their file was read with.
fn place(o: &KirObject, dialect_of: DialectOf<'_>) -> (String, String, Layer) {
    // (system, qualified prefix, layer)
    if text(o, "origin") == Some("live") {
        let system = text(o, "database").unwrap_or("database").to_string();
        let schema = text(o, "owner")
            .map(|s| format!("{s}."))
            .unwrap_or_default();
        return (system.clone(), format!("{system}/{schema}"), Layer::Source);
    }
    match text(o, "dbt_kind") {
        Some("source") => {
            let src = text(o, "dbt_source").unwrap_or("source");
            (
                "lakehouse".into(),
                format!("lakehouse/bronze/{src}."),
                Layer::Bronze,
            )
        }
        Some(_) => {
            let path = text(o, "source_path").unwrap_or_default();
            let project = text(o, "dbt_project").unwrap_or_default();
            let gold = path.contains("/gold/") || project.contains("gold");
            let (seg, layer) = if gold {
                ("gold", Layer::Gold)
            } else {
                ("silver", Layer::Silver)
            };
            ("lakehouse".into(), format!("lakehouse/{seg}/"), layer)
        }
        None => {
            let from_file = text(o, "source_path").and_then(dialect_of);
            let dialect = text(o, "dialect")
                .or_else(|| text(o, "language"))
                .map(str::to_string)
                .or(from_file)
                .unwrap_or_else(|| "generic".into());
            (
                format!("script:{dialect}"),
                format!("script/{dialect}/"),
                Layer::Script,
            )
        }
    }
}

/// Builds the index over current objects. `objects` may hold several versions of one id: the newest is used.
/// `current`, when given, is the set of ids the latest compile holds; objects outside it are history (a deleted
/// file's table) and never become assets. Kinds no compile writes (`Lakehouse*`, `Govern*`) are kept regardless.
pub fn build(
    objects: &[KirObject],
    relationships: &[KirRelationship],
    current: Option<&HashSet<KirId>>,
    dialect_of: DialectOf<'_>,
) -> Index {
    let objs = current_objects(objects, current);
    let touches = touching(relationships);
    let mut idx = Index::default();
    let mut systems: BTreeMap<String, (Layer, KirId, String)> = BTreeMap::new();
    let models = model_places(&objs, dialect_of);
    // A dbt source that names another project's model is that model, read by a later project (gold-duckdb declares
    // the silver models as its sources): the model's asset, never a second, bronze one. It is placed after every
    // other object, so the model itself is always the asset's object and the re-declaration only `also`.
    let mut redeclared: Vec<(&KirObject, &(String, String, Layer))> = Vec::new();
    for o in &objs {
        let kind = o.kind.to_string();
        if text(o, "dbt_kind") == Some("source")
            && let Some(place) = models.get(o.name.as_str())
        {
            redeclared.push((o, place));
            continue;
        }
        match classify(o, &kind, dialect_of, &touches) {
            Found::Skip => {}
            Found::Catalog(system) => {
                systems.entry(system).or_insert((Layer::Source, o.id, kind));
            }
            Found::Asset(asset_type, qn, system, layer) => {
                push_with_columns(&mut idx, o, &kind, asset_type, &qn, &system, &layer);
                let platform = if layer == Layer::Source {
                    Layer::Source
                } else {
                    Layer::Platform
                };
                systems.entry(system).or_insert((platform, o.id, kind));
            }
        }
    }
    for (o, (system, prefix, layer)) in redeclared {
        let qn = format!("{prefix}{}", o.name);
        push_with_columns(
            &mut idx,
            o,
            &o.kind.to_string(),
            AssetType::Table,
            &qn,
            system,
            layer,
        );
    }
    for (name, (layer, object, kind)) in systems {
        idx.push(Asset {
            id: asset_id(AssetType::System, &name),
            asset_type: AssetType::System,
            qualified_name: name.clone(),
            name: name.clone(),
            system: name,
            layer,
            object,
            kind,
            also: vec![],
        });
    }
    idx
}

/// Where each dbt model is placed, by name.
fn model_places<'a>(
    objs: &[&'a KirObject],
    dialect_of: DialectOf<'_>,
) -> HashMap<&'a str, (String, String, Layer)> {
    objs.iter()
        .filter(|o| {
            o.kind == ObjectKind::Table && text(o, "dbt_kind").is_some_and(|k| k != "source")
        })
        .map(|o| (o.name.as_str(), place(o, dialect_of)))
        .collect()
}

/// The newest version of each object, filtered to the current compile, in a stable order (so a shared name
/// always keeps the same object first).
fn current_objects<'a>(
    objects: &'a [KirObject],
    current: Option<&HashSet<KirId>>,
) -> Vec<&'a KirObject> {
    let mut latest: HashMap<KirId, &KirObject> = HashMap::new();
    for o in objects {
        if latest
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            latest.insert(o.id, o);
        }
    }
    let written_outside_compile = |o: &KirObject| matches!(&o.kind, ObjectKind::Custom(k) if k.starts_with("Lakehouse") || crate::KINDS.contains(&k.as_str()));
    let mut objs: Vec<&KirObject> = latest
        .into_values()
        .filter(|o| current.is_none_or(|c| c.contains(&o.id)) || written_outside_compile(o))
        .collect();
    objs.sort_by_key(|o| o.id.0);
    objs
}

/// Objects that read or write data: code is an asset only then.
fn touching(relationships: &[KirRelationship]) -> HashSet<KirId> {
    relationships
        .iter()
        .filter(|r| is(&r.kind, "ReadsFrom") || is(&r.kind, "WritesTo"))
        .map(|r| r.from)
        .collect()
}

enum Found {
    Skip,
    /// A live catalog: its system, nothing else.
    Catalog(String),
    Asset(AssetType, String, String, Layer),
}

fn classify(
    o: &KirObject,
    kind: &str,
    dialect_of: DialectOf<'_>,
    touches: &HashSet<KirId>,
) -> Found {
    let placed = |t: AssetType, name: String| {
        let (system, prefix, layer) = place(o, dialect_of);
        Found::Asset(t, format!("{prefix}{name}"), system, layer)
    };
    match kind {
        // A table found inside a document (the document connector: `page`, `rows`) is the document's content, not
        // a data asset.
        "Table" if o.properties.contains_key("page") => Found::Skip,
        "Table" => placed(AssetType::Table, o.name.clone()),
        "View" => placed(AssetType::View, o.name.clone()),
        "Procedure" => placed(AssetType::Routine, o.name.clone()),
        // A trigger belongs to its table: one name is reused on many tables (RFC 0163's key).
        "Trigger" => {
            let table = text(o, "table")
                .map(|t| format!("{t}."))
                .unwrap_or_default();
            placed(AssetType::Routine, format!("{table}{}", o.name))
        }
        "LakehouseMart" => Found::Asset(
            AssetType::Mart,
            format!("mart/{}", o.name),
            "lakehouse".into(),
            Layer::Gold,
        ),
        // RFC 0319 P7.10: every BI dashboard and chart `lakehouse dashboards sync` read, published by EKOS or not.
        // Keyed by the tool's own id (titles repeat); one removed from the tool is no longer an asset.
        "LakehouseDashboard" | "LakehouseChart" => {
            let removed = o
                .properties
                .get("removed")
                .and_then(serde_json::Value::as_bool)
                == Some(true);
            let id = o
                .properties
                .get("bi_id")
                .and_then(serde_json::Value::as_i64);
            match (removed, id) {
                (false, Some(id)) => {
                    let tool = text(o, "tool").unwrap_or("superset");
                    let (t, what) = if kind == "LakehouseDashboard" {
                        (AssetType::Dashboard, "dashboard")
                    } else {
                        (AssetType::Chart, "chart")
                    };
                    Found::Asset(
                        t,
                        format!("bi/{tool}/{what}/{id}"),
                        tool.to_string(),
                        Layer::Bi,
                    )
                }
                _ => Found::Skip,
            }
        }
        k if k.ends_with("Catalog") && text(o, "origin") == Some("live") => {
            Found::Catalog(text(o, "database").unwrap_or(&o.name).to_string())
        }
        k => match CODE_KINDS.iter().find(|(c, _)| *c == k) {
            Some((_, lang)) if touches.contains(&o.id) => Found::Asset(
                AssetType::Code,
                format!("code/{lang}/{}", code_name(o)),
                format!("code:{lang}"),
                Layer::Application,
            ),
            _ => Found::Skip,
        },
    }
}

fn push_with_columns(
    idx: &mut Index,
    o: &KirObject,
    kind: &str,
    t: AssetType,
    qn: &str,
    system: &str,
    layer: &Layer,
) {
    let asset = |t: AssetType, qn: String, name: String, kind: String| Asset {
        id: asset_id(t, &qn),
        asset_type: t,
        qualified_name: qn,
        name,
        system: system.to_string(),
        layer: layer.clone(),
        object: o.id,
        kind,
        also: vec![],
    };
    idx.push(asset(t, qn.to_string(), o.name.clone(), kind.to_string()));
    if matches!(t, AssetType::Table | AssetType::View) {
        for c in columns(o) {
            idx.push(asset(
                AssetType::Column,
                format!("{qn}.{c}"),
                c,
                "Column".into(),
            ));
        }
    }
}

/// A code symbol's name as its language qualifies it: its own `qualified_name`, else `<owner>::<name>` (a method
/// and its class: `__construct` alone names 1,255 Dolibarr methods), else the name.
fn code_name(o: &KirObject) -> String {
    if let Some(q) = text(o, "qualified_name") {
        return q.to_string();
    }
    match text(o, "owner").or_else(|| text(o, "class")) {
        Some(owner) => format!("{owner}::{}", o.name),
        None => o.name.clone(),
    }
}

/// The column names a table object lists (`columns`: names or `{name, …}` entries), in its order.
pub fn columns(o: &KirObject) -> Vec<String> {
    let Some(serde_json::Value::Array(cs)) = o.properties.get("columns") else {
        return vec![];
    };
    cs.iter()
        .filter_map(|c| match c {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(m) => m
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            _ => None,
        })
        .collect()
}
