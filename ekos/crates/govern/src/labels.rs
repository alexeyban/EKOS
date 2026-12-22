//! Sensitivity labels (RFC 0316 §4): what kind of data a column holds, proposed from evidence, applied at once
//! (the conservative rule of RFC 0157: a personal-data label is masked and shown before anyone confirms it),
//! confirmed or downgraded only by a person, and propagated downstream along column lineage. A label never leaves
//! a column without a recorded reason: an exception (a mask chosen in the review, a person's downgrade) is kept and
//! shown, and propagation stops there.
//!
//! A column is named `<table's qualified name>.<column>` (a node), whether or not the column is an asset of its
//! own: bronze tables list no columns, yet carry the source's.

use crate::assets::{AssetType, Index, Layer};
use ekos_kir::{KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use uuid::Uuid;

pub const KIND: &str = "GovernLabel";

/// One label of the taxonomy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LabelDef {
    pub name: &'static str,
    pub family: &'static str,
    /// `confidential` or `restricted` (the four levels of RFC 0296: public, internal, confidential, restricted).
    pub level: &'static str,
}

/// The shipped taxonomy (G7): personal data, financial, credentials. The names are the PII review's classes
/// (`ekos_common::pii::PiiClass`, snake case); a test holds the two equal, so no class is ever left without a label.
pub const TAXONOMY: &[LabelDef] = &[
    LabelDef {
        name: "email",
        family: "personal",
        level: "confidential",
    },
    LabelDef {
        name: "phone",
        family: "personal",
        level: "confidential",
    },
    LabelDef {
        name: "postal_address",
        family: "personal",
        level: "confidential",
    },
    LabelDef {
        name: "person_name",
        family: "personal",
        level: "confidential",
    },
    LabelDef {
        name: "date_of_birth",
        family: "personal",
        level: "confidential",
    },
    LabelDef {
        name: "national_id",
        family: "personal",
        level: "restricted",
    },
    LabelDef {
        name: "payment_card",
        family: "financial",
        level: "restricted",
    },
    LabelDef {
        name: "bank_account",
        family: "financial",
        level: "restricted",
    },
    LabelDef {
        name: "credential",
        family: "credentials",
        level: "restricted",
    },
    LabelDef {
        name: "ip_address",
        family: "personal",
        level: "confidential",
    },
    // Named like personal data, kind unknown (`ekos_common::pii::PiiClass::Unspecified`): treated as personal.
    LabelDef {
        name: "unspecified",
        family: "personal",
        level: "confidential",
    },
];

pub fn def(name: &str) -> Option<&'static LabelDef> {
    TAXONOMY.iter().find(|d| d.name == name)
}

/// A proposal from evidence: the PII review's item for a source column (RFC 0213), with the person's decision when
/// there is one (`{"pii": "confirm", "mask": "hash"}`, `{"pii": "reject"}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// The source table's bare name and the column, as the review names them.
    pub table: String,
    pub column: String,
    pub label: String,
    /// `column_name`, `data_pattern`, `code`.
    pub basis: String,
    pub decision: Option<serde_json::Value>,
}

/// A person's own decision on one label of one column (`GovernLabel`): confirm it, or downgrade it with a reason
/// (a mask outside EKOS, a hashed copy, an aggregate the policy allows).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub node: String,
    pub label: String,
    /// `confirmed` or `downgraded`.
    pub state: String,
    pub reason: String,
    pub by: String,
    pub at: String,
}

impl Decision {
    pub fn id(node: &str, label: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/label/{node}/{label}").as_bytes(),
        ))
    }
    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(
            format!("{} {}", self.label, self.node),
            ObjectKind::Custom(KIND.into()),
        );
        o.id = Self::id(&self.node, &self.label);
        if let Ok(serde_json::Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().collect();
        }
        o
    }
    pub fn from_object(o: &KirObject) -> Option<Decision> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == KIND) {
            return None;
        }
        serde_json::from_value(serde_json::Value::Object(
            o.properties.clone().into_iter().collect(),
        ))
        .ok()
    }
}

/// The newest decision per (column, label).
pub fn latest(objects: &[KirObject]) -> Vec<Decision> {
    let mut by_id: HashMap<KirId, &KirObject> = HashMap::new();
    for o in objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == KIND))
    {
        if by_id
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            by_id.insert(o.id, o);
        }
    }
    let mut out: Vec<Decision> = by_id
        .values()
        .filter_map(|o| Decision::from_object(o))
        .collect();
    out.sort_by(|a, b| (&a.node, &a.label).cmp(&(&b.node, &b.label)));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Proposed from evidence and applied at once: masked and shown before anyone confirms.
    Applied,
    Confirmed,
    /// Taken off by a person, with the reason; propagation stops here.
    Downgraded,
}

/// One label on one column.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Placed {
    pub node: String,
    pub label: String,
    pub level: String,
    pub state: State,
    /// `own` (evidence on this table), else `propagated`.
    pub origin: String,
    /// Where it came from: the evidence's basis, or the path of columns from the labelled source.
    pub basis: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// Who decided and why, for a confirmed or downgraded label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
}

