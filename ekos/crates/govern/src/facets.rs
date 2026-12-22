//! An asset's page (RFC 0315 §3.2): the facets every asset has, computed on read from current objects. This
//! module builds what exists today: identity, description with its source, columns, lineage around the asset,
//! the review items and sign-offs that cover it, and its evidence. Owner, domain, terms, labels, quality and
//! policies arrive with their objects (P6.5–P6.8, P6.17) and are listed in `not_yet` until then, so a reader
//! never mistakes an empty list for "none".

use crate::assets::is;
use crate::assets::{Asset, AssetType, Index, Layer, columns};
use ekos_kir::{KirId, KirObject, KirRelationship};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// How many neighbours a lineage list shows; the total is always given.
pub const LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Described {
    pub text: String,
    /// `source comment`, `documentation`, `generated`: author text first (RFC 0146/0169).
    pub source: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ColumnFacet {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Review items about this column (the PII subject today).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<ReviewItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Neighbour {
    /// The asset at the other end, or the object when it is no asset (a transformation step).
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<uuid::Uuid>,
    pub kind: String,
    /// The relationship that says so: `depends_on`, `feeds_into`, `written_by`, `read_by`, `references`.
    pub via: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Lineage {
    pub upstream: Vec<Neighbour>,
    pub upstream_total: usize,
    pub downstream: Vec<Neighbour>,
    pub downstream_total: usize,
    pub references: Vec<Neighbour>,
    pub references_total: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReviewItem {
    pub subject: String,
    pub item: String,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub proposed: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub decision: Value,
    /// What the item says (the PII class and its basis, the scope class, …).
    pub facts: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SignOff {
    pub subject: String,
    /// `none`, `valid` or `stale`, recomputed by the review on every read (RFC 0213).
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_at: Option<String>,
    pub decided: u64,
    pub items: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Page {
    pub asset: Asset,
    pub description: Vec<Described>,
    /// Facts the object states that a reader wants: rows, dialect, materialisation, primary key.
    pub about: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ColumnFacet>,
    pub lineage: Lineage,
    /// Its governance domain, owners and stewards (RFC 0315 §4); `None` when no domain's rules take it.
    pub domain: Option<crate::domains::DomainFacet>,
    /// Glossary terms linked to it, or to its table for a column (RFC 0316 §2.2).
    pub terms: Vec<TermFacet>,
    /// Sensitivity labels: a column's own, or every labelled column of a table (RFC 0316 §4).
    pub labels: Vec<crate::labels::Placed>,
    /// Quality: the score computed from the rules' last results, each rule, the trend (RFC 0318 §3).
    pub quality: Option<crate::quality::Facet>,
    /// The same table in its other layers (source, script, bronze, silver), matched by name: unconfirmed, as
    /// identity hypotheses are (RFC 0029). Lineage, code reads and writes, and review often sit on another layer's
    /// asset: code links to the table its scripts declare, not to the live copy.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<Neighbour>,
    pub review: Vec<ReviewItem>,
    /// Sign-off of each review subject that covers this asset, valid or not.
    pub approvals: Vec<SignOff>,
    pub evidence: Vec<KirId>,
    /// Facets whose objects are not built yet, by subtask.
    pub not_yet: Vec<&'static str>,
}

const ABOUT: &[&str] = &[
    "num_rows",
    "dialect",
    "materialized",
    "primary_key",
    "dbt_project",
    "dbt_adapter",
    "source_path",
    "database",
    "owner",
    "engine",
    "family",
];

const NOT_YET: &[&str] = &["policies (P6.17)"];

fn described(o: &KirObject) -> Vec<Described> {
    let mut out = Vec::new();
    for (k, source) in [
        ("description", "source comment"),
        ("doc_description", "documentation"),
        ("ai_overview", "generated"),
    ] {
        if let Some(t) = o
            .properties
            .get(k)
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
        {
            out.push(Described {
                text: t.to_string(),
                source,
            });
        }
    }
    out
}

fn column_facets(o: &KirObject) -> Vec<ColumnFacet> {
    let Some(Value::Array(cs)) = o.properties.get("columns") else {
        return vec![];
    };
    let names = columns(o);
    cs.iter()
        .zip(names)
        .map(|(c, name)| ColumnFacet {
            name,
            data_type: c
                .get("data_type")
                .or_else(|| c.get("type"))
                .and_then(Value::as_str)
                .map(str::to_string),
            description: c
                .get("description")
                .or_else(|| c.get("comment"))
                .and_then(Value::as_str)
                .map(str::to_string),
            review: vec![],
        })
        .collect()
}

/// The review state (`<state>/review/state.json`, RFC 0213) as items and sign-offs for one asset. Review items
/// name source tables and columns bare (`table:<name>`, `column:<table>.<column>`): they describe the source
/// model, so they attach to source and script assets only, never to a lakehouse copy.
fn review_for(
    a: &Asset,
    review: Option<&Value>,
) -> (
    Vec<ReviewItem>,
    BTreeMap<String, Vec<ReviewItem>>,
    Vec<SignOff>,
) {
    let (mut own, mut cols, mut signoffs) = (
        Vec::new(),
        BTreeMap::<String, Vec<ReviewItem>>::new(),
        Vec::new(),
    );
    let Some(r) = review else {
        return (own, cols, signoffs);
    };
    if !matches!(a.layer, Layer::Source | Layer::Script)
        || !matches!(a.asset_type, AssetType::Table | AssetType::View)
    {
        return (own, cols, signoffs);
    }
    let table_key = format!("table:{}", a.name);
    let col_prefix = format!("column:{}.", a.name);
    let mut subjects = BTreeSet::new();
    if let Some(Value::Object(items)) = r.get("items") {
        for (subject, list) in items {
            for i in list.as_array().into_iter().flatten() {
                let id = i.get("id").and_then(Value::as_str).unwrap_or_default();
                let item = || ReviewItem {
                    subject: subject.clone(),
                    item: id.to_string(),
                    proposed: i.get("proposed").cloned().unwrap_or(Value::Null),
                    decision: i.get("decision").cloned().unwrap_or(Value::Null),
                    facts: i.get("facts").cloned().unwrap_or(Value::Null),
                };
                if id == table_key {
                    own.push(item());
                    subjects.insert(subject.clone());
                } else if let Some(c) = id.strip_prefix(&col_prefix) {
                    cols.entry(c.to_string()).or_default().push(item());
                    subjects.insert(subject.clone());
                }
            }
        }
    }
    for s in r
        .get("statuses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let subject = s.get("subject").and_then(Value::as_str).unwrap_or_default();
        if !subjects.contains(subject) {
            continue;
        }
        let so = s.get("signoff").cloned().unwrap_or(Value::Null);
        let txt = |k: &str| so.get(k).and_then(Value::as_str).map(str::to_string);
        signoffs.push(SignOff {
            subject: subject.to_string(),
            state: txt("state").unwrap_or_else(|| "none".into()),
            signed_by: txt("signed_by"),
            signed_at: txt("signed_at"),
            decided: s.get("decided").and_then(Value::as_u64).unwrap_or(0),
            items: s.get("items").and_then(Value::as_u64).unwrap_or(0),
        });
    }
    (own, cols, signoffs)
}

/// The name and kind of an object that is no asset (a transformation step), looked up by id.
pub type NameOf<'a> = &'a dyn Fn(&KirId) -> Option<(String, String)>;

fn neighbour(idx: &Index, name_of: NameOf<'_>, id: &KirId, via: &'static str) -> Option<Neighbour> {
    if let Some(a) = idx.main_of(id) {
        return Some(Neighbour {
            name: a.qualified_name.clone(),
            asset: Some(a.id),
            kind: a.asset_type.name().into(),
            via,
        });
    }
    name_of(id).map(|(name, kind)| Neighbour {
        name,
        asset: None,
        kind,
        via,
    })
}

#[derive(Clone, Copy)]
enum Side {
    Up,
    Down,
    Refs,
}

/// Which list an edge of this asset goes in, and how it is known: `out` when the asset is the edge's source.
/// `DependsOn` points at what is needed, `FeedsInto` at what is fed, `WritesTo` / `ReadsFrom` from the code.
/// Where an edge goes, and the word that says how it is known.
type Placed = (Side, &'static str);

const EDGES: &[(&str, Placed, Placed)] = &[
    (
        "DependsOn",
        (Side::Up, "depends_on"),
        (Side::Down, "depends_on"),
    ),
    (
        "FeedsInto",
        (Side::Down, "feeds_into"),
        (Side::Up, "feeds_into"),
    ),
    (
        "WritesTo",
        (Side::Up, "reads_or_writes"),
        (Side::Up, "written_by"),
    ),
    (
        "ReadsFrom",
        (Side::Up, "reads_or_writes"),
        (Side::Down, "read_by"),
    ),
    (
        "ForeignKey",
        (Side::Refs, "references"),
        (Side::Refs, "references"),
    ),
];

fn side(r: &KirRelationship, out: bool) -> Option<Placed> {
    EDGES
        .iter()
        .find(|(k, _, _)| is(&r.kind, k))
        .map(|(_, o, i)| if out { *o } else { *i })
}

fn lineage(idx: &Index, name_of: NameOf<'_>, rels: &[KirRelationship], mine: &[KirId]) -> Lineage {
    let mut sets: [BTreeSet<Neighbour>; 3] = Default::default();
    for r in rels {
        let (out, inn) = (mine.contains(&r.from), mine.contains(&r.to));
        if out == inn {
            continue; // not this asset's, or between its own objects
        }
        let other = if out { &r.to } else { &r.from };
        if let Some((s, via)) = side(r, out)
            && let Some(n) = neighbour(idx, name_of, other, via)
        {
            sets[s as usize].insert(n);
        }
    }
    let [up, down, refs] = sets;
    let cut = |s: BTreeSet<Neighbour>| -> (usize, Vec<Neighbour>) {
        (s.len(), s.into_iter().take(LIMIT).collect())
    };
    let ((ut, u), (dt, d), (rt, rf)) = (cut(up), cut(down), cut(refs));
    Lineage {
        upstream: u,
        upstream_total: ut,
        downstream: d,
        downstream_total: dt,
        references: rf,
        references_total: rt,
    }
}

/// Tables and views of other layers with this one's name: source, script and bronze name the source table alike.
pub fn same_name(idx: &Index, a: &Asset) -> Vec<Neighbour> {
    if !matches!(a.asset_type, AssetType::Table | AssetType::View)
        || !matches!(a.layer, Layer::Source | Layer::Script | Layer::Bronze)
    {
        return vec![];
    }
    let mut out: Vec<Neighbour> = idx
        .assets
        .iter()
        .filter(|b| {
            b.id != a.id
                && b.asset_type == a.asset_type
                && b.name == a.name
                && matches!(b.layer, Layer::Source | Layer::Script | Layer::Bronze)
        })
        .map(|b| Neighbour {
            name: b.qualified_name.clone(),
            asset: Some(b.id),
            kind: b.asset_type.name().into(),
            via: "same_name",
        })
        .collect();
    out.sort();
    out
}

/// The page of one asset. `object` is the object behind it, `rels` every relationship of it and of its `also`
/// objects, `name_of` names other objects, `review` is the review state when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TermFacet {
    /// `<domain>/<name>`.
    pub term: String,
    pub status: crate::glossary::Status,
    pub definition: String,
    /// How the link was made (`concept`, `person`).
    pub how: String,
}

/// What a page is built from, besides the index and the asset.
pub struct PageInput<'a> {
    /// The object behind the asset.
    pub object: Option<&'a KirObject>,
    /// Every relationship of it and of its `also` objects.
    pub rels: &'a [KirRelationship],
    pub name_of: NameOf<'a>,
    /// The review state, when there is one.
    pub review: Option<&'a Value>,
    pub elsewhere: Vec<Neighbour>,
    pub domain: Option<crate::domains::DomainFacet>,
    pub terms: Vec<TermFacet>,
    pub labels: Vec<crate::labels::Placed>,
    /// Quality: the score computed from the rules' last results, each rule, the trend (RFC 0318 §3).
    pub quality: Option<crate::quality::Facet>,
}

pub fn page(idx: &Index, a: &Asset, input: PageInput<'_>) -> Page {
    let PageInput {
        object,
        rels,
        name_of,
        review,
        elsewhere,
        domain,
        terms,
        labels,
        quality,
    } = input;
    let o = object;
    // A column's review items are its table's, narrowed to it.
    let reviewed = if a.asset_type == AssetType::Column {
        idx.main_of(&a.object).unwrap_or(a)
    } else {
        a
    };
    let (own_review, col_review, approvals) = review_for(reviewed, review);
    let mut cols = match (a.asset_type, o) {
        (AssetType::Table | AssetType::View, Some(o)) => column_facets(o),
        _ => vec![],
    };
    for c in &mut cols {
        if let Some(items) = col_review.get(&c.name) {
            c.review = items.clone();
        }
    }
    let about = o
        .map(|o| {
            ABOUT
                .iter()
                .filter_map(|k| o.properties.get(*k).map(|v| (k.to_string(), v.clone())))
                .collect()
        })
        .unwrap_or_default();
    // A column's page: its table's facts narrowed to it.
    if a.asset_type == AssetType::Column {
        let col = o
            .map(column_facets)
            .unwrap_or_default()
            .into_iter()
            .find(|c| c.name == a.name);
        let description = col
            .as_ref()
            .and_then(|c| c.description.clone())
            .map(|t| {
                vec![Described {
                    text: t,
                    source: "source comment",
                }]
            })
            .unwrap_or_default();
        return Page {
            asset: a.clone(),
            description,
            about,
            columns: col
                .map(|mut c| {
                    c.review = col_review.get(&a.name).cloned().unwrap_or_default();
                    c
                })
                .into_iter()
                .collect(),
            lineage: Lineage::default(),
            domain,
            terms,
            labels,
            quality,
            elsewhere,
            review: col_review.get(&a.name).cloned().unwrap_or_default(),
            approvals,
            evidence: o.map(|o| o.evidence.clone()).unwrap_or_default(),
            not_yet: NOT_YET.to_vec(),
        };
    }
    Page {
        asset: a.clone(),
        description: o.map(described).unwrap_or_default(),
        about,
        columns: cols,
        lineage: if a.asset_type == AssetType::System {
            Lineage::default()
        } else {
            let mine: Vec<KirId> = std::iter::once(a.object)
                .chain(a.also.iter().copied())
                .collect();
            lineage(idx, name_of, rels, &mine)
        },
        domain,
        terms,
        labels,
        quality,
        elsewhere,
        review: own_review,
        approvals,
        evidence: o.map(|o| o.evidence.clone()).unwrap_or_default(),
        not_yet: NOT_YET.to_vec(),
    }
}
