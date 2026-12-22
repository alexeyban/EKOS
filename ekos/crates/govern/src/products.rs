//! Data products (RFC 0318 §4, P6.9 slice 1).
//!
//! Pure. A product is drafted from an **approved mart specification** (RFC 0215 / 0228), never invented:
//!
//! - the purpose is the specification's own text (`marts/<mart>.md`, observed as a `Document` whose front matter
//!   names the mart);
//! - the contents are the gold model's compiled columns: the specification's `grain` columns are dimensions, the
//!   rest measures;
//! - what it reads is the requirement approval's `needs` (the silver tables);
//! - the approvals are the lakehouse's own facts — the requirement approval (bound to the specification's SHA-256)
//!   and the merge of the generated model, which records the requirement it was built from. The two agreeing is
//!   what "the model implements the approved specification" means here;
//! - freshness is what the ledger shows: the last publish of the gold model. A stated schedule is not in the ledger,
//!   and the draft says so rather than inventing one.
//!
//! Publishing is a person's act, by the product's owner (human-only). The publication is bound to [`Product::digest`]:
//! an edit after publishing makes the product `changed`, and the published version stays in the history.

use crate::assets::{AssetType, Index};
use ekos_kir::{KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

pub const KIND: &str = "GovernProduct";

/// One column of the product, with its role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// The column's qualified name (RFC 0315 §3.1).
    pub asset: String,
    /// `dimension` (one of the specification's grain) or `measure`.
    pub role: String,
}

/// The approved specification a product comes from, as the lakehouse recorded it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    pub mart: String,
    /// The specification's path in the pipeline repository, as observed.
    pub path: String,
    /// SHA-256 of the approved specification text (the requirement approval's digest).
    pub digest: String,
    pub approved_by: String,
    pub approved_at: String,
    /// Who merged the generated model, when, and whether it was built from this approved specification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<String>,
    #[serde(default)]
    pub model_matches_spec: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publication {
    pub by: String,
    pub at: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub name: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Its marts' tables (qualified names).
    #[serde(default)]
    pub tables: Vec<String>,
    #[serde(default)]
    pub contents: Vec<Content>,
    /// The silver tables it reads.
    #[serde(default)]
    pub reads: Vec<String>,
    /// Glossary terms (`<domain>/<name>`).
    #[serde(default)]
    pub terms: Vec<String>,
    /// How to get access, in the owner's words. Empty until the owner states it.
    #[serde(default)]
    pub access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<Spec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<Publication>,
    #[serde(default)]
    pub changed_by: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Draft,
    Published,
    /// Published once; edited since. The published version is in the history.
    Changed,
}

impl Product {
    pub fn id(name: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/product/{name}").as_bytes(),
        ))
    }

    /// What a publication is bound to: everything a consumer relies on, in a canonical order. Not `changed_by`.
    pub fn digest(&self) -> String {
        let mut tables = self.tables.clone();
        tables.sort();
        let mut contents: Vec<(String, String)> = self
            .contents
            .iter()
            .map(|c| (c.asset.clone(), c.role.clone()))
            .collect();
        contents.sort();
        let mut reads = self.reads.clone();
        reads.sort();
        let mut terms = self.terms.clone();
        terms.sort();
        let text = serde_json::json!({
            "purpose": self.purpose.trim(), "owner": self.owner, "domain": self.domain, "tables": tables,
            "contents": contents, "reads": reads, "terms": terms, "access": self.access.trim(),
            "spec": self.spec.as_ref().map(|s| &s.digest),
        })
        .to_string();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, text.as_bytes()).to_string()
    }

    pub fn status(&self) -> Status {
        match &self.publication {
            None => Status::Draft,
            Some(p) if p.digest == self.digest() => Status::Published,
            Some(_) => Status::Changed,
        }
    }

    /// What must be true before the owner may publish: an owner, a stated way to get access, a purpose, and an
    /// approved specification whose model was built from it. Empty when it may be published.
    pub fn missing_for_publication(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.owner.as_deref().is_none_or(|o| o.trim().is_empty()) {
            out.push("an owner");
        }
        if self.purpose.trim().is_empty() {
            out.push("a purpose");
        }
        if self.access.trim().is_empty() {
            out.push("how to get access");
        }
        match &self.spec {
            None => out.push("an approved specification"),
            Some(s) if !s.model_matches_spec => {
                out.push("a merged model built from the approved specification")
            }
            Some(_) => {}
        }
        out
    }

    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(&self.name, ObjectKind::Custom(KIND.into()));
        o.id = Self::id(&self.name);
        if let Ok(Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().filter(|(k, _)| k != "name").collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Product> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == KIND) {
            return None;
        }
        let mut m: serde_json::Map<String, Value> = o.properties.clone().into_iter().collect();
        m.insert("name".into(), Value::String(o.name.clone()));
        serde_json::from_value(Value::Object(m)).ok()
    }
}

/// The newest version of every product.
pub fn latest(objects: &[KirObject]) -> Vec<Product> {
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
    let mut out: Vec<Product> = by_id
        .values()
        .filter_map(|o| Product::from_object(o))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn text<'a>(o: &'a KirObject, k: &str) -> Option<&'a str> {
    o.properties.get(k).and_then(Value::as_str)
}

fn custom(o: &KirObject, kind: &str) -> bool {
    matches!(&o.kind, ObjectKind::Custom(k) if k == kind)
}