/// Where propagation stopped, and why: the label is kept on the column with the exception.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Exception {
    pub node: String,
    pub label: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    pub labels: Vec<Placed>,
    pub exceptions: Vec<Exception>,
    /// Review items whose class is no label of the taxonomy.
    pub unknown_classes: BTreeMap<String, usize>,
}

/// Column-to-column edges, upstream → downstream, from the same table's other layers and from `column_lineage`.
pub type Edges = BTreeMap<String, BTreeSet<String>>;

fn bare(name: &str) -> String {
    name.rsplit('.')
        .next()
        .unwrap_or(name)
        .trim_matches('"')
        .trim_matches('`')
        .to_lowercase()
}

/// The same source table in its source and script layers: where review evidence (named by bare table) lands.
fn source_tables<'a>(idx: &'a Index, table: &str) -> Vec<&'a crate::assets::Asset> {
    let t = table.to_lowercase();
    let mut v: Vec<&crate::assets::Asset> = idx
        .assets
        .iter()
        .filter(|a| {
            matches!(a.asset_type, AssetType::Table | AssetType::View)
                && matches!(a.layer, Layer::Source | Layer::Script)
                && bare(&a.name) == t
        })
        .collect();
    // The live table first: a path shown to a reader starts at the source system when there is one.
    v.sort_by(|a, b| (&a.layer, &a.qualified_name).cmp(&(&b.layer, &b.qualified_name)));
    v
}

/// Edges a table's bronze copy adds: every column of a source or script table to the same column of the bronze
/// table with the same bare name (bronze loads the source as it is).
pub fn bronze_edges(idx: &Index) -> Edges {
    let mut edges = Edges::new();
    let bronze: Vec<&crate::assets::Asset> = idx
        .assets
        .iter()
        .filter(|a| a.layer == Layer::Bronze && a.asset_type == AssetType::Table)
        .collect();
    for b in bronze {
        for s in source_tables(idx, &bare(&b.name)) {
            for c in idx
                .of_object(&s.object)
                .filter(|c| c.asset_type == AssetType::Column)
            {
                edges
                    .entry(format!("{}.{}", s.qualified_name, c.name))
                    .or_default()
                    .insert(format!("{}.{}", b.qualified_name, c.name));
            }
        }
    }
    edges
}

