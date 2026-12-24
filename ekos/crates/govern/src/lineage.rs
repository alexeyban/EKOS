//! The reader's lineage (RFC 0317 §2): from one asset up to where its data comes from and down to what uses it, at
//! table or column level, every edge oriented the way data moves, every node with its labels and quality.
//!
//! Pure: relationships come through `rels_of`, column edges are the catalog's (bronze copies and dbt
//! `column_lineage`), and the overlays are the caller's. An object no asset stands for (a file, a build artefact) is
//! never invented as a node: it is counted in `outside`. What this slice cannot reach is named in `not_yet`.

use crate::assets::{Asset, AssetType, Index, Layer, is};
use crate::labels::Edges;
use crate::openlineage::Imported;
use ekos_kir::{KirId, KirRelationship};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// The most steps a reader may ask for, and the most nodes one answer holds.
pub const MAX_DEPTH: usize = 8;
pub const MAX_NODES: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Table,
    Column,
}

impl Direction {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

impl Level {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "table" => Some(Self::Table),
            "column" => Some(Self::Column),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Node {
    /// A qualified name: an asset's, or for a column `<table qualified name>.<column>`.
    pub name: String,
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub layer: Layer,
    pub system: String,
    /// Steps from the asset asked for: negative upstream, positive downstream, 0 for the asset itself.
    pub step: i32,
    /// Sensitivity labels on it (a table: on any of its columns).
    pub labels: Vec<String>,
    /// Its quality band (`good`, `warning`, `failing`), `unverified`, or none when no rule covers it (a column:
    /// rules on that column).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Edge {
    /// Upstream end.
    pub from: String,
    /// Downstream end.
    pub to: String,
    /// How it is known: `depends_on`, `feeds_into`, `reads`, `writes`, `same_table` (the source table loaded as
    /// bronze), `column_lineage` (dbt), `copied` (a bronze column from its source column).
    pub via: &'static str,
    /// `compiled` (static, from code), `name` (the same table matched by name across layers, unconfirmed), or
    /// `imported` (another tool's OpenLineage run event, a proposal: RFC 0317 §5).
    pub origin: &'static str,
    /// The relationship's evidence ids, when it has any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Graph {
    pub root: String,
    pub level: Level,
    pub direction: Direction,
    pub depth: usize,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// The node cap was reached: the graph stops there.
    pub truncated: bool,
    /// Steps that reached an object no asset stands for (a file, a dbt source not in the catalog).
    pub outside: usize,
    /// Those objects, for the caller to name by kind (`outside_kinds`); never drawn.
    #[serde(skip)]
    pub outside_ids: Vec<KirId>,
    /// Imported edges that run against a compiled one (the reverse of a compiled edge): a conflict to look at,
    /// never an overwrite.
    pub contradictions: Vec<Edge>,
    pub not_yet: Vec<&'static str>,
}

/// What the graph cannot show yet, named rather than left out in silence.
pub const NOT_YET: &[&str] = &[
    "measures: one measure's path from a chart lives in ekos-lakehouse (`lakehouse trace`); charts and dashboards \
     are drawn once `lakehouse dashboards sync` has read them (RFC 0319 P7.10)",
    "unresolved references as open ends (RFC 0233)",
    "edges observed in EKOS's own runs (OpenLineage out from ekos-flow and ekos-cdc, P6.16 slice 2)",
];

/// The overlays a node shows, both by node name: a column's quality is its own rules' band, never its table's.
pub struct Overlays<'a> {
    pub labels: &'a dyn Fn(&str) -> Vec<String>,
    pub quality: &'a dyn Fn(&str) -> Option<String>,
}

/// An edge `r` as data moves: (upstream object, downstream object, how). `DependsOn` points at what is needed,
/// `ReadsFrom` from the code at the table it reads, `FeedsInto` at what is fed, `WritesTo` from the code at the
/// table it writes.
fn flow(r: &KirRelationship) -> Option<(KirId, KirId, &'static str)> {
    if is(&r.kind, "DependsOn") {
        Some((r.to, r.from, "depends_on"))
    } else if is(&r.kind, "ReadsFrom") {
        Some((r.to, r.from, "reads"))
    } else if is(&r.kind, "FeedsInto") {
        Some((r.from, r.to, "feeds_into"))
    } else if is(&r.kind, "WritesTo") {
        Some((r.from, r.to, "writes"))
    } else {
        None
    }
}

struct Walk<'a> {
    idx: &'a Index,
    nodes: BTreeMap<String, Node>,
    edges: BTreeSet<Edge>,
    truncated: bool,
    outside: usize,
    outside_ids: HashSet<KirId>,
    overlays: &'a Overlays<'a>,
    imported: &'a Imported,
}

