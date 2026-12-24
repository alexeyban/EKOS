//! RFC 0318 §5 (P6.17): the policy compiler. Approved, unexpired policies and the catalog's labels become one
//! document every enforcement point reads: which tables carry which labelled columns, and what each group is granted
//! on which tables — a row filter, and per label or column how it is shown. Pure over the catalog's parts.
//!
//! **Deny by default.** A labelled column is masked (`null`) for every reader unless a policy granting that reader
//! the table names the label or the column with a kinder mask. The document says what is labelled and what is
//! granted; each enforcement point applies [`resolve`] for the role in front of it, so the rule is one function.

use crate::assets::{AssetType, Index};
use crate::domains::Place;
use crate::labels::{Placed, State};
use crate::policies::{GranteeKind, Policy, PolicyStatus, TargetKind};
use crate::products::Product;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const VERSION: u32 = 1;

/// How a column is shown, kindest last: the order [`resolve`] takes the kindest grant by.
pub const MASKS: &[&str] = &["null", "hash", "partial", "none"];

fn kindness(mask: &str) -> usize {
    MASKS.iter().position(|m| *m == mask).unwrap_or(0)
}

/// One grant to a group, over the tables (qualified names) its policy's target reaches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub policy: String,
    /// A group (an OIDC group) or a console role; enforcement points name their roles after these.
    pub group: String,
    pub tables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_filter: Option<String>,
    /// Label or column → `null`, `hash`, `partial` or `none`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub masks: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_group_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
}

/// What the compiler read and decided.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compiled {
    pub version: u32,
    /// The day the policies were read as of (expiry is decided against it).
    pub today: String,
    /// Table → column → its labels (applied or confirmed; a downgraded label is not one).
    pub labelled: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub grants: Vec<Grant>,
    /// Policies not compiled, each with why (draft, changed, expired, withdrawn, a person, a target that reaches
    /// nothing).
    pub skipped: Vec<String>,
}

/// The table (qualified name) and column of a label's node `<table qualified name>.<column>`.
fn split_node<'a>(node: &'a str, tables: &BTreeSet<&str>) -> Option<(&'a str, &'a str)> {
    let mut at = node.len();
    while let Some(i) = node[..at].rfind('.') {
        if tables.contains(&node[..i]) {
            return Some((&node[..i], &node[i + 1..]));
        }
        at = i;
    }
    None
}