/// Edges from dbt models' `column_lineage` (`column → [upstream table, upstream column]`): the upstream table is a
/// model of that name (silver, gold) or a dbt source table (bronze).
pub fn lineage_edges(idx: &Index, objects: &[&KirObject]) -> Edges {
    let mut by_name: HashMap<String, Vec<&crate::assets::Asset>> = HashMap::new();
    for a in idx.assets.iter().filter(|a| {
        a.asset_type == AssetType::Table
            && matches!(a.layer, Layer::Bronze | Layer::Silver | Layer::Gold)
    }) {
        by_name.entry(bare(&a.name)).or_default().push(a);
    }
    let mut edges = Edges::new();
    for o in objects {
        let Some(serde_json::Value::Object(cl)) = o.properties.get("column_lineage") else {
            continue;
        };
        let Some(me) = idx.main_of(&o.id) else {
            continue;
        };
        for (col, up) in cl {
            let (Some(t), Some(c)) = (
                up.get(0).and_then(serde_json::Value::as_str),
                up.get(1).and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            // A model reads models first, then sources.
            let candidates = by_name.get(&bare(t)).cloned().unwrap_or_default();
            let from = candidates
                .iter()
                .find(|a| a.layer != Layer::Bronze)
                .or_else(|| candidates.first());
            if let Some(f) = from {
                edges
                    .entry(format!("{}.{}", f.qualified_name, c.to_lowercase()))
                    .or_default()
                    .insert(format!("{}.{}", me.qualified_name, col.to_lowercase()));
            }
        }
    }
    edges
}

/// The label view: evidence placed on its source columns, decisions applied, propagated downstream along `edges`.
pub fn compute(idx: &Index, evidence: &[Evidence], edges: &Edges, decisions: &[Decision]) -> View {
    let mut view = View::default();
    let decided: HashMap<(&str, &str), &Decision> = decisions
        .iter()
        .map(|d| ((d.node.as_str(), d.label.as_str()), d))
        .collect();
    let mut placed: BTreeMap<(String, String), Placed> = BTreeMap::new();
    let mut queue = Queue::new();

    for e in evidence {
        let Some(d) = def(&e.label) else {
            *view.unknown_classes.entry(e.label.clone()).or_default() += 1;
            continue;
        };
        let review = e.decision.as_ref();
        let rejected = review
            .and_then(|v| v.get("pii"))
            .and_then(serde_json::Value::as_str)
            == Some("reject");
        let confirmed = review
            .and_then(|v| v.get("pii"))
            .and_then(serde_json::Value::as_str)
            == Some("confirm");
        let mask = review
            .and_then(|v| v.get("mask"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        for t in source_tables(idx, &e.table) {
            let node = format!("{}.{}", t.qualified_name, e.column.to_lowercase());
            let mut p = Placed {
                node: node.clone(),
                label: d.name.into(),
                level: d.level.into(),
                state: if rejected {
                    State::Downgraded
                } else if confirmed {
                    State::Confirmed
                } else {
                    State::Applied
                },
                origin: "own".into(),
                basis: e.basis.clone(),
                path: vec![],
                decided: (rejected || confirmed).then(|| "the PII review".to_string()),
            };
            apply_decision(&mut p, &decided);
            if p.state == State::Downgraded {
                view.exceptions.push(Exception {
                    node: node.clone(),
                    label: p.label.clone(),
                    reason: p.decided.clone().unwrap_or_default(),
                });
            } else {
                queue.push_back((
                    node.clone(),
                    d.name.to_string(),
                    vec![node.clone()],
                    mask.clone(),
                ));
            }
            placed.insert((node, d.name.into()), p);
        }
    }

    walk(&mut placed, &mut view, queue, edges, &decided);
    view.labels = placed.into_values().collect();
    view.exceptions
        .sort_by(|a, b| (&a.node, &a.label).cmp(&(&b.node, &b.label)));
    view
}

type Queue = VecDeque<(String, String, Vec<String>, Option<String>)>;

/// Propagation: from each queued (column, label, path, mask) along `edges`, every column downstream gets the label
/// unless it already has it; a mask or a downgrade there is recorded as an exception and the walk stops.
fn walk(
    placed: &mut BTreeMap<(String, String), Placed>,
    view: &mut View,
    mut queue: Queue,
    edges: &Edges,
    decided: &HashMap<(&str, &str), &Decision>,
) {
    while let Some((node, label, path, mask)) = queue.pop_front() {
        for next in edges.get(&node).into_iter().flatten() {
            let key = (next.clone(), label.clone());
            if placed.contains_key(&key) {
                continue;
            }
            let mut path = path.clone();
            path.push(next.clone());
            let level = def(&label).map_or("confidential", |d| d.level);
            let mut p = Placed {
                node: next.clone(),
                label: label.clone(),
                level: level.into(),
                state: State::Applied,
                origin: "propagated".into(),
                basis: "column lineage".into(),
                path: path.clone(),
                decided: None,
            };
            apply_decision(&mut p, decided);
            // A mask chosen in the review is applied where silver is built (RFC 0193): the label is kept there,
            // with the exception, and goes no further.
            let masked_here = mask.is_some() && next.starts_with("lakehouse/silver/");
            if masked_here {
                view.exceptions.push(Exception {
                    node: next.clone(),
                    label: label.clone(),
                    reason: format!(
                        "masked ({}) as decided in the PII review",
                        mask.clone().unwrap_or_default()
                    ),
                });
            } else if p.state == State::Downgraded {
                view.exceptions.push(Exception {
                    node: next.clone(),
                    label: label.clone(),
                    reason: p.decided.clone().unwrap_or_default(),
                });
            } else {
                queue.push_back((next.clone(), label.clone(), path, mask.clone()));
            }
            placed.insert(key, p);
        }
    }
}

/// Propagation of one label from one column, as `compute` does after placing evidence (for tests and for a label
/// a person adds by hand).
pub fn propagate(
    _idx: &Index,
    edges: &Edges,
    decisions: &[Decision],
    root: &str,
    label: &str,
) -> View {
    let decided: HashMap<(&str, &str), &Decision> = decisions
        .iter()
        .map(|d| ((d.node.as_str(), d.label.as_str()), d))
        .collect();
    let mut view = View::default();
    let mut placed: BTreeMap<(String, String), Placed> = BTreeMap::new();
    let level = def(label).map_or("confidential", |d| d.level);
    placed.insert(
        (root.to_string(), label.to_string()),
        Placed {
            node: root.into(),
            label: label.into(),
            level: level.into(),
            state: State::Applied,
            origin: "own".into(),
            basis: "seed".into(),
            path: vec![],
            decided: None,
        },
    );
    let mut queue = Queue::new();
    queue.push_back((
        root.to_string(),
        label.to_string(),
        vec![root.to_string()],
        None,
    ));
    walk(&mut placed, &mut view, queue, edges, &decided);
    view.labels = placed.into_values().collect();
    view
}

fn apply_decision(p: &mut Placed, decided: &HashMap<(&str, &str), &Decision>) {
    if let Some(d) = decided.get(&(p.node.as_str(), p.label.as_str())) {
        p.state = if d.state == "downgraded" {
            State::Downgraded
        } else {
            State::Confirmed
        };
        p.decided = Some(format!("{} by {} on {}: {}", d.state, d.by, d.at, d.reason));
    }
}

/// The labels of one asset: a column's own; a table's, every labelled column of it.
pub fn of_asset<'a>(view: &'a View, idx: &Index, qualified_name: &str) -> Vec<&'a Placed> {
    let column = idx
        .by_qualified_name(qualified_name)
        .is_some_and(|a| a.asset_type == AssetType::Column);
    view.labels
        .iter()
        .filter(|p| {
            if column {
                p.node == qualified_name
            } else {
                p.node
                    .rsplit_once('.')
                    .is_some_and(|(t, _)| t == qualified_name)
            }
        })
        .collect()
}