impl<'a> Walk<'a> {
    /// Adds a node (once, at the step it was first reached); false when the cap is reached.
    fn node(&mut self, name: &str, a: &Asset, step: i32) -> bool {
        if self.nodes.contains_key(name) {
            return true;
        }
        if self.nodes.len() >= MAX_NODES {
            self.truncated = true;
            return false;
        }
        let quality = (self.overlays.quality)(name);
        self.nodes.insert(
            name.to_string(),
            Node {
                name: name.to_string(),
                asset_type: if name == a.qualified_name {
                    a.asset_type
                } else {
                    AssetType::Column
                },
                layer: a.layer.clone(),
                system: a.system.clone(),
                step,
                labels: (self.overlays.labels)(name),
                quality,
            },
        );
        true
    }
}

/// The asset that contains `id` (a `Contains` edge into it), when `id` has none of its own.
fn container<'b>(
    idx: &'b Index,
    id: &KirId,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
) -> Option<&'b Asset> {
    rels_of(id)
        .into_iter()
        .filter(|r| r.to == *id && matches!(r.kind, ekos_kir::RelationshipKind::Contains))
        .find_map(|r| idx.main_of(&r.from))
}

/// The objects whose edges are this asset's: its own, its `also`, and for a source or script table its same-named
/// twin in the other of the two (a live table and its DDL script are one table to a reader; code is linked to
/// whichever its name resolved to).
fn objects_of(idx: &Index, a: &Asset) -> Vec<KirId> {
    let mut out: Vec<KirId> = std::iter::once(a.object)
        .chain(a.also.iter().copied())
        .collect();
    if matches!(a.asset_type, AssetType::Table | AssetType::View)
        && matches!(a.layer, Layer::Source | Layer::Script)
    {
        for b in idx.assets.iter().filter(|b| {
            b.id != a.id
                && matches!(b.asset_type, AssetType::Table | AssetType::View)
                && matches!(b.layer, Layer::Source | Layer::Script)
                && b.layer != a.layer
                && b.name.eq_ignore_ascii_case(&a.name)
        }) {
            out.push(b.object);
            out.extend(b.also.iter().copied());
        }
    }
    out.sort_by_key(|k| k.0);
    out.dedup();
    out
}

/// Source and script tables that bronze loads as they are: the same table in its other layers, oriented as data
/// moves (source or script → bronze).
fn same_table<'b>(idx: &'b Index, a: &Asset, up: bool) -> Vec<&'b Asset> {
    if !matches!(a.asset_type, AssetType::Table | AssetType::View) {
        return vec![];
    }
    let wanted = |b: &Asset| {
        if up {
            a.layer == Layer::Bronze && matches!(b.layer, Layer::Source | Layer::Script)
        } else {
            matches!(a.layer, Layer::Source | Layer::Script) && b.layer == Layer::Bronze
        }
    };
    idx.assets
        .iter()
        .filter(|b| {
            b.id != a.id
                && matches!(b.asset_type, AssetType::Table | AssetType::View)
                && b.name.eq_ignore_ascii_case(&a.name)
                && wanted(b)
        })
        .collect()
}

fn walk<'a>(idx: &'a Index, overlays: &'a Overlays<'a>, imported: &'a Imported) -> Walk<'a> {
    Walk {
        idx,
        nodes: BTreeMap::new(),
        edges: BTreeSet::new(),
        truncated: false,
        outside: 0,
        outside_ids: HashSet::new(),
        overlays,
        imported,
    }
}

/// The runs that reported an imported edge, as its evidence (at most three).
fn runs_of(runs: &BTreeSet<String>) -> Vec<String> {
    runs.iter().take(3).cloned().collect()
}