/// The tables a policy's target reaches.
fn targets(
    p: &Policy,
    index: &Index,
    products: &[Product],
    places: &HashMap<uuid::Uuid, Place>,
    labelled: &BTreeMap<String, BTreeMap<String, Vec<String>>>,
) -> Vec<String> {
    let is_table = |t: AssetType| matches!(t, AssetType::Table | AssetType::View | AssetType::Mart);
    let mut out: BTreeSet<String> = BTreeSet::new();
    match p.on.kind {
        TargetKind::Product => {
            if let Some(prod) = products.iter().find(|x| x.name == p.on.name) {
                out.extend(prod.tables.iter().cloned());
            }
        }
        TargetKind::Asset => {
            if let Some(a) = index.by_qualified_name(&p.on.name) {
                if is_table(a.asset_type) {
                    out.insert(a.qualified_name.clone());
                } else if a.asset_type == AssetType::Column
                    && let Some(t) = index.main_of(&a.object)
                {
                    out.insert(t.qualified_name.clone());
                }
            }
        }
        TargetKind::Label => {
            for (t, cols) in labelled {
                if cols.values().any(|ls| ls.contains(&p.on.name)) {
                    out.insert(t.clone());
                }
            }
        }
        TargetKind::Domain => {
            for a in index.assets.iter().filter(|a| is_table(a.asset_type)) {
                if places.get(&a.id).is_some_and(|pl| pl.domain == p.on.name) {
                    out.insert(a.qualified_name.clone());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Compile the catalog's policies as of `today` (`YYYY-MM-DD`).
pub fn compile(
    policies: &[Policy],
    labels: &[Placed],
    index: &Index,
    products: &[Product],
    places: &HashMap<uuid::Uuid, Place>,
    today: &str,
) -> Compiled {
    let tables: BTreeSet<&str> = index
        .assets
        .iter()
        .filter(|a| a.asset_type != AssetType::Column)
        .map(|a| a.qualified_name.as_str())
        .collect();
    let mut labelled: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for p in labels.iter().filter(|p| p.state != State::Downgraded) {
        let Some((table, column)) = split_node(&p.node, &tables) else {
            continue;
        };
        let ls = labelled
            .entry(table.to_string())
            .or_default()
            .entry(column.to_string())
            .or_default();
        if !ls.contains(&p.label) {
            ls.push(p.label.clone());
            ls.sort();
        }
    }
    let mut grants = vec![];
    let mut skipped = vec![];
    let mut ordered: Vec<&Policy> = policies.iter().collect();
    ordered.sort_by(|a, b| a.name.cmp(&b.name));
    for p in ordered {
        let status = p.status(today);
        if status != PolicyStatus::Approved {
            skipped.push(format!(
                "{}: {}",
                p.name,
                format!("{status:?}").to_lowercase()
            ));
            continue;
        }
        if !p.grant.iter().any(|g| g == "read") {
            skipped.push(format!("{}: grants no read", p.name));
            continue;
        }
        if p.to.kind == GranteeKind::Person {
            skipped.push(format!(
                "{}: granted to a person, which no enforcement point has a role for",
                p.name
            ));
            continue;
        }
        let reached = targets(p, index, products, places, &labelled);
        if reached.is_empty() {
            skipped.push(format!("{}: {} reaches no table", p.name, p.on.text()));
            continue;
        }
        grants.push(Grant {
            policy: p.name.clone(),
            group: p.to.name.clone(),
            tables: reached,
            row_filter: p.row_filter.clone().filter(|f| !f.trim().is_empty()),
            masks: p.mask.clone(),
            min_group_size: p.min_group_size,
            expires: p.expires.clone(),
        });
    }
    Compiled {
        version: VERSION,
        today: today.to_string(),
        labelled,
        grants,
        skipped,
    }
}

/// What one role sees of one table: its row filter (`None`: every row) and each labelled column's mask. A column not
/// in `masks` is shown as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub row_filter: Option<String>,
    pub masks: BTreeMap<String, String>,
    pub policies: Vec<String>,
}

impl Rule {
    pub fn is_open(&self) -> bool {
        self.row_filter.is_none() && self.masks.is_empty()
    }
}

/// RFC 0318 §5: the one rule every enforcement point applies, for `role` reading `table` (keys as the document
/// holds them).
/// - Rows: no grant on the table, or one grant without a filter → every row; otherwise the rows any grant's filter
///   admits (`(f1) OR (f2)`).
/// - Columns: a labelled column is masked `null` unless a grant on the table names the column, or one of its labels,
///   with a kinder mask; the kindest named wins. `none` shows it.
pub fn resolve(
    labelled: &BTreeMap<String, BTreeMap<String, Vec<String>>>,
    grants: &[Grant],
    role: &str,
    table: &str,
) -> Rule {
    let mine: Vec<&Grant> = grants
        .iter()
        .filter(|g| g.group == role && g.tables.iter().any(|t| t == table))
        .collect();
    let row_filter = if mine.is_empty() || mine.iter().any(|g| g.row_filter.is_none()) {
        None
    } else {
        let parts: Vec<String> = mine
            .iter()
            .filter_map(|g| g.row_filter.as_ref())
            .map(|f| format!("({f})"))
            .collect();
        Some(parts.join(" OR "))
    };
    let mut masks = BTreeMap::new();
    for (column, labels) in labelled.get(table).into_iter().flatten() {
        let named = mine.iter().flat_map(|g| {
            std::iter::once(column.as_str())
                .chain(labels.iter().map(String::as_str))
                .filter_map(|k| g.masks.get(k))
        });
        let kindest = named
            .max_by_key(|m| kindness(m))
            .map(String::as_str)
            .unwrap_or("null");
        if kindest != "none" {
            masks.insert(column.clone(), kindest.to_string());
        }
    }
    Rule {
        row_filter,
        masks,
        policies: mine.iter().map(|g| g.policy.clone()).collect(),
    }
}