/// The newest object of a kind matching a test.
fn newest<'a>(
    objects: &[&'a KirObject],
    kind: &str,
    keep: impl Fn(&KirObject) -> bool,
) -> Option<&'a KirObject> {
    objects
        .iter()
        .copied()
        .filter(|o| custom(o, kind) && keep(o))
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
}

/// A draft product for every mart the lakehouse recorded, from its approved specification. A mart with no
/// requirement approval gets no draft: a product comes from an approved specification.
pub fn proposals(idx: &Index, objects: &[&KirObject]) -> Vec<Product> {
    let mut marts: Vec<&str> = objects
        .iter()
        .filter(|o| custom(o, "LakehouseMart"))
        .filter_map(|o| text(o, "mart"))
        .collect();
    marts.sort_unstable();
    marts.dedup();
    marts
        .into_iter()
        .filter_map(|m| proposal(idx, objects, m))
        .collect()
}

fn proposal(idx: &Index, objects: &[&KirObject], mart: &str) -> Option<Product> {
    let of = |subject: &'static str| {
        move |o: &KirObject| text(o, "subject") == Some(subject) && text(o, "mart") == Some(mart)
    };
    let requirement = newest(objects, "LakehouseApproval", of("mart requirement"))?;
    let merge = newest(objects, "LakehouseApproval", of("gold mart"));
    let doc = objects
        .iter()
        .copied()
        .filter(|o| custom(o, "Document"))
        .filter(|o| {
            o.properties
                .get("front_matter")
                .and_then(|f| f.get("mart"))
                .and_then(Value::as_str)
                == Some(mart)
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at));
    let digest = text(requirement, "digest").unwrap_or_default().to_string();
    let spec = Spec {
        mart: mart.into(),
        path: doc.map(|d| d.name.clone()).unwrap_or_default(),
        digest: digest.clone(),
        approved_by: text(requirement, "by").unwrap_or_default().into(),
        approved_at: text(requirement, "at").unwrap_or_default().into(),
        merged_by: merge.and_then(|m| text(m, "by")).map(str::to_string),
        merged_at: merge.and_then(|m| text(m, "at")).map(str::to_string),
        model_matches_spec: merge.and_then(|m| text(m, "requirement_digest"))
            == Some(digest.as_str())
            && !digest.is_empty(),
    };
    let grain: Vec<String> = doc
        .and_then(|d| d.properties.get("front_matter"))
        .and_then(|f| f.get("grain"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_lowercase)
        .collect();
    let table = idx.by_qualified_name(&format!("lakehouse/gold/gold__{mart}"));
    let prefix = table.map(|t| format!("{}.", t.qualified_name));
    let mut contents: Vec<Content> = prefix
        .as_deref()
        .map(|p| {
            idx.assets
                .iter()
                .filter(|a| a.asset_type == AssetType::Column && a.qualified_name.starts_with(p))
                .map(|a| Content {
                    asset: a.qualified_name.clone(),
                    role: if grain.contains(&a.name.to_lowercase()) {
                        "dimension"
                    } else {
                        "measure"
                    }
                    .into(),
                })
                .collect()
        })
        .unwrap_or_default();
    contents
        .sort_by(|a, b| (a.role != "dimension", &a.asset).cmp(&(b.role != "dimension", &b.asset)));
    let mut reads: Vec<String> = requirement
        .properties
        .get("needs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|t| silver_name(idx, t))
        .collect();
    reads.sort();
    reads.dedup();
    Some(Product {
        name: mart.to_string(),
        purpose: doc
            .and_then(|d| text(d, "excerpt"))
            .unwrap_or_default()
            .trim()
            .to_string(),
        owner: None,
        domain: None,
        tables: table
            .map(|t| vec![t.qualified_name.clone()])
            .unwrap_or_default(),
        contents,
        reads,
        terms: vec![],
        access: String::new(),
        spec: Some(spec),
        publication: None,
        changed_by: String::new(),
    })
}

/// A silver table the approval names — `dolibarr__llx_facture`, `dolibarr.llx_facture` or the bare `llx_facture` —
/// as its asset's qualified name; as written when no asset, or more than one, has that name.
fn silver_name(idx: &Index, t: &str) -> String {
    let model = t.replacen('.', "__", 1);
    let exact = format!("lakehouse/silver/{model}");
    if idx.by_qualified_name(&exact).is_some() {
        return exact;
    }
    let suffix = format!("__{}", t.to_lowercase());
    let found: Vec<&str> = idx
        .assets
        .iter()
        .filter(|a| a.layer == crate::assets::Layer::Silver && a.asset_type == AssetType::Table)
        .filter(|a| a.name.to_lowercase().ends_with(&suffix))
        .map(|a| a.qualified_name.as_str())
        .collect();
    match found[..] {
        [one] => one.to_string(),
        _ => t.to_string(),
    }
}

/// Every version of one product, oldest first, with the time it was written.
pub fn history(objects: &[KirObject], id: &KirId) -> Vec<(String, Product)> {
    let mut v: Vec<&KirObject> = objects.iter().filter(|o| o.id == *id).collect();
    v.sort_by_key(|o| o.created_at);
    v.into_iter()
        .filter_map(|o| Product::from_object(o).map(|p| (o.created_at.to_rfc3339(), p)))
        .collect()
}
