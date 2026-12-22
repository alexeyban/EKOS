//! The business glossary (RFC 0316 §2): terms with a definition, synonyms, a parent, an owner and links to the
//! assets that carry them. A term is a ledger object (`GovernTerm`, one id per domain and name); every edit is a
//! new version, so the history is the ledger's. An approval is bound to a digest of what it approved (the
//! definition, synonyms, parent and links): an edit leaves the term `changed` until approved again. Approving and
//! deprecating are a person's (`review_guard::HUMAN_ONLY`).

use crate::assets::{AssetType, Index};
use ekos_kir::{KirId, KirObject, KirRelationship, ObjectKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use uuid::Uuid;

pub const KIND: &str = "GovernTerm";

/// How a term came to be linked to an asset (RFC 0316 §2.2): where a definition was resolved, never by name alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Link {
    /// The asset's qualified name (RFC 0315 §3.1).
    pub asset: String,
    /// `concept` (a business meaning carried by the column), `person` (someone linked it), …
    pub how: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub by: String,
    pub at: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub domain: String,
    pub name: String,
    #[serde(default)]
    pub definition: String,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default)]
    pub links: Vec<Link>,
    /// Where the first draft came from: `concept:<id>`, `person`, an import.
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    /// Set when a person deprecated it: who and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<Approval>,
    #[serde(default)]
    pub changed_by: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Draft,
    Approved,
    /// Approved once; edited since. The approved version is in the history.
    Changed,
    Deprecated,
}

impl Term {
    pub fn id(domain: &str, name: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/term/{domain}/{name}").as_bytes(),
        ))
    }

    /// `<domain>/<name>`: how a person names a term.
    pub fn key(&self) -> String {
        format!("{}/{}", self.domain, self.name)
    }

    /// What an approval is bound to: definition, synonyms, parent and links, in a canonical order. Not the owner
    /// or the source, which do not change what the term means.
    pub fn digest(&self) -> String {
        let mut synonyms = self.synonyms.clone();
        synonyms.sort();
        let mut links: Vec<String> = self.links.iter().map(|l| l.asset.clone()).collect();
        links.sort();
        links.dedup();
        let text = serde_json::json!({ "definition": self.definition.trim(), "synonyms": synonyms, "parent": self.parent, "links": links }).to_string();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, text.as_bytes()).to_string()
    }

    pub fn status(&self) -> Status {
        if self.deprecated.is_some() {
            return Status::Deprecated;
        }
        match &self.approval {
            None => Status::Draft,
            Some(a) if a.digest == self.digest() => Status::Approved,
            Some(_) => Status::Changed,
        }
    }

    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(&self.name, ObjectKind::Custom(KIND.into()));
        o.id = Self::id(&self.domain, &self.name);
        if let Ok(serde_json::Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().filter(|(k, _)| k != "name").collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Term> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == KIND) {
            return None;
        }
        let mut m: serde_json::Map<String, serde_json::Value> =
            o.properties.clone().into_iter().collect();
        m.insert("name".into(), serde_json::Value::String(o.name.clone()));
        serde_json::from_value(serde_json::Value::Object(m)).ok()
    }
}

/// The newest version of every term.
pub fn latest(objects: &[KirObject]) -> Vec<Term> {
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
    let mut out: Vec<Term> = by_id
        .values()
        .filter_map(|o| Term::from_object(o))
        .collect();
    out.sort_by_key(Term::key);
    out
}

/// Every version of one term, oldest first: its history.
pub fn history(objects: &[KirObject], id: &KirId) -> Vec<(String, Term)> {
    let mut v: Vec<&KirObject> = objects.iter().filter(|o| o.id == *id).collect();
    v.sort_by_key(|o| o.created_at);
    v.into_iter()
        .filter_map(|o| Term::from_object(o).map(|t| (o.created_at.to_rfc3339(), t)))
        .collect()
}

/// One field of a term that differs from the version its approval was given to (RFC 0316 §2.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldChange {
    /// `definition`, `synonyms`, `parent` or `links`: what an approval is bound to.
    pub field: &'static str,
    pub approved: serde_json::Value,
    pub now: serde_json::Value,
}

