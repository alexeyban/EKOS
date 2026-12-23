//! Estate health (RFC 0318 §7): per domain, what is undefined, unowned, unchecked or undecided — each count with its
//! list, and each item with the action that clears it. Pure: the counts and the lists come from one pass over the
//! same inputs, so a count always equals the length of its list.

use crate::assets::{AssetType, Index, Layer};
use crate::domains::{Domain, Place};
use crate::glossary::{Status as TermStatus, Term};
use crate::labels::{State as LabelState, View as LabelView};
use crate::quality::{Band, Score};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// The domain name an asset no domain takes is counted under.
pub const UNASSIGNED: &str = "(unassigned)";

/// One of the health lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    /// Assets (not columns or systems) in no domain, or in a domain without an owner.
    Unowned,
    /// Columns with no description from any source.
    Undescribed,
    /// Bronze, silver and gold tables with no rule (no score: RFC 0318 §3).
    NoRules,
    /// Tables in the failing band.
    Failing,
    /// Tables whose reconciliation failed or whose planted control did not fire.
    Unverified,
    /// Glossary terms still in draft.
    DraftTerms,
    /// Sensitivity labels applied from evidence on their own table, not yet confirmed by a person.
    UnconfirmedLabels,
}

impl List {
    pub const ALL: [List; 7] = [
        List::Unowned,
        List::Undescribed,
        List::NoRules,
        List::Failing,
        List::Unverified,
        List::DraftTerms,
        List::UnconfirmedLabels,
    ];

    pub fn parse(s: &str) -> Option<List> {
        Self::ALL.into_iter().find(|l| l.word() == s)
    }

    pub fn word(self) -> &'static str {
        match self {
            List::Unowned => "unowned",
            List::Undescribed => "undescribed",
            List::NoRules => "no_rules",
            List::Failing => "failing",
            List::Unverified => "unverified",
            List::DraftTerms => "draft_terms",
            List::UnconfirmedLabels => "unconfirmed_labels",
        }
    }
}

/// What clears an item. `kind` is a fixed word a reader (the console) maps to a form or a page; `words` says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Action {
    pub kind: &'static str,
    pub words: String,
    /// The domain to act on, when the action is on a domain (an owner, a rule).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}

/// One entry of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub list: List,
    pub domain: String,
    /// A qualified name, a term's `<domain>/<name>`, or a label's column `<table>.<column>`.
    pub subject: String,
    /// An asset type, `term` or a label's name.
    pub kind: String,
    /// The asset the subject belongs to (a column's table, a label's table), for a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    pub detail: String,
    pub action: Action,
}

/// Per domain: coverage (what is done, out of what could be) and the count of each list.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DomainHealth {
    pub domain: String,
    pub owners: Vec<String>,
    pub assets: usize,
    pub owned: usize,
    pub columns: usize,
    pub described: usize,
    pub terms: usize,
    pub approved_terms: usize,
    /// Labels applied from evidence on their own table, and how many of them a person confirmed.
    pub labels_own: usize,
    pub labels_confirmed: usize,
    pub counts: BTreeMap<&'static str, usize>,
}

pub struct Inputs<'a> {
    pub index: &'a Index,
    pub places: &'a HashMap<Uuid, Place>,
    pub domains: &'a [Domain],
    /// Qualified name → description (only described assets are keys).
    pub descriptions: &'a BTreeMap<String, String>,
    pub terms: &'a [Term],
    pub labels: &'a LabelView,
    /// A score per bronze, silver and gold table, by qualified name.
    pub scores: &'a HashMap<String, Score>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Health {
    pub domains: Vec<DomainHealth>,
    #[serde(skip)]
    pub items: Vec<Item>,
}