/// The directions a walk takes: upstream (`true`), downstream (`false`), or both.
fn sides(direction: Direction) -> &'static [bool] {
    match direction {
        Direction::Up => &[true],
        Direction::Down => &[false],
        Direction::Both => &[true, false],
    }
}

/// Signed step: negative upstream.
fn signed(up: bool, d: usize) -> i32 {
    let d = i32::try_from(d).unwrap_or(i32::MAX);
    if up { -d } else { d }
}

/// An edge between `a` (where the walk is) and `b` (what it reached), oriented as data moves.
fn oriented(
    up: bool,
    a: &Asset,
    b: &Asset,
    via: &'static str,
    origin: &'static str,
    evidence: Vec<String>,
) -> Edge {
    let (from, to) = if up { (b, a) } else { (a, b) };
    Edge {
        from: from.qualified_name.clone(),
        to: to.qualified_name.clone(),
        via,
        origin,
        evidence,
    }
}

/// The asset one relationship of `a` reaches in this direction, if it carries data that way. An object with no
/// asset and no containing asset is recorded as outside.
fn reached<'b>(
    w: &mut Walk<'b>,
    r: &KirRelationship,
    mine: &[KirId],
    up: bool,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
) -> Option<(&'b Asset, &'static str)> {
    let (src, dst, via) = flow(r)?;
    // A trigger depends on the table it fires on: an attachment, not data moving. What it writes stays.
    if via == "depends_on" && w.idx.main_of(&r.from).is_some_and(|t| t.kind == "Trigger") {
        return None;
    }
    let other = match (up, mine.contains(&src), mine.contains(&dst)) {
        (true, false, true) => src,
        (false, true, false) => dst,
        _ => return None,
    };
    // A part with no asset of its own (a routine's statement) counts as its container.
    let idx = w.idx;
    let Some(b) = idx
        .main_of(&other)
        .or_else(|| container(idx, &other, rels_of))
    else {
        w.outside += 1;
        w.outside_ids.insert(other);
        return None;
    };
    (!mine.contains(&b.object)).then_some((b, via))
}

/// Everything one step from `a` in this direction, sorted so the walk is deterministic.
fn table_step<'b>(
    w: &mut Walk<'b>,
    a: &'b Asset,
    up: bool,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
) -> Vec<(&'b Asset, Edge)> {
    let mine = objects_of(w.idx, a);
    let mut next: Vec<(&Asset, Edge)> = Vec::new();
    for id in &mine {
        for r in rels_of(id) {
            if let Some((b, via)) = reached(w, &r, &mine, up, rels_of) {
                let evidence = r.evidence.iter().take(3).map(|e| e.0.to_string()).collect();
                next.push((b, oriented(up, a, b, via, "compiled", evidence)));
            }
        }
    }
    for b in same_table(w.idx, a, up) {
        next.push((b, oriented(up, a, b, "same_table", "name", vec![])));
    }
    let idx = w.idx;
    for ((from, to), runs) in &w.imported.tables {
        let other = match (up, from == &a.qualified_name, to == &a.qualified_name) {
            (true, false, true) => from,
            (false, true, false) => to,
            _ => continue,
        };
        if let Some(b) = idx.by_qualified_name(other) {
            next.push((
                b,
                oriented(up, a, b, "openlineage", "imported", runs_of(runs)),
            ));
        }
    }
    next.sort_by(|x, y| x.1.cmp(&y.1));
    next
}

fn walk_tables<'b>(
    w: &mut Walk<'b>,
    start: &'b Asset,
    up: bool,
    depth: usize,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
) {
    let mut queue: VecDeque<(&Asset, usize)> = VecDeque::from([(start, 0)]);
    let mut seen: BTreeSet<uuid::Uuid> = BTreeSet::from([start.id]);
    while let Some((a, d)) = queue.pop_front() {
        if d >= depth {
            continue;
        }
        for (b, e) in table_step(w, a, up, rels_of) {
            if !w.node(&b.qualified_name, b, signed(up, d + 1)) {
                return;
            }
            w.edges.insert(e);
            if seen.insert(b.id) {
                queue.push_back((b, d + 1));
            }
        }
    }
}