/// What changed since the term was approved: the approved version is the newest one in `history` (oldest first)
/// whose digest the approval names. `None` when the term was never approved, still is as approved, or the
/// approved version is not in the history; then nothing can be compared.
pub fn since_approval(history: &[Term], current: &Term) -> Option<Vec<FieldChange>> {
    let approval = current.approval.as_ref()?;
    if approval.digest == current.digest() {
        return None;
    }
    let approved = history
        .iter()
        .rev()
        .find(|t| t.digest() == approval.digest)?;
    let sorted = |v: &[String]| {
        let mut v = v.to_vec();
        v.sort();
        v.dedup();
        v
    };
    let links = |t: &Term| sorted(&t.links.iter().map(|l| l.asset.clone()).collect::<Vec<_>>());
    let pairs = [
        (
            "definition",
            serde_json::json!(approved.definition.trim()),
            serde_json::json!(current.definition.trim()),
        ),
        (
            "synonyms",
            serde_json::json!(sorted(&approved.synonyms)),
            serde_json::json!(sorted(&current.synonyms)),
        ),
        (
            "parent",
            serde_json::json!(approved.parent),
            serde_json::json!(current.parent),
        ),
        (
            "links",
            serde_json::json!(links(approved)),
            serde_json::json!(links(current)),
        ),
    ];
    Some(
        pairs
            .into_iter()
            .filter(|(_, a, n)| a != n)
            .map(|(field, approved, now)| FieldChange {
                field,
                approved,
                now,
            })
            .collect(),
    )
}

/// Who may approve or deprecate a term: its owner and the owners of its domain, in that order, once each.
pub fn deciders(term: &Term, domain_owners: &[String]) -> Vec<String> {
    let mut out: Vec<String> = term.owner.iter().cloned().collect();
    for o in domain_owners {
        if !out.contains(o) {
            out.push(o.clone());
        }
    }
    out
}

/// The terms an asset carries: linked to it, or to its table when it is a column.
pub fn terms_of<'a>(terms: &'a [Term], idx: &Index, qualified_name: &str) -> Vec<&'a Term> {
    let table = idx
        .by_qualified_name(qualified_name)
        .filter(|a| a.asset_type == AssetType::Column)
        .and_then(|c| idx.main_of(&c.object))
        .map(|t| t.qualified_name.clone());
    terms
        .iter()
        .filter(|t| {
            t.links
                .iter()
                .any(|l| l.asset == qualified_name || table.as_deref() == Some(l.asset.as_str()))
        })
        .collect()
}

/// A draft term proposed from evidence, for a person to add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub name: String,
    pub definition: String,
    pub links: Vec<Link>,
    pub source: String,
    /// The proposal's own status where it came from (a business meaning's review status).
    pub status: String,
    /// The term drafted from this meaning, under whatever name, or else one already named like it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing: Option<String>,
}