impl Health {
    /// The items of one list, optionally of one domain (`unassigned` names [`UNASSIGNED`]).
    pub fn list(&self, list: List, domain: Option<&str>) -> Vec<&Item> {
        let want = domain.map(|d| if d == "unassigned" { UNASSIGNED } else { d });
        self.items
            .iter()
            .filter(|i| i.list == list && want.is_none_or(|d| i.domain == d))
            .collect()
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

struct Acc<'a> {
    inp: &'a Inputs<'a>,
    per: BTreeMap<String, DomainHealth>,
    items: Vec<Item>,
}

impl<'a> Acc<'a> {
    fn domain_of(&self, id: &Uuid) -> String {
        self.inp
            .places
            .get(id)
            .map_or_else(|| UNASSIGNED.to_string(), |p| p.domain.clone())
    }

    fn entry(&mut self, domain: &str) -> &mut DomainHealth {
        let owners = self
            .inp
            .domains
            .iter()
            .find(|d| d.name == domain)
            .map(|d| d.owners.clone())
            .unwrap_or_default();
        self.per
            .entry(domain.to_string())
            .or_insert_with(|| DomainHealth {
                domain: domain.to_string(),
                owners,
                ..DomainHealth::default()
            })
    }

    fn push(&mut self, item: Item) {
        *self
            .entry(&item.domain.clone())
            .counts
            .entry(item.list.word())
            .or_default() += 1;
        self.items.push(item);
    }