/// Table-level lineage from `root` (a table, view, routine, mart or code asset; a column's table).
pub fn tables(
    idx: &Index,
    root: &Asset,
    direction: Direction,
    depth: usize,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
    overlays: &Overlays<'_>,
    imported: &Imported,
) -> Graph {
    let depth = depth.clamp(1, MAX_DEPTH);
    let start = if root.asset_type == AssetType::Column {
        idx.main_of(&root.object).unwrap_or(root)
    } else {
        root
    };
    let mut w = walk(idx, overlays, imported);
    w.node(&start.qualified_name, start, 0);
    for &up in sides(direction) {
        walk_tables(&mut w, start, up, depth, rels_of);
    }
    finish(w, &start.qualified_name, Level::Table, direction, depth)
}

/// Where a column walk starts: the column, or a table's column assets and every column of it the edges name (a dbt
/// model's columns are often only known from its `column_lineage`).
fn column_starts(idx: &Index, root: &Asset, edges: &Edges) -> Vec<String> {
    if root.asset_type == AssetType::Column {
        return vec![root.qualified_name.clone()];
    }
    let prefix = format!("{}.", root.qualified_name);
    let named = edges
        .iter()
        .flat_map(|(f, ts)| std::iter::once(f).chain(ts))
        .filter(|n| n.strip_prefix(&prefix).is_some_and(|c| !c.contains('.')))
        .cloned();
    idx.of_object(&root.object)
        .filter(|c| c.asset_type == AssetType::Column)
        .map(|c| c.qualified_name.clone())
        .chain(named)
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
}

/// A column node's table.
fn table_of(idx: &Index, node: &str) -> Option<Asset> {
    let (t, _) = node.rsplit_once('.')?;
    idx.by_qualified_name(t).cloned()
}

/// A column edge, oriented as data moves: a source or script column into bronze is a copy matched by name; a pair
/// only an OpenLineage run reported is imported.
fn column_edge(
    idx: &Index,
    from: String,
    to: String,
    imported: &Imported,
    compiled: &Edges,
) -> Edge {
    let only_imported = !compiled.get(&from).is_some_and(|t| t.contains(&to));
    if only_imported && let Some(runs) = imported.columns.get(&(from.clone(), to.clone())) {
        return Edge {
            from,
            to,
            via: "openlineage",
            origin: "imported",
            evidence: runs_of(runs),
        };
    }
    let layer = |x: &str| table_of(idx, x).map(|t| t.layer);
    let copied = matches!(
        (layer(&from), layer(&to)),
        (Some(Layer::Source | Layer::Script), Some(Layer::Bronze))
    );
    Edge {
        from,
        to,
        via: if copied { "copied" } else { "column_lineage" },
        origin: if copied { "name" } else { "compiled" },
        evidence: vec![],
    }
}

fn walk_columns(
    w: &mut Walk<'_>,
    starts: &[String],
    map: &HashMap<&str, Vec<&str>>,
    compiled: &Edges,
    up: bool,
    depth: usize,
) {
    let mut seen: BTreeSet<String> = starts.iter().cloned().collect();
    let mut queue: VecDeque<(String, usize)> = starts.iter().map(|s| (s.clone(), 0)).collect();
    while let Some((n, d)) = queue.pop_front() {
        if d >= depth {
            continue;
        }
        let mut next: Vec<&str> = map.get(n.as_str()).cloned().unwrap_or_default();
        next.sort_unstable();
        for m in next {
            let Some(t) = table_of(w.idx, m) else {
                w.outside += 1;
                continue;
            };
            if !w.node(m, &t, signed(up, d + 1)) {
                return;
            }
            let (from, to) = if up {
                (m.to_string(), n.clone())
            } else {
                (n.clone(), m.to_string())
            };
            w.edges
                .insert(column_edge(w.idx, from, to, w.imported, compiled));
            if seen.insert(m.to_string()) {
                queue.push_back((m.to_string(), d + 1));
            }
        }
    }
}