/// Drafts from business meanings (RFC 0170 `BusinessConcept`): the name, its definition (or the rule recovered
/// from code), and links to the columns its sites read, matched to assets by table and column name.
pub fn proposals(
    objects: &[KirObject],
    idx: &Index,
    terms: &[Term],
    current: Option<&HashSet<KirId>>,
) -> Vec<Proposal> {
    let mut out = Vec::new();
    for o in objects
        .iter()
        .filter(|o| matches!(o.kind, ObjectKind::BusinessConcept))
        .filter(|o| current.is_none_or(|c| c.contains(&o.id)))
    {
        let text = |k: &str| {
            o.properties
                .get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let definition = [
            text("definition"),
            text("description"),
            text("rule"),
            text("expression"),
        ]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_default();
        let mut links: BTreeSet<Link> = BTreeSet::new();
        let columns = concept_columns(o);
        for col in &columns {
            for a in idx
                .assets
                .iter()
                .filter(|a| a.asset_type == AssetType::Column)
            {
                let table = idx
                    .main_of(&a.object)
                    .map(|t| t.name.to_lowercase())
                    .unwrap_or_default();
                if &format!("{table}.{}", a.name.to_lowercase()) == col {
                    links.insert(Link {
                        asset: a.qualified_name.clone(),
                        how: "concept".into(),
                    });
                }
            }
        }
        // No column resolved: the tables it describes.
        if links.is_empty() {
            for t in concept_tables(o) {
                for a in idx.assets.iter().filter(|a| {
                    matches!(a.asset_type, AssetType::Table | AssetType::View)
                        && a.name.eq_ignore_ascii_case(&t)
                }) {
                    links.insert(Link {
                        asset: a.qualified_name.clone(),
                        how: "concept".into(),
                    });
                }
            }
        }
        let source = format!("concept:{}", o.id.0);
        out.push(Proposal {
            // Drafted from this meaning (under any name), else a term of the same name.
            existing: terms
                .iter()
                .find(|t| t.source == source)
                .or_else(|| terms.iter().find(|t| t.name.eq_ignore_ascii_case(&o.name)))
                .map(Term::key),
            name: o.name.clone(),
            definition,
            links: links.into_iter().collect(),
            source,
            status: text("status"),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// `table.column` names a business meaning's predicates read, lower case (`customer.c_flag IN ('Y')`).
fn concept_columns(o: &KirObject) -> BTreeSet<String> {
    let mut texts: Vec<String> = Vec::new();
    if let Some(serde_json::Value::Array(p)) = o.properties.get("predicates") {
        texts.extend(
            p.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string),
        );
    }
    if let Some(d) = o
        .properties
        .get("definition")
        .and_then(serde_json::Value::as_str)
    {
        texts.push(d.to_string());
    }
    texts.iter().flat_map(|t| dotted(t)).collect()
}

/// `a.b` pairs of identifiers in a text, outside quotes, lower case.
fn dotted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_quote = false;
    let mut word = String::new();
    let mut words: Vec<(String, bool)> = Vec::new(); // (identifier, followed by '.')
    for ch in text.chars().chain(std::iter::once(' ')) {
        if ch == '\'' {
            in_quote = !in_quote;
            word.clear();
            continue;
        }
        if in_quote {
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
            continue;
        }
        if !word.is_empty() {
            words.push((word.to_lowercase(), ch == '.'));
            word.clear();
        }
    }
    for w in words.windows(2) {
        if w[0].1 {
            out.push(format!("{}.{}", w[0].0, w[1].0));
        }
    }
    out
}

/// The tables a business meaning names (`tables`), lower case.
fn concept_tables(o: &KirObject) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(serde_json::Value::Array(t)) = o.properties.get("tables") {
        out.extend(
            t.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_lowercase),
        );
    }
    out
}

/// What changing a term affects (RFC 0316 §2.4): the assets it links, and every asset downstream of them through
/// lineage, up to `depth` steps; grouped by asset type. `rels_of` gives an object's relationships.
pub fn impact(
    idx: &Index,
    term: &Term,
    rels_of: &dyn Fn(&KirId) -> Vec<KirRelationship>,
    depth: usize,
) -> BTreeMap<String, Vec<String>> {
    let mut seen: HashSet<KirId> = HashSet::new();
    let mut queue: VecDeque<(KirId, usize)> = VecDeque::new();
    for l in &term.links {
        if let Some(a) = idx.by_qualified_name(&l.asset) {
            // A column's table: lineage is recorded between objects.
            if seen.insert(a.object) {
                queue.push_back((a.object, 0));
            }
        }
    }
    while let Some((id, d)) = queue.pop_front() {
        if d >= depth {
            continue;
        }
        for r in rels_of(&id) {
            if let Some(next) = crate::assets::downstream(&r, &id)
                && seen.insert(next)
            {
                queue.push_back((next, d + 1));
            }
        }
    }
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in &seen {
        if let Some(a) = idx.main_of(id) {
            out.entry(a.asset_type.name().to_string())
                .or_default()
                .push(a.qualified_name.clone());
        }
    }
    for v in out.values_mut() {
        v.sort();
        v.dedup();
    }
    out
}

/// The terms of an asset as its page shows them.
pub fn facets(terms: &[Term], idx: &Index, qualified_name: &str) -> Vec<crate::facets::TermFacet> {
    terms_of(terms, idx, qualified_name)
        .into_iter()
        .map(|t| crate::facets::TermFacet {
            term: t.key(),
            status: t.status(),
            definition: t.definition.clone(),
            how: t
                .links
                .iter()
                .find(|l| l.asset == qualified_name)
                .map_or_else(|| "table".to_string(), |l| l.how.clone()),
        })
        .collect()
}