    fn table_domain(&self, table_qn: &str) -> String {
        self.inp
            .index
            .by_qualified_name(table_qn)
            .map_or_else(|| UNASSIGNED.to_string(), |a| self.domain_of(&a.id))
    }
}

/// The asset rows: ownership, descriptions, and the quality lists.
fn assets(acc: &mut Acc) {
    let inp = acc.inp;
    for a in &inp.index.assets {
        let domain = acc.domain_of(&a.id);
        if a.layer == Layer::External {
            continue; // another tool's dataset (OpenLineage): not this estate's to own or describe
        }
        match a.asset_type {
            AssetType::System => {}
            AssetType::Column => {
                let described = inp.descriptions.contains_key(&a.qualified_name);
                let e = acc.entry(&domain);
                e.columns += 1;
                e.described += usize::from(described);
                if !described {
                    let table = a
                        .qualified_name
                        .strip_suffix(&format!(".{}", a.name))
                        .map(str::to_string);
                    acc.push(Item {
                        list: List::Undescribed,
                        domain,
                        subject: a.qualified_name.clone(),
                        kind: "column".into(),
                        asset: table,
                        detail: "no description in the source, the scripts or the pipeline".into(),
                        action: Action {
                            kind: "open_asset",
                            words: "open its table: a description comes from a comment in the source or a dbt model"
                                .into(),
                            domain: None,
                        },
                    });
                }
            }
            _ => {
                ownership(acc, a, &domain);
                quality_items(acc, a, &domain);
            }
        }
    }
}

/// An asset counts as owned when its domain names an owner; otherwise it is listed with the action that fixes it.
fn ownership(acc: &mut Acc, a: &crate::assets::Asset, domain: &str) {
    let owners = acc
        .inp
        .domains
        .iter()
        .find(|d| d.name == domain)
        .map_or(0, |d| d.owners.len());
    let e = acc.entry(domain);
    e.assets += 1;
    e.owned += usize::from(owners > 0);
    if owners > 0 {
        return;
    }
    let (detail, action) = if domain == UNASSIGNED {
        (
            "no domain's rules take it".to_string(),
            Action {
                kind: "assign_domain",
                words: "add it to a domain with a rule".into(),
                domain: None,
            },
        )
    } else {
        (
            format!("domain {domain} has no owner"),
            Action {
                kind: "assign_owner",
                words: format!("name an owner of {domain}"),
                domain: Some(domain.to_string()),
            },
        )
    };
    acc.push(Item {
        list: List::Unowned,
        domain: domain.to_string(),
        subject: a.qualified_name.clone(),
        kind: a.asset_type.name().into(),
        asset: Some(a.qualified_name.clone()),
        detail,
        action,
    });
}

fn quality_items(acc: &mut Acc, a: &crate::assets::Asset, domain: &str) {
    if a.asset_type != AssetType::Table
        || !matches!(a.layer, Layer::Bronze | Layer::Silver | Layer::Gold)
    {
        return;
    }
    let Some(s) = acc.inp.scores.get(&a.qualified_name) else {
        return;
    };
    let see = || Action {
        kind: "open_asset",
        words: "open its checks".into(),
        domain: None,
    };
    let item = |list: List, detail: String| Item {
        list,
        domain: domain.to_string(),
        subject: a.qualified_name.clone(),
        kind: "table".into(),
        asset: Some(a.qualified_name.clone()),
        detail,
        action: see(),
    };
    let worst = s
        .worst
        .first()
        .map(|w| format!("{} on {}", w.check, w.asset));
    match s.state.as_str() {
        "no_rules" => acc.push(item(
            List::NoRules,
            "no check the pipeline runs covers it: no score".into(),
        )),
        "unverified" => acc.push(item(
            List::Unverified,
            worst.map_or_else(
                || "a reconciliation failed or its control did not fire".into(),
                |w| format!("unverified: {w}"),
            ),
        )),
        _ if s.band == Some(Band::Failing) => acc.push(item(
            List::Failing,
            format!(
                "{} of {} rule{} failed{}",
                s.failed,
                s.rules,
                plural(s.rules),
                worst.map(|w| format!("; worst: {w}")).unwrap_or_default()
            ),
        )),
        _ => {}
    }
}

fn terms(acc: &mut Acc) {
    let inp = acc.inp;
    for t in inp.terms {
        // A term's domain counts only when it is a domain of the catalog; otherwise it is unassigned.
        let domain = if inp.domains.iter().any(|d| d.name == t.domain) {
            t.domain.clone()
        } else {
            UNASSIGNED.to_string()
        };
        let status = t.status();
        let e = acc.entry(&domain);
        e.terms += 1;
        e.approved_terms += usize::from(status == TermStatus::Approved);
        if status == TermStatus::Draft {
            acc.push(Item {
                list: List::DraftTerms,
                domain,
                subject: t.key(),
                kind: "term".into(),
                asset: None,
                detail: if t.definition.trim().is_empty() {
                    "draft, no definition yet".into()
                } else {
                    "draft".into()
                },
                action: Action {
                    kind: "open_term",
                    words: "define it and have its owner approve it".into(),
                    domain: None,
                },
            });
        }
    }
}

fn labels(acc: &mut Acc) {
    let inp = acc.inp;
    for p in inp.labels.labels.iter().filter(|p| p.origin == "own") {
        let table = p.node.rsplit_once('.').map(|(t, _)| t.to_string());
        let domain = table
            .as_deref()
            .map_or_else(|| UNASSIGNED.to_string(), |t| acc.table_domain(t));
        let e = acc.entry(&domain);
        e.labels_own += 1;
        e.labels_confirmed += usize::from(p.state == LabelState::Confirmed);
        if p.state == LabelState::Applied {
            acc.push(Item {
                list: List::UnconfirmedLabels,
                domain,
                subject: p.node.clone(),
                kind: p.label.clone(),
                asset: table,
                detail: format!(
                    "applied from {}; masked downstream until a person decides",
                    p.basis
                ),
                action: Action {
                    kind: "confirm_label",
                    words: "confirm it, or take it off with the reason".into(),
                    domain: None,
                },
            });
        }
    }
}

/// Estate health over the catalog as it is now. Every domain of the catalog is listed, even with nothing in it.
pub fn compute(inp: &Inputs) -> Health {
    let mut acc = Acc {
        inp,
        per: BTreeMap::new(),
        items: Vec::new(),
    };
    for d in inp.domains {
        acc.entry(&d.name);
    }
    assets(&mut acc);
    terms(&mut acc);
    labels(&mut acc);
    for d in acc.per.values_mut() {
        for l in List::ALL {
            d.counts.entry(l.word()).or_default();
        }
    }
    let mut items = acc.items;
    items.sort_by(|a, b| (a.list, &a.domain, &a.subject).cmp(&(b.list, &b.domain, &b.subject)));
    Health {
        domains: acc.per.into_values().collect(),
        items,
    }
}