/// Column-level lineage over the catalog's column edges, from a column (or every column of a table).
pub fn columns(
    idx: &Index,
    root: &Asset,
    direction: Direction,
    depth: usize,
    edges: &Edges,
    overlays: &Overlays<'_>,
    imported: &Imported,
) -> Graph {
    let depth = depth.clamp(1, MAX_DEPTH);
    let mut down: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut up: HashMap<&str, Vec<&str>> = HashMap::new();
    let pairs = edges
        .iter()
        .flat_map(|(f, ts)| ts.iter().map(move |t| (f.as_str(), t.as_str())))
        .chain(
            imported
                .columns
                .keys()
                .map(|(f, t)| (f.as_str(), t.as_str())),
        );
    for (from, to) in pairs {
        let d = down.entry(from).or_default();
        if !d.contains(&to) {
            d.push(to);
            up.entry(to).or_default().push(from);
        }
    }
    let mut all = edges.clone();
    for (f, t) in imported.columns.keys() {
        all.entry(f.clone()).or_default().insert(t.clone());
    }
    let starts = column_starts(idx, root, &all);
    let mut w = walk(idx, overlays, imported);
    for s in &starts {
        if let Some(t) = table_of(idx, s) {
            w.node(s, &t, 0);
        }
    }
    for &upward in sides(direction) {
        walk_columns(
            &mut w,
            &starts,
            if upward { &up } else { &down },
            edges,
            upward,
            depth,
        );
    }
    finish(w, &root.qualified_name, Level::Column, direction, depth)
}

fn finish(w: Walk<'_>, root: &str, level: Level, direction: Direction, depth: usize) -> Graph {
    let contradictions: Vec<Edge> = w
        .edges
        .iter()
        .filter(|e| e.origin == "imported")
        .filter(|e| {
            w.edges
                .iter()
                .any(|c| c.origin != "imported" && c.from == e.to && c.to == e.from)
        })
        .cloned()
        .collect();
    let mut nodes: Vec<Node> = w.nodes.into_values().collect();
    nodes.sort_by(|a, b| (a.step, &a.name).cmp(&(b.step, &b.name)));
    Graph {
        root: root.to_string(),
        level,
        direction,
        depth,
        nodes,
        edges: w.edges.into_iter().collect(),
        truncated: w.truncated,
        outside: w.outside,
        outside_ids: {
            let mut v: Vec<KirId> = w.outside_ids.into_iter().collect();
            v.sort_by_key(|k| k.0);
            v
        },
        contradictions,
        not_yet: NOT_YET.to_vec(),
    }
}

/// RFC 0320 §4.2 (P7.16): one BI dashboard reading a set of tables, with the charts that do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DashboardOf {
    pub qualified_name: String,
    pub name: String,
    /// The BI tool's own id (the qualified name's last part).
    pub bi_id: Option<i64>,
    pub charts: Vec<String>,
}

/// The dashboards that read `tables` (qualified names): a chart `ReadsFrom` one of a table asset's objects and
/// `FeedsInto` a dashboard (RFC 0319 P7.10). Each dashboard once, ordered by qualified name.
pub fn dashboards_reading(
    idx: &Index,
    tables: &[String],
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
) -> Vec<DashboardOf> {
    let mut out: BTreeMap<String, DashboardOf> = BTreeMap::new();
    for t in tables {
        let Some(a) = idx.by_qualified_name(t) else {
            continue;
        };
        for obj in std::iter::once(a.object).chain(a.also.iter().copied()) {
            for read in rels_of(&obj)
                .iter()
                .filter(|r| is(&r.kind, "ReadsFrom") && r.to == obj)
            {
                let chart = read.from;
                let Some(chart_asset) = idx
                    .of_object(&chart)
                    .find(|x| x.asset_type == AssetType::Chart)
                else {
                    continue;
                };
                for feed in rels_of(&chart)
                    .iter()
                    .filter(|r| is(&r.kind, "FeedsInto") && r.from == chart)
                {
                    for d in idx
                        .of_object(&feed.to)
                        .filter(|x| x.asset_type == AssetType::Dashboard)
                    {
                        let e =
                            out.entry(d.qualified_name.clone())
                                .or_insert_with(|| DashboardOf {
                                    qualified_name: d.qualified_name.clone(),
                                    name: d.name.clone(),
                                    bi_id: d
                                        .qualified_name
                                        .rsplit('/')
                                        .next()
                                        .and_then(|x| x.parse().ok()),
                                    charts: vec![],
                                });
                        if !e.charts.contains(&chart_asset.name) {
                            e.charts.push(chart_asset.name.clone());
                        }
                    }
                }
            }
        }
    }
    out.into_values().collect()
}
