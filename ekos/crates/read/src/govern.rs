//! ekos-govern's read tools (RFC 0315 §3.3): the asset index over the current compile, a search over it, and an
//! asset's page. Objects and relationships come through the store the caller hands in; the compiled model is
//! read for its object ids only, to leave out what the latest compile no longer holds (a deleted file's table).
//! The review state is read from `<state>/review/state.json` (RFC 0213): for that reason the MCP tools are refused
//! to a restricted reader until a scope-aware version exists (`SCOPE_REFUSED_TOOLS`).

use crate::args::bounded_arg;
use crate::{ReadError, Result};
use ekos_compiler_core::EkosConfig;
use ekos_govern::assets::Layer;
use ekos_govern::assets::{AssetType, build};
use ekos_govern::domains::{Domain, Place, assign, facet};
use ekos_govern::facets::{Neighbour, PageInput, page, same_name};
use ekos_govern::glossary::Term;
use ekos_govern::{Asset, Index};
use ekos_kir::{KirId, KirObject, KirRelationship};
use ekos_ledger::KnowledgeReader;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Bumped when the index's shape or rules change: a cache under another version is rebuilt.
/// 21: the PII name rule of 1.9.1 (labels come from the review's PII items).
pub const INDEX_VERSION: u32 = 21;

pub struct Catalog {
    pub index: Index,
    pub domains: Vec<Domain>,
    /// The glossary's terms, newest version of each (RFC 0316 §2).
    pub terms: Vec<Term>,
    /// Sensitivity labels placed and propagated (RFC 0316 §4), from the review's PII items and people's decisions.
    pub labels: ekos_govern::labels::View,
    /// Whether the review state was there to take evidence from.
    pub review_known: bool,
    /// Quality rules (RFC 0318 §2): the checks the pipeline runs.
    pub rules: Vec<ekos_govern::quality::Rule>,
    /// Each rule's last result.
    pub results: Vec<ekos_govern::quality::Result>,
    /// Every run fact, for trends.
    pub runs: Vec<ekos_govern::quality::RunFact>,
    /// Data products written to the ledger, newest version of each (RFC 0318 §4).
    pub products: Vec<ekos_govern::products::Product>,
    /// A draft for every mart with an approved specification, from the ledger as it is now.
    pub product_drafts: Vec<ekos_govern::products::Product>,
    pub descriptions: std::collections::BTreeMap<String, String>,
    /// RFC 0320 §4.1 (P7.17): the names each BI chart reads (its dataset and tables), for search.
    pub reads_text: std::collections::BTreeMap<String, String>,
    /// Column-to-column edges, upstream → downstream: bronze copies and dbt `column_lineage` (RFC 0317 §2).
    pub column_edges: ekos_govern::labels::Edges,
    pub policies: Vec<ekos_govern::policies::Policy>,
    pub requests: Vec<ekos_govern::policies::Request>,
    pub ol_runs: Vec<ekos_govern::openlineage::Run>,
    pub imported: ekos_govern::openlineage::Imported,
    /// Every asset's domain (RFC 0315 §4), computed when the catalog is opened.
    pub places: HashMap<uuid::Uuid, Place>,
    review: Option<Value>,
    /// Whether the latest compile's ids were found; without them every object counts as current.
    pub current_known: bool,
}

/// What `<state>/govern/assets.json` holds: the index and the key it was built under.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Cached {
    pub key: String,
    pub current_known: bool,
    pub assets: Vec<Asset>,
    pub duplicates: std::collections::BTreeMap<String, usize>,
    /// The newest version of each domain: read in the same pass, so a domain change (an append) rebuilds it.
    #[serde(default)]
    pub domains: Vec<Domain>,
    #[serde(default)]
    pub terms: Vec<Term>,
    /// Column-to-column edges for label propagation: bronze copies and dbt `column_lineage`.
    #[serde(default)]
    pub column_edges: ekos_govern::labels::Edges,
    #[serde(default)]
    pub label_decisions: Vec<ekos_govern::labels::Decision>,
    #[serde(default)]
    pub rules: Vec<ekos_govern::quality::Rule>,
    #[serde(default)]
    pub runs: Vec<ekos_govern::quality::RunFact>,
    #[serde(default)]
    pub checks: Vec<ekos_govern::quality::CheckFact>,
    #[serde(default)]
    pub products: Vec<ekos_govern::products::Product>,
    #[serde(default)]
    pub product_drafts: Vec<ekos_govern::products::Product>,
    /// Each asset's description, by qualified name, for search (RFC 0315 §6).
    #[serde(default)]
    pub descriptions: std::collections::BTreeMap<String, String>,
    /// The names each BI chart reads, by qualified name, for search (RFC 0320 §4.1: a table's name finds its charts).
    #[serde(default)]
    pub reads_text: std::collections::BTreeMap<String, String>,
    /// Access policies and requests, newest version of each (RFC 0318 §5–6).
    #[serde(default)]
    pub policies: Vec<ekos_govern::policies::Policy>,
    #[serde(default)]
    pub requests: Vec<ekos_govern::policies::Request>,
    /// OpenLineage runs other tools posted, and what they add: external assets (in `assets`) and imported edges.
    #[serde(default)]
    pub ol_runs: Vec<ekos_govern::openlineage::Run>,
    #[serde(default)]
    pub imported: ekos_govern::openlineage::Imported,
}

#[derive(serde::Deserialize)]
struct IdOnly {
    id: KirId,
}

#[derive(serde::Deserialize)]
struct CompiledIds {
    objects: Vec<IdOnly>,
}

fn model_path(config: &EkosConfig, workspace: &Path) -> std::path::PathBuf {
    config.ekos_dir(workspace).join("ckm").join("model.json")
}

/// Where the index is cached. Writing it is the caller's (the CLI's, the MCP server's): this crate writes nothing.
pub fn cache_path(config: &EkosConfig, workspace: &Path) -> std::path::PathBuf {
    config
        .ekos_dir(workspace)
        .join("govern")
        .join("assets.json")
}

/// The ids of the latest compile's objects (`ckm/model.json`, read for ids only).
pub fn compiled_ids(config: &EkosConfig, workspace: &Path) -> Option<HashSet<KirId>> {
    let model = model_path(config, workspace);
    ekos_common::compress::resolve_auto(&model)?;
    let m: CompiledIds = ekos_common::compress::read_json_auto(&model).ok()?;
    Some(m.objects.into_iter().map(|o| o.id).collect())
}

/// Everything the index is computed from: the ledger's counts (append-only, so any write moves them) and the
/// compiled model's size and time.
pub fn cache_key(
    config: &EkosConfig,
    workspace: &Path,
    ledger: &dyn KnowledgeReader,
) -> Result<String> {
    let model = ekos_common::compress::resolve_auto(&model_path(config, workspace))
        .and_then(|p| p.metadata().ok());
    let model = model.map(|m| {
        (
            m.len(),
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos()),
        )
    });
    let k = json!([
        INDEX_VERSION,
        ledger.entry_count()?,
        ledger.object_count()?,
        ledger.relationship_count()?,
        model
    ]);
    Ok(ekos_common::ContentHash::of_str(&k.to_string()).0)
}

/// The dialect `recover` read a script at `path` with: the first `[recover.sql] dialect-rules` glob that matches,
/// else the default (as `ekos_recovery::sql_dialect_registry::resolve_dialect_name`).
pub fn dialect_for(config: &EkosConfig, path: &str) -> String {
    let sql = &config.recover.sql;
    sql.dialect_rules
        .iter()
        .find(|r| glob::Pattern::new(&r.path_glob).is_ok_and(|p| p.matches(path)))
        .map_or_else(|| sql.default_dialect.clone(), |r| r.dialect.clone())
}

/// Builds the index from the whole ledger: every object and relationship, the newest version of each, filtered
/// to the latest compile.
pub fn build_index(
    config: &EkosConfig,
    workspace: &Path,
    ledger: &dyn KnowledgeReader,
    key: String,
) -> Result<Cached> {
    let mut objects: HashMap<KirId, KirObject> = HashMap::new();
    for o in ledger.all_objects()? {
        if objects
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            objects.insert(o.id, o);
        }
    }
    let relationships = ledger.all_relationships()?;
    let current = compiled_ids(config, workspace);
    let list: Vec<KirObject> = objects.into_values().collect();
    let index = build(&list, &relationships, current.as_ref(), &|path| {
        Some(dialect_for(config, path))
    });
    let refs: Vec<&KirObject> = list
        .iter()
        .filter(|o| o.properties.contains_key("column_lineage"))
        .collect();
    let mut edges = ekos_govern::labels::bronze_edges(&index);
    for (k, v) in ekos_govern::labels::lineage_edges(&index, &refs) {
        edges.entry(k).or_default().extend(v);
    }
    let all: Vec<&KirObject> = list.iter().collect();
    let (runs, checks) = ekos_govern::quality::facts(&all);
    let rules = ekos_govern::quality::rules(&index, &all, &checks);
    let product_drafts = ekos_govern::products::proposals(&index, &all);
    let descriptions = descriptions(&index, &list);
    let reads_text = reads_text(&index, &list);
    let (policies, requests) = ekos_govern::policies::latest(&list);
    let ol_runs = ekos_govern::openlineage::latest(&list);
    let imported = ekos_govern::openlineage::import(&index, &ol_runs);
    let mut assets = index.assets;
    assets.extend(imported.externals.iter().cloned());
    Ok(Cached {
        key,
        current_known: current.is_some(),
        duplicates: index.duplicates,
        assets,
        domains: ekos_govern::domains::latest(&list),
        terms: ekos_govern::glossary::latest(&list),
        column_edges: edges,
        label_decisions: ekos_govern::labels::latest(&list),
        rules,
        runs,
        checks,
        products: ekos_govern::products::latest(&list),
        product_drafts,
        descriptions,
        reads_text,
        policies,
        requests,
        ol_runs,
        imported,
    })
}

/// A catalog over a built or cached index, with the review state.
pub fn catalog(config: &EkosConfig, workspace: &Path, cached: Cached) -> Catalog {
    let review =
        std::fs::read_to_string(config.ekos_dir(workspace).join("review").join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
    let index = Index::from_parts(cached.assets, cached.duplicates);
    let places = assign(&index, &cached.domains);
    let evidence = pii_evidence(review.as_ref());
    let labels = ekos_govern::labels::compute(
        &index,
        &evidence,
        &cached.column_edges,
        &cached.label_decisions,
    );
    let review_known = review.is_some();
    let results = ekos_govern::quality::results(&cached.rules, &cached.runs, &cached.checks);
    Catalog {
        current_known: cached.current_known,
        index,
        domains: cached.domains,
        terms: cached.terms,
        labels,
        review_known,
        rules: cached.rules,
        results,
        runs: cached.runs,
        products: cached.products,
        product_drafts: cached.product_drafts,
        descriptions: cached.descriptions,
        reads_text: cached.reads_text,
        policies: cached.policies,
        requests: cached.requests,
        ol_runs: cached.ol_runs,
        imported: cached.imported,
        column_edges: cached.column_edges,
        places,
        review,
    }
}

/// The review's PII items (RFC 0213) as label evidence: table, column, class, basis and the person's decision.
fn pii_evidence(review: Option<&Value>) -> Vec<ekos_govern::labels::Evidence> {
    let items = review
        .and_then(|r| r.get("items"))
        .and_then(|i| i.get("pii"))
        .and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let f = i.get("facts")?;
            let text = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
            Some(ekos_govern::labels::Evidence {
                table: text("table")?,
                column: text("column")?,
                label: text("class")?,
                basis: text("basis").unwrap_or_default(),
                decision: i.get("decision").filter(|d| !d.is_null()).cloned(),
            })
        })
        .collect()
}

/// The catalog without a cache: builds the index (reads the whole ledger).
pub fn load(
    config: &EkosConfig,
    workspace: &Path,
    ledger: &dyn KnowledgeReader,
) -> Result<Catalog> {
    let key = cache_key(config, workspace, ledger)?;
    Ok(catalog(
        config,
        workspace,
        build_index(config, workspace, ledger, key)?,
    ))
}

fn summary(a: &Asset, place: Option<&Place>) -> Value {
    json!({ "id": a.id, "type": a.asset_type, "qualified_name": a.qualified_name, "name": a.name, "system": a.system, "layer": a.layer, "domain": place.map(|p| p.domain.clone()) })
}

/// The description text an asset is searched by: the object's own (`description`, `comment`), or for a column its
/// entry in the table's column list. Cut to 400 characters.
/// For each BI chart, the names it reads (`dataset` and `reads`, as P7.10's sync wrote them), joined by spaces.
fn reads_text(index: &Index, objects: &[KirObject]) -> std::collections::BTreeMap<String, String> {
    let by_id: HashMap<KirId, &KirObject> = objects.iter().map(|o| (o.id, o)).collect();
    let mut out = std::collections::BTreeMap::new();
    for a in index
        .assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Chart)
    {
        let Some(o) = by_id.get(&a.object) else {
            continue;
        };
        let mut names: Vec<&str> = o
            .properties
            .get("dataset")
            .and_then(Value::as_str)
            .into_iter()
            .collect();
        names.extend(
            o.properties
                .get("reads")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
        if !names.is_empty() {
            out.insert(a.qualified_name.clone(), names.join(" "));
        }
    }
    out
}

fn descriptions(
    index: &Index,
    objects: &[KirObject],
) -> std::collections::BTreeMap<String, String> {
    let by_id: HashMap<KirId, &KirObject> = objects.iter().map(|o| (o.id, o)).collect();
    let said = |v: &Value| -> Option<String> {
        ["description", "comment"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_str))
            .map(|t| t.chars().take(400).collect())
    };
    let mut out = std::collections::BTreeMap::new();
    for a in &index.assets {
        let Some(o) = by_id.get(&a.object) else {
            continue;
        };
        let text = if a.asset_type == AssetType::Column {
            o.properties
                .get("columns")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|c| c.get("name").and_then(Value::as_str) == Some(a.name.as_str()))
                .and_then(said)
        } else {
            said(&serde_json::to_value(&o.properties).unwrap_or_default())
        };
        if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            out.insert(a.qualified_name.clone(), t);
        }
    }
    out
}

fn word<T: serde::Serialize>(v: &T) -> Option<String> {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
}

/// Quality per asset: a table's over its rules and its columns', a column's over its own.
fn bands(c: &Catalog) -> HashMap<String, String> {
    let view = ekos_govern::quality::View::new(&c.rules, &c.results);
    let mut by: HashMap<String, Vec<(&ekos_govern::quality::Rule, &ekos_govern::quality::Result)>> =
        HashMap::new();
    for r in &c.rules {
        let Some(x) = view.results.get(r.id.as_str()) else {
            continue;
        };
        by.entry(r.asset.clone()).or_default().push((r, x));
        if let Some((table, _)) = r.asset.rsplit_once('.')
            && c.index.by_qualified_name(table).is_some()
            && c.index
                .by_qualified_name(&r.asset)
                .is_some_and(|a| a.asset_type == AssetType::Column)
        {
            by.entry(table.to_string()).or_default().push((r, x));
        }
    }
    by.into_iter()
        .filter_map(|(qn, pairs)| {
            let s = ekos_govern::quality::score(&pairs, ekos_govern::quality::DEFAULT_THRESHOLDS);
            let band = if s.state == "unverified" {
                Some("unverified".to_string())
            } else {
                s.band.as_ref().and_then(word)
            };
            band.map(|b| (qn, b))
        })
        .collect()
}

/// Every catalog entry — assets (in the index's order, so entry `i < assets` is asset `i`), then terms, then
/// products — with its search text and facets.
pub fn entries(c: &Catalog) -> Vec<ekos_govern::search::Entry> {
    use ekos_govern::search::{Entry, Facets};
    let mut labels: HashMap<&str, Vec<String>> = HashMap::new();
    for p in &c.labels.labels {
        labels
            .entry(p.node.as_str())
            .or_default()
            .push(p.label.clone());
        if let Some((table, _)) = p.node.rsplit_once('.') {
            labels.entry(table).or_default().push(p.label.clone());
        }
    }
    for v in labels.values_mut() {
        v.sort();
        v.dedup();
    }
    let owners_of = |d: Option<&str>| -> Vec<String> {
        d.and_then(|d| c.domains.iter().find(|x| x.name == d))
            .map(|x| x.owners.clone())
            .unwrap_or_default()
    };
    let bands = bands(c);
    let mut out: Vec<Entry> = c
        .index
        .assets
        .iter()
        .map(|a| {
            let domain = c.places.get(&a.id).map(|p| p.domain.clone());
            let terms = ekos_govern::glossary::terms_of(&c.terms, &c.index, &a.qualified_name);
            let lab = labels
                .get(a.qualified_name.as_str())
                .cloned()
                .unwrap_or_default();
            let mut text = format!("{} {}", a.qualified_name, a.name);
            for t in &terms {
                text.push(' ');
                text.push_str(&t.name);
                for s in &t.synonyms {
                    text.push(' ');
                    text.push_str(s);
                }
            }
            for l in &lab {
                text.push(' ');
                text.push_str(&l.replace('_', " "));
            }
            if let Some(d) = c.descriptions.get(&a.qualified_name) {
                text.push(' ');
                text.push_str(d);
            }
            if let Some(r) = c.reads_text.get(&a.qualified_name) {
                text.push(' ');
                text.push_str(r);
            }
            Entry {
                key: a.qualified_name.clone(),
                name: a.name.clone(),
                text,
                facets: Facets {
                    kind: a.asset_type.name().to_string(),
                    owners: owners_of(domain.as_deref()),
                    domain,
                    labels: lab,
                    quality: bands.get(&a.qualified_name).cloned(),
                    state: None,
                },
            }
        })
        .collect();
    for t in &c.terms {
        let mut owners: Vec<String> = t.owner.iter().cloned().collect();
        owners.extend(owners_of(Some(&t.domain)));
        out.push(Entry {
            key: t.key(),
            name: t.name.clone(),
            text: format!("{} {} {}", t.name, t.synonyms.join(" "), t.definition),
            facets: Facets {
                kind: "term".into(),
                domain: Some(t.domain.clone()),
                owners,
                state: word(&t.status()),
                ..Facets::default()
            },
        });
    }
    let products = c.products.iter().map(|p| (p, true)).chain(
        c.product_drafts
            .iter()
            .filter(|d| !c.products.iter().any(|p| p.name == d.name))
            .map(|p| (p, false)),
    );
    for (p, written) in products {
        let q = product_quality(c, p);
        let quality = if q.state == "unverified" {
            Some("unverified".into())
        } else {
            q.band.as_ref().and_then(word)
        };
        out.push(Entry {
            key: p.name.clone(),
            name: p.name.clone(),
            text: format!(
                "{} {} {}",
                p.name.replace('_', " "),
                p.purpose,
                p.terms.join(" ")
            ),
            facets: Facets {
                kind: "product".into(),
                domain: p.domain.clone(),
                owners: p.owner.iter().cloned().collect(),
                quality,
                state: Some(product_status(p, written)),
                ..Facets::default()
            },
        });
    }
    out
}

/// `govern_search` (RFC 0315 §6): assets, glossary terms and data products ranked together — names and BM25 over
/// descriptions, terms, synonyms and labels, fused by reciprocal rank. Filters `type` (an asset type, `term`,
/// `product`), `system`, `layer`, `domain` (a name, or `unassigned`), `label`, `owner`, `quality` (good, warning,
/// failing, unverified), `state` (an approval state).
pub fn search(c: &Catalog, args: &Value) -> Result<Value> {
    let q = args
        .get("q")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let limit = bounded_arg(args, "limit", 20, 1, 500)? as usize;
    let want = |k: &str| args.get(k).and_then(Value::as_str);
    if let Some(t) = want("type")
        && !matches!(t, "term" | "product")
        && AssetType::parse(t).is_none()
    {
        return Err(ReadError::Argument(format!(
            "type {t}: one of system, table, view, column, routine, mart, code, term, product"
        )));
    }
    let entries = entries(c);
    let assets = c.index.assets.len();
    let keep = |i: usize| -> bool {
        let e = &entries[i];
        let f = &e.facets;
        let asset = (i < assets).then(|| &c.index.assets[i]);
        want("type").is_none_or(|t| f.kind == t)
            && want("system").is_none_or(|s| asset.is_some_and(|a| a.system == s))
            && want("layer")
                .is_none_or(|l| asset.and_then(|a| word(&a.layer)).as_deref() == Some(l))
            && want("domain").is_none_or(|d| {
                if d == "unassigned" {
                    f.domain.is_none()
                } else {
                    f.domain.as_deref() == Some(d)
                }
            })
            && want("label").is_none_or(|l| f.labels.iter().any(|x| x == l))
            && want("owner").is_none_or(|o| f.owners.iter().any(|x| x == o))
            && want("quality").is_none_or(|b| f.quality.as_deref() == Some(b))
            && want("state").is_none_or(|s| f.state.as_deref() == Some(s))
    };
    let bm25 = ekos_govern::search::Bm25::new(&entries);
    let hits = ekos_govern::search::search(&entries, &bm25, &q, &keep);
    let total = hits.len();
    let items: Vec<Value> = hits
        .into_iter()
        .take(limit)
        .map(|h| {
            let e = &entries[h.entry];
            let mut v = if h.entry < assets {
                let a = &c.index.assets[h.entry];
                summary(a, c.places.get(&a.id))
            } else {
                json!({ "type": e.facets.kind, "key": e.key, "name": e.name, "domain": e.facets.domain, "state": e.facets.state })
            };
            if let Value::Object(m) = &mut v {
                if !e.facets.labels.is_empty() {
                    m.insert("labels".into(), json!(e.facets.labels));
                }
                if let Some(q) = &e.facets.quality {
                    m.insert("quality".into(), json!(q));
                }
                if !q.trim().is_empty() {
                    m.insert("score".into(), json!(h.score));
                    m.insert("matched".into(), json!({ "name": h.name_rank, "text": h.text_rank }));
                }
            }
            v
        })
        .collect();
    Ok(
        json!({ "total": total, "items": items, "current_compile": c.current_known, "shared_names": c.index.duplicates }),
    )
}

/// `govern_asset`: one asset's page, by `id` (the asset's UUID) or `qualified_name`. Reads only the asset's
/// objects and their relationships, by id.
pub fn asset(c: &Catalog, ledger: &dyn KnowledgeReader, args: &Value) -> Result<Value> {
    let a = if let Some(id) = args.get("id").and_then(Value::as_str) {
        let id: uuid::Uuid = id
            .parse()
            .map_err(|_| ReadError::Argument(format!("id {id}: not an asset id")))?;
        c.index
            .get(&id)
            .ok_or_else(|| ReadError::NotFound(format!("no asset {id}")))?
    } else if let Some(qn) = args.get("qualified_name").and_then(Value::as_str) {
        c.index
            .by_qualified_name(qn)
            .ok_or_else(|| ReadError::NotFound(format!("no asset {qn}")))?
    } else {
        return Err(ReadError::Argument("give `id` or `qualified_name`".into()));
    };
    let object = ledger.get_object(&a.object)?;
    let mut rels: HashMap<KirId, KirRelationship> = HashMap::new();
    for id in std::iter::once(&a.object).chain(a.also.iter()) {
        for r in ledger.relationships_for(id)? {
            rels.insert(r.id, r);
        }
    }
    let rels: Vec<KirRelationship> = rels.into_values().collect();
    let name_of = |id: &KirId| {
        ledger
            .get_object(id)
            .ok()
            .flatten()
            .map(|o| (o.name.clone(), o.kind.to_string()))
    };
    // The same table elsewhere, and the silver models built on its bronze copy.
    let mut elsewhere = same_name(&c.index, a);
    let bronze: Vec<&Asset> = std::iter::once(a)
        .chain(
            elsewhere
                .iter()
                .filter_map(|n| n.asset.and_then(|id| c.index.get(&id))),
        )
        .filter(|b| b.layer == Layer::Bronze)
        .collect();
    for b in bronze {
        for r in ledger.relationships_for(&b.object)? {
            if r.to == b.object
                && ekos_govern::assets::is(&r.kind, "DependsOn")
                && let Some(s) = c
                    .index
                    .main_of(&r.from)
                    .filter(|s| s.layer == Layer::Silver)
            {
                elsewhere.push(Neighbour {
                    name: s.qualified_name.clone(),
                    asset: Some(s.id),
                    kind: s.asset_type.name().into(),
                    via: "built_from",
                });
            }
        }
    }
    elsewhere.sort();
    elsewhere.dedup();
    let domain = c.places.get(&a.id).and_then(|p| facet(&c.domains, p));
    let p = page(
        &c.index,
        a,
        PageInput {
            object: object.as_ref(),
            rels: &rels,
            name_of: &name_of,
            review: c.review.as_ref(),
            elsewhere,
            domain,
            terms: ekos_govern::glossary::facets(&c.terms, &c.index, &a.qualified_name),
            labels: ekos_govern::labels::of_asset(&c.labels, &c.index, &a.qualified_name)
                .into_iter()
                .cloned()
                .collect(),
            quality: ekos_govern::quality::facet(
                &ekos_govern::quality::View::new(&c.rules, &c.results),
                &c.runs,
                &a.qualified_name,
                ekos_govern::quality::DEFAULT_THRESHOLDS,
            ),
        },
    );
    Ok(serde_json::to_value(p)?)
}

/// `govern_domains`: every domain with its state, owners, stewards, rules and asset counts, and the unassigned
/// count (columns and systems are not counted).
pub fn domains(c: &Catalog) -> Value {
    let cov = ekos_govern::domains::coverage(&c.index, &c.places);
    let list: Vec<Value> = c
        .domains
        .iter()
        .map(|d| {
            let (assets, overlapping) = cov.per_domain.get(&d.name).copied().unwrap_or_default();
            json!({
                "name": d.name,
                "description": d.description,
                "state": d.state(),
                "owners": d.owners,
                "stewards": d.stewards,
                "rules": d.rules.iter().map(ekos_govern::domains::Rule::text).collect::<Vec<_>>(),
                "confirmation": d.confirmation,
                "changed_by": d.changed_by,
                "assets": assets,
                "also_matched_elsewhere": overlapping,
            })
        })
        .collect();
    json!({ "domains": list, "unassigned": cov.unassigned })
}

/// Domains proposed from structure (code modules, name prefixes), for an admin to create. Reads every object.
pub fn suggest(c: &Catalog, ledger: &dyn KnowledgeReader) -> Result<Value> {
    let objects = ledger.all_objects()?;
    Ok(json!({ "suggestions": ekos_govern::domains::suggest(&c.index, &objects) }))
}

fn term_summary(t: &Term) -> Value {
    json!({
        "term": t.key(),
        "domain": t.domain,
        "name": t.name,
        "status": t.status(),
        "definition": t.definition,
        "synonyms": t.synonyms,
        "parent": t.parent,
        "owner": t.owner,
        "links": t.links,
        "source": t.source,
        "approval": t.approval,
        "deprecated": t.deprecated,
        "changed_by": t.changed_by,
    })
}

/// `govern_terms`: the glossary, filtered by `domain`, `status` and text `q` (name, synonyms, definition).
pub fn terms(c: &Catalog, args: &Value) -> Result<Value> {
    let domain = args.get("domain").and_then(Value::as_str);
    let status = args.get("status").and_then(Value::as_str);
    let q = args
        .get("q")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let items: Vec<Value> = c
        .terms
        .iter()
        .filter(|t| domain.is_none_or(|d| t.domain == d))
        .filter(|t| {
            status.is_none_or(|s| {
                serde_json::to_value(t.status())
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .as_deref()
                    == Some(s)
            })
        })
        .filter(|t| {
            q.is_empty()
                || t.name.to_lowercase().contains(&q)
                || t.synonyms.iter().any(|x| x.to_lowercase().contains(&q))
                || t.definition.to_lowercase().contains(&q)
        })
        .map(term_summary)
        .collect();
    Ok(json!({ "total": items.len(), "terms": items }))
}

/// `govern_term`: one term (`<domain>/<name>`), its versions, and what a change to it affects through lineage.
pub fn term(c: &Catalog, ledger: &dyn KnowledgeReader, key: &str) -> Result<Value> {
    let t = c.terms.iter().find(|t| t.key() == key).ok_or_else(|| {
        ReadError::NotFound(format!("no term {key}; terms are named <domain>/<name>"))
    })?;
    let id = Term::id(&t.domain, &t.name);
    let mut past = ledger.object_history(&id)?;
    past.sort_by_key(|o| o.created_at);
    let versions: Vec<(String, Term)> = past
        .iter()
        .filter_map(|o| Term::from_object(o).map(|v| (o.created_at.to_rfc3339(), v)))
        .collect();
    let history: Vec<Value> = versions
        .iter()
        .map(|(at, v)| json!({ "at": at, "status": v.status(), "definition": v.definition, "changed_by": v.changed_by }))
        .collect();
    let terms: Vec<Term> = versions.into_iter().map(|(_, v)| v).collect();
    let since = ekos_govern::glossary::since_approval(&terms, t);
    let domain_owners: Vec<String> = c
        .domains
        .iter()
        .find(|d| d.name == t.domain)
        .map(|d| d.owners.clone())
        .unwrap_or_default();
    let rels_of = |id: &KirId| ledger.relationships_for(id).unwrap_or_default();
    let impact = ekos_govern::glossary::impact(&c.index, t, &rels_of, 4);
    let mut v = term_summary(t);
    v["history"] = json!(history);
    v["impact"] = json!(impact);
    v["since_approval"] = json!(since);
    v["deciders"] = json!(ekos_govern::glossary::deciders(t, &domain_owners));
    v["domain_known"] = json!(c.domains.iter().any(|d| d.name == t.domain));
    Ok(v)
}

/// Drafts from business meanings (RFC 0170) the latest commit derived (`<state>/semantics/current.json`), with the
/// terms already named like them. Reads every object.
pub fn term_proposals(
    config: &EkosConfig,
    workspace: &Path,
    c: &Catalog,
    ledger: &dyn KnowledgeReader,
) -> Result<Value> {
    let current: Option<HashSet<KirId>> = std::fs::read(
        config
            .ekos_dir(workspace)
            .join("semantics")
            .join("current.json"),
    )
    .ok()
    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    .and_then(|v| {
        v["ids"].as_array().map(|ids| {
            ids.iter()
                .filter_map(Value::as_str)
                .filter_map(|s| s.parse::<uuid::Uuid>().ok())
                .map(KirId)
                .collect()
        })
    });
    let objects = ledger.all_objects()?;
    let p = ekos_govern::glossary::proposals(&objects, &c.index, &c.terms, current.as_ref());
    Ok(json!({ "semantics": current.is_some(), "proposals": p }))
}

/// `govern_labels`: every labelled column with its state, origin and path, the exceptions where propagation
/// stopped, and per label how many columns carry it; filters `label`, `state`, `origin`.
pub fn labels(c: &Catalog, args: &Value) -> Result<Value> {
    let label = args.get("label").and_then(Value::as_str);
    let state = args.get("state").and_then(Value::as_str);
    let origin = args.get("origin").and_then(Value::as_str);
    let word = |v: &ekos_govern::labels::State| {
        serde_json::to_value(v)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    };
    let rows: Vec<&ekos_govern::labels::Placed> = c
        .labels
        .labels
        .iter()
        .filter(|p| label.is_none_or(|l| p.label == l))
        .filter(|p| state.is_none_or(|s| word(&p.state) == s))
        .filter(|p| origin.is_none_or(|o| p.origin == o))
        .collect();
    let mut per_label: std::collections::BTreeMap<String, (usize, usize)> =
        std::collections::BTreeMap::new();
    for p in &c.labels.labels {
        let e = per_label.entry(p.label.clone()).or_default();
        if p.origin == "own" {
            e.0 += 1
        } else {
            e.1 += 1
        }
    }
    Ok(json!({
        "review_state": c.review_known,
        "per_label": per_label.into_iter().map(|(k, (own, propagated))| json!({ "label": k, "own": own, "propagated": propagated })).collect::<Vec<_>>(),
        "total": rows.len(),
        "labels": rows,
        "exceptions": c.labels.exceptions,
        "unknown_classes": c.labels.unknown_classes,
        "taxonomy": ekos_govern::labels::TAXONOMY,
    }))
}

/// `govern_quality`: every table with a score (or none), worst first; per domain the roll-up over its tables' rules;
/// filters `domain`, `state` (scored, unverified, no_rules), `band`, `layer`.
pub fn quality(c: &Catalog, args: &Value) -> Result<Value> {
    use ekos_govern::quality::{DEFAULT_THRESHOLDS, View, score};
    let view = View::new(&c.rules, &c.results);
    let want = |k: &str| args.get(k).and_then(Value::as_str);
    let mut rows = Vec::new();
    let mut per_domain: std::collections::BTreeMap<
        String,
        Vec<(&ekos_govern::quality::Rule, &ekos_govern::quality::Result)>,
    > = std::collections::BTreeMap::new();
    let mut no_rules = 0usize;
    for a in c
        .index
        .assets
        .iter()
        .filter(|a| a.asset_type == ekos_govern::assets::AssetType::Table)
    {
        if !matches!(a.layer, Layer::Bronze | Layer::Silver | Layer::Gold) {
            continue;
        }
        let pairs = view.of(&a.qualified_name);
        let domain = c.places.get(&a.id).map(|p| p.domain.clone());
        per_domain
            .entry(domain.clone().unwrap_or_else(|| "(unassigned)".into()))
            .or_default()
            .extend(pairs.iter().copied());
        let s = score(&pairs, DEFAULT_THRESHOLDS);
        if s.state == "no_rules" {
            no_rules += 1;
        }
        if want("domain").is_some_and(|d| {
            domain.as_deref() != Some(d) && !(d == "unassigned" && domain.is_none())
        }) || want("layer").is_some_and(|l| layer_word(&a.layer) != l)
            || want("state").is_some_and(|x| s.state != x)
            || want("band").is_some_and(|b| {
                s.band.map(|v| serde_json::to_value(v).unwrap_or_default()) != Some(json!(b))
            })
        {
            continue;
        }
        rows.push(json!({ "asset": a.qualified_name, "layer": layer_word(&a.layer), "domain": domain, "score": s }));
    }
    let order = |v: &Value| match v["score"]["state"].as_str() {
        Some("unverified") => 0,
        Some("scored") => 1,
        _ => 2,
    };
    rows.sort_by(|a, b| {
        order(a).cmp(&order(b)).then(
            a["score"]["score"]
                .as_f64()
                .unwrap_or(2.0)
                .total_cmp(&b["score"]["score"].as_f64().unwrap_or(2.0)),
        )
    });
    let domains: Vec<Value> = per_domain
        .iter()
        .map(|(d, pairs)| {
            let s = score(pairs, DEFAULT_THRESHOLDS);
            json!({ "domain": d, "rules": s.rules, "passed": s.passed, "failed": s.failed, "not_run": s.not_run, "score": s.score, "state": s.state, "band": s.band })
        })
        .collect();
    let total = rows.len();
    rows.truncate(args.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize);
    Ok(json!({
        "rules": c.rules.len(),
        "thresholds": DEFAULT_THRESHOLDS,
        "tables_without_rules": no_rules,
        "domains": domains,
        "total": total,
        "assets": rows,
    }))
}

fn layer_word(l: &Layer) -> String {
    serde_json::to_value(l)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// A product by name: the one written to the ledger, else the draft from its mart's approved specification.
pub fn find_product<'a>(
    c: &'a Catalog,
    name: &str,
) -> Option<(&'a ekos_govern::products::Product, bool)> {
    c.products
        .iter()
        .find(|p| p.name == name)
        .map(|p| (p, true))
        .or_else(|| {
            c.product_drafts
                .iter()
                .find(|p| p.name == name)
                .map(|p| (p, false))
        })
}

fn product_quality(c: &Catalog, p: &ekos_govern::products::Product) -> ekos_govern::quality::Score {
    let view = ekos_govern::quality::View::new(&c.rules, &c.results);
    let pairs: Vec<_> = p.tables.iter().flat_map(|t| view.of(t)).collect();
    ekos_govern::quality::score(&pairs, ekos_govern::quality::DEFAULT_THRESHOLDS)
}

fn product_status(p: &ekos_govern::products::Product, written: bool) -> String {
    if !written {
        return "proposal".into();
    }
    serde_json::to_value(p.status())
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// `govern_products`: every product (written ones first), with its status, quality and what publication still
/// needs; drafts not yet written are listed as `proposal`.
pub fn products(c: &Catalog) -> Value {
    let mut rows: Vec<Value> = c
        .products
        .iter()
        .map(|p| (p, true))
        .chain(c.product_drafts.iter().filter(|d| !c.products.iter().any(|p| p.name == d.name)).map(|p| (p, false)))
        .map(|(p, written)| {
            let q = product_quality(c, p);
            json!({
                "name": p.name, "status": product_status(p, written), "owner": p.owner, "domain": p.domain,
                "purpose": p.purpose, "tables": p.tables, "quality": { "score": q.score, "state": q.state, "band": q.band },
                "missing_for_publication": p.missing_for_publication(),
            })
        })
        .collect();
    rows.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    json!({ "total": rows.len(), "products": rows })
}

/// `govern_product`: the product page (RFC 0318 §4) — what it is with its terms' definitions, its contents, its
/// quality, what it reads, its approvals, freshness as observed, how to get access, and its versions.
/// RFC 0320 §4.2 (P7.16): the BI dashboards that read `tables`, for the product page.
pub fn dashboards_reading(
    c: &Catalog,
    ledger: &dyn KnowledgeReader,
    tables: &[String],
) -> Vec<Value> {
    let rels = |id: &ekos_kir::KirId| ledger.relationships_for(id).unwrap_or_default();
    ekos_govern::lineage::dashboards_reading(&c.index, tables, &rels)
        .into_iter()
        .map(|d| serde_json::to_value(d).unwrap_or_default())
        .collect()
}

pub fn product(c: &Catalog, ledger: &dyn KnowledgeReader, name: &str) -> Result<Value> {
    let (p, written) =
        find_product(c, name).ok_or_else(|| ReadError::NotFound(format!("no product {name}")))?;
    let q = product_quality(c, p);
    let terms: Vec<Value> = p
        .terms
        .iter()
        .map(|k| {
            let t = c.terms.iter().find(|t| &t.key() == k);
            json!({ "term": k, "definition": t.map(|t| t.definition.clone()), "status": t.map(ekos_govern::glossary::Term::status) })
        })
        .collect();
    let gold_runs = |t: &str| {
        let model = t.rsplit('/').next().unwrap_or(t);
        let table = ekos_govern::quality::run_table(model);
        c.runs
            .iter()
            .filter(move |r| r.table == table && r.layer == "gold")
            .max_by(|a, b| a.at.cmp(&b.at))
    };
    let freshness: Vec<Value> = p
        .tables
        .iter()
        .map(|t| {
            let last = gold_runs(t);
            json!({ "table": t, "last_run": last.map(|r| &r.at), "status": last.map(|r| &r.status), "run_id": last.map(|r| &r.run_id) })
        })
        .collect();
    let history = if written {
        ledger
            .object_history(&ekos_govern::products::Product::id(&p.name))
            .map_err(|e| ReadError::Store(e.to_string()))?
            .iter()
            .filter_map(|o| ekos_govern::products::Product::from_object(o).map(|v| (o.created_at.to_rfc3339(), v)))
            .map(|(at, v)| json!({ "at": at, "by": v.changed_by, "status": v.status(), "published_by": v.publication.as_ref().map(|x| &x.by) }))
            .collect()
    } else {
        vec![]
    };
    Ok(json!({
        "product": p,
        "status": product_status(p, written),
        "terms": terms,
        "quality": q,
        "service_levels": {
            "freshness_observed": freshness,
            "freshness_stated": Value::Null,
            "note": "the pipeline's schedule is not in the ledger: freshness is the last gold run observed, not a promise",
        },
        "missing_for_publication": p.missing_for_publication(),
        "history": history,
        "dashboards": dashboards_reading(c, ledger, &p.tables),
    }))
}

/// `govern_home` (RFC 0315 §6, the console's catalog home): in one read — what the catalog holds by type and layer,
/// the domains with their coverage, quality per domain and the worst tables, the products, the glossary by status
/// and the sensitivity labels by class.
pub fn home(c: &Catalog) -> Result<Value> {
    let mut by_type: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut by_layer: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for a in &c.index.assets {
        *by_type.entry(a.asset_type.name().to_string()).or_default() += 1;
        if a.asset_type != AssetType::Column {
            *by_layer
                .entry(word(&a.layer).unwrap_or_default())
                .or_default() += 1;
        }
    }
    let mut terms: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for t in &c.terms {
        *terms
            .entry(word(&t.status()).unwrap_or_default())
            .or_default() += 1;
    }
    let quality = quality(c, &json!({ "limit": 10 }))?;
    let labels = labels(c, &json!({}))?;
    Ok(json!({
        "current_compile": c.current_known,
        "assets": { "total": c.index.assets.len(), "by_type": by_type, "by_layer": by_layer },
        "domains": domains(c),
        "quality": {
            "rules": quality["rules"], "thresholds": quality["thresholds"], "domains": quality["domains"],
            "tables_without_rules": quality["tables_without_rules"],
            "worst": quality["assets"].as_array().map(|a| a.iter().filter(|x| x["score"]["state"] != "no_rules").take(10).cloned().collect::<Vec<_>>()),
        },
        "products": products(c)["products"],
        "terms": { "total": c.terms.len(), "by_status": terms },
        "labels": { "review_state": labels["review_state"], "per_label": labels["per_label"], "exceptions": labels["exceptions"].as_array().map_or(0, Vec::len) },
    }))
}

/// What estate health does not count yet (RFC 0318 §7), said on the page rather than left out in silence.
pub const HEALTH_NOT_YET: &[&str] = &[
    "open questions (RFC 0254) per domain: their status is computed on read by `ekos questions`, not here yet",
    "open conflicts and stale sign-offs per domain: counted for the whole estate",
    "rules a steward writes (`fix a rule`): steward rules are RFC 0318 §2.2 slice 2",
];

/// `govern_health` (RFC 0318 §7): per domain, coverage and the count of every list (unowned, undescribed,
/// no_rules, failing, unverified, draft_terms, unconfirmed_labels); for the estate, open conflicts
/// (`open_conflicts`, from the conflicts manifest the caller read) and stale sign-offs. With `list` (and
/// optionally `domain`) the items of that list, each with its action, up to `limit` (default 200).
pub fn health(c: &Catalog, args: &Value, open_conflicts: Option<u64>) -> Result<Value> {
    use ekos_govern::health::{Inputs, List, compute};
    let view = ekos_govern::quality::View::new(&c.rules, &c.results);
    let scores: HashMap<String, ekos_govern::quality::Score> = c
        .index
        .assets
        .iter()
        .filter(|a| {
            a.asset_type == AssetType::Table
                && matches!(a.layer, Layer::Bronze | Layer::Silver | Layer::Gold)
        })
        .map(|a| {
            (
                a.qualified_name.clone(),
                view.score_of(&a.qualified_name, ekos_govern::quality::DEFAULT_THRESHOLDS),
            )
        })
        .collect();
    let h = compute(&Inputs {
        index: &c.index,
        places: &c.places,
        domains: &c.domains,
        descriptions: &c.descriptions,
        terms: &c.terms,
        labels: &c.labels,
        scores: &scores,
    });
    let signoffs: Vec<Value> = c
        .review
        .as_ref()
        .and_then(|r| r.get("statuses"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|s| s["signoff"]["state"] == "stale")
        .map(|s| json!({ "subject": s["subject"], "signed_by": s["signoff"]["signed_by"], "signed_at": s["signoff"]["signed_at"] }))
        .collect();
    let mut out = json!({
        "current_compile": c.current_known,
        "review_state": c.review_known,
        "lists": List::ALL.map(List::word),
        "domains": h.domains,
        "estate": { "open_conflicts": open_conflicts, "stale_signoffs": signoffs },
        "not_yet": HEALTH_NOT_YET,
    });
    if let Some(name) = args.get("list").and_then(Value::as_str) {
        let list = List::parse(name).ok_or_else(|| {
            ReadError::Argument(format!(
                "list: one of {}",
                List::ALL.map(List::word).join(", ")
            ))
        })?;
        let domain = args.get("domain").and_then(Value::as_str);
        let items = h.list(list, domain);
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;
        out["list"] = json!({
            "name": list.word(), "domain": domain, "total": items.len(),
            "items": items.into_iter().take(limit).collect::<Vec<_>>(),
        });
    }
    Ok(out)
}

/// `govern_lineage` (RFC 0317 §2): the lineage of one asset (`qualified_name` or `id`), `direction` up / down /
/// both (default both), `depth` steps (default 3, at most 8), `level` table / column (default table). Each node
/// carries its sensitivity labels and quality band.
pub fn lineage(c: &Catalog, ledger: &dyn KnowledgeReader, args: &Value) -> Result<Value> {
    use ekos_govern::lineage::{Direction, Level, Overlays};
    let a = if let Some(id) = args.get("id").and_then(Value::as_str) {
        let id: uuid::Uuid = id
            .parse()
            .map_err(|_| ReadError::Argument(format!("id {id}: not an asset id")))?;
        c.index
            .get(&id)
            .ok_or_else(|| ReadError::NotFound(format!("no asset {id}")))?
    } else if let Some(qn) = args.get("qualified_name").and_then(Value::as_str) {
        c.index
            .by_qualified_name(qn)
            .ok_or_else(|| ReadError::NotFound(format!("no asset {qn}")))?
    } else {
        return Err(ReadError::Argument("give `id` or `qualified_name`".into()));
    };
    let text = |k: &str, default: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };
    let direction = Direction::parse(&text("direction", "both"))
        .ok_or_else(|| ReadError::Argument("direction: up, down or both".into()))?;
    let level = Level::parse(&text("level", "table"))
        .ok_or_else(|| ReadError::Argument("level: table or column".into()))?;
    let depth = args.get("depth").and_then(Value::as_u64).unwrap_or(3) as usize;
    if !(1..=ekos_govern::lineage::MAX_DEPTH).contains(&depth) {
        return Err(ReadError::Argument(format!(
            "depth: 1 to {}",
            ekos_govern::lineage::MAX_DEPTH
        )));
    }
    let bands = bands(c);
    let mut by_node: HashMap<&str, Vec<String>> = HashMap::new();
    for p in &c.labels.labels {
        if p.state != ekos_govern::labels::State::Downgraded {
            by_node
                .entry(p.node.as_str())
                .or_default()
                .push(p.label.clone());
        }
    }
    let labels = |node: &str| -> Vec<String> {
        let prefix = format!("{node}.");
        let mut v: Vec<String> = by_node
            .iter()
            .filter(|(n, _)| **n == node || n.starts_with(&prefix))
            .flat_map(|(_, l)| l.iter().cloned())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let quality = |name: &str| bands.get(name).cloned();
    let overlays = Overlays {
        labels: &labels,
        quality: &quality,
    };
    let g = match level {
        Level::Table => {
            let rels_of = |id: &KirId| ledger.relationships_for(id).unwrap_or_default();
            ekos_govern::lineage::tables(
                &c.index,
                a,
                direction,
                depth,
                &rels_of,
                &overlays,
                &c.imported,
            )
        }
        Level::Column => ekos_govern::lineage::columns(
            &c.index,
            a,
            direction,
            depth,
            &c.column_edges,
            &overlays,
            &c.imported,
        ),
    };
    // What the steps outside the catalog reached, by kind: a reader sees what is not drawn.
    let mut outside: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for id in &g.outside_ids {
        let kind = ledger
            .get_object(id)?
            .map_or_else(|| "unknown".to_string(), |o| o.kind.to_string());
        *outside.entry(kind).or_default() += 1;
    }
    let mut v = json!(g);
    v["outside_kinds"] = json!(outside);
    v["current_compile"] = json!(c.current_known);
    Ok(v)
}

// ── Access policies and requests (RFC 0318 §5–6) ──

use ekos_govern::policies::{Policy, Request, Target, TargetKind};

/// Who owns a policy's or a request's target: a product's owner; an asset's or a domain's domain owners; for a
/// label, every domain owner (a label crosses domains).
pub fn owners_of(c: &Catalog, t: &Target) -> Vec<String> {
    let domain_owners = |name: &str| -> Vec<String> {
        c.domains
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.owners.clone())
            .unwrap_or_default()
    };
    let mut out = match t.kind {
        TargetKind::Product => find_product(c, &t.name)
            .and_then(|(p, _)| p.owner.clone())
            .into_iter()
            .collect(),
        TargetKind::Asset => c
            .index
            .by_qualified_name(&t.name)
            .and_then(|a| c.places.get(&a.id))
            .map(|p| domain_owners(&p.domain))
            .unwrap_or_default(),
        TargetKind::Domain => domain_owners(&t.name),
        TargetKind::Label => c.domains.iter().flat_map(|d| d.owners.clone()).collect(),
    };
    out.sort();
    out.dedup();
    out
}

pub fn target_exists(c: &Catalog, t: &Target) -> bool {
    match t.kind {
        TargetKind::Product => find_product(c, &t.name).is_some(),
        TargetKind::Asset => c
            .index
            .by_qualified_name(&t.name)
            .is_some_and(|a| a.asset_type != AssetType::Column),
        TargetKind::Label => ekos_govern::labels::def(&t.name).is_some(),
        TargetKind::Domain => c.domains.iter().any(|d| d.name == t.name),
    }
}

/// A table asset's columns, for checking masks and row filters by column.
pub fn columns_of(c: &Catalog, t: &Target) -> Option<Vec<String>> {
    if t.kind != TargetKind::Asset {
        return None;
    }
    let prefix = format!("{}.", t.name);
    let cols: Vec<String> = c
        .index
        .assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Column && a.qualified_name.starts_with(&prefix))
        .map(|a| a.name.clone())
        .collect();
    (!cols.is_empty()).then_some(cols)
}

/// Every problem with a policy against the catalog as it is now.
pub fn policy_problems(c: &Catalog, p: &Policy, today: &str) -> Vec<String> {
    let labels: Vec<&str> = ekos_govern::labels::TAXONOMY
        .iter()
        .map(|l| l.name)
        .collect();
    let exists = |t: &Target| target_exists(c, t);
    let columns = |t: &Target| columns_of(c, t);
    p.problems(
        &ekos_govern::policies::Context {
            target_exists: &exists,
            columns: &columns,
            labels: &labels,
        },
        today,
    )
}

fn policy_row(c: &Catalog, p: &Policy, today: &str) -> Value {
    json!({
        "name": p.name, "on": p.on.text(), "to": p.to, "status": p.status(today), "author": p.author,
        "approved_by": p.approval.as_ref().map(|a| &a.by), "expires": p.expires, "from_request": p.from_request,
        "owners": owners_of(c, &p.on),
    })
}

/// `govern_policies`: every policy with its status on `today`, and the note that none is enforced yet.
/// Where the approved policies are applied (RFC 0318 §5.1).
pub const ENFORCED_BY: &[&str] = &[
    "sql-endpoint: lakehouse policies compile, [endpoint] policies",
    "superset: reads the endpoint as the person's role; lakehouse dashboards access",
];

pub fn policies(c: &Catalog, today: &str) -> Value {
    let rows: Vec<Value> = c.policies.iter().map(|p| policy_row(c, p, today)).collect();
    json!({ "total": rows.len(), "policies": rows, "enforced_by": ENFORCED_BY, "note": ekos_govern::policies::NOT_ENFORCED })
}

/// Every version of a policy, oldest first, with the time it was written.
pub fn policy_history(ledger: &dyn KnowledgeReader, name: &str) -> Result<Vec<(String, Policy)>> {
    let mut v: Vec<(String, Policy)> = ledger
        .object_history(&Policy::id(name))
        .map_err(|e| ReadError::Store(e.to_string()))?
        .iter()
        .filter_map(|o| Policy::from_object(o).map(|p| (o.created_at.to_rfc3339(), p)))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(v)
}

/// `govern_policy`: one policy — as written, its status, who owns its target, who may still approve it, what is
/// wrong with it now, its versions and its audit trail.
pub fn policy(c: &Catalog, ledger: &dyn KnowledgeReader, name: &str, today: &str) -> Result<Value> {
    let p = c
        .policies
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| ReadError::NotFound(format!("no policy {name}")))?;
    let history = policy_history(ledger, name)?;
    let versions: Vec<Policy> = history.iter().map(|(_, p)| p.clone()).collect();
    Ok(json!({
        "policy": p,
        "status": p.status(today),
        "owners": owners_of(c, &p.on),
        "not_approver": ekos_govern::policies::authors_since_approval(&versions),
        "problems": policy_problems(c, p, today),
        "digest": p.digest(),
        "history": history.iter().map(|(at, v)| json!({ "at": at, "author": v.author, "status": v.status(today) })).collect::<Vec<_>>(),
        "events": ekos_govern::policies::policy_events(&history),
        "enforced_by": ENFORCED_BY,
        "note": ekos_govern::policies::NOT_ENFORCED,
    }))
}

fn request_row(c: &Catalog, r: &Request, today: &str) -> Value {
    json!({
        "id": r.id, "requester": r.requester, "on": r.on.text(), "purpose": r.purpose, "days": r.days,
        "raised_at": r.raised_at, "state": r.state(today), "policy": r.policy, "expires": r.expires,
        "decided_by": r.approved.as_ref().or(r.refused.as_ref()).map(|a| &a.by),
        "reason": r.refused.as_ref().map(|a| &a.reason),
        "deciders": owners_of(c, &r.on).into_iter().filter(|o| o != &r.requester).collect::<Vec<_>>(),
    })
}

/// `govern_requests`: requests newest first, filtered by `state` and `requester`.
pub fn requests(c: &Catalog, args: &Value, today: &str) -> Result<Value> {
    let state = args.get("state").and_then(Value::as_str);
    let requester = args.get("requester").and_then(Value::as_str);
    let rows: Vec<Value> = c
        .requests
        .iter()
        .filter(|r| requester.is_none_or(|x| r.requester == x))
        .map(|r| request_row(c, r, today))
        .filter(|v| state.is_none_or(|s| v["state"] == s))
        .collect();
    Ok(
        json!({ "total": rows.len(), "requests": rows, "note": ekos_govern::policies::NOT_ENFORCED }),
    )
}

pub fn request_history(ledger: &dyn KnowledgeReader, id: &str) -> Result<Vec<Request>> {
    let mut v: Vec<(String, Request)> = ledger
        .object_history(&Request::object_id(id))
        .map_err(|e| ReadError::Store(e.to_string()))?
        .iter()
        .filter_map(|o| Request::from_object(o).map(|r| (o.created_at.to_rfc3339(), r)))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(v.into_iter().map(|(_, r)| r).collect())
}

/// `govern_request`: one request with who may decide it and its audit trail.
pub fn request(c: &Catalog, ledger: &dyn KnowledgeReader, id: &str, today: &str) -> Result<Value> {
    let r = c
        .requests
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| ReadError::NotFound(format!("no request {id}")))?;
    let mut v = request_row(c, r, today);
    v["events"] = json!(ekos_govern::policies::request_events(&request_history(
        ledger, id
    )?));
    v["note"] = json!(ekos_govern::policies::NOT_ENFORCED);
    Ok(v)
}

/// `govern_audit`: every policy and request event, newest first; `subject` narrows to one (`policy <name>` or
/// `request <id>`), `limit` (default 500). Access decisions at the SQL endpoint are P6.17's and not here yet.
pub fn audit(c: &Catalog, ledger: &dyn KnowledgeReader, args: &Value) -> Result<Value> {
    let subject = args.get("subject").and_then(Value::as_str);
    let mut events = Vec::new();
    for p in &c.policies {
        events.extend(ekos_govern::policies::policy_events(&policy_history(
            ledger, &p.name,
        )?));
    }
    for r in &c.requests {
        events.extend(ekos_govern::policies::request_events(&request_history(
            ledger, &r.id,
        )?));
    }
    events.retain(|e| subject.is_none_or(|s| e.subject == s));
    use ekos_govern::policies::rank;
    events.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then(rank(&b.what).cmp(&rank(&a.what)))
            .then(a.subject.cmp(&b.subject))
    });
    let total = events.len();
    events.truncate(args.get("limit").and_then(Value::as_u64).unwrap_or(500) as usize);
    Ok(json!({
        "total": total, "events": events,
        "not_yet": ["access decisions at the SQL endpoint (who read what, under which policy): recorded once P6.17 enforces policies"],
    }))
}

// ── OpenLineage in (RFC 0317 §5) ──

/// `govern_openlineage`: every run other tools posted — job, run, state, events, each dataset with the asset it
/// matched (or its external asset), what was dropped — and how many imported edges the runs add.
pub fn openlineage_runs(c: &Catalog) -> Value {
    let side = |ds: &[ekos_govern::openlineage::Dataset]| -> Vec<Value> {
        ds.iter()
            .map(|d| {
                let asset = c.imported.matched.get(&d.key());
                json!({
                    "namespace": d.namespace, "name": d.name, "asset": asset,
                    "external": asset.is_some_and(|a| a.starts_with("openlineage/")),
                    "fields": d.fields.len(), "column_lineage": d.column_lineage.len(), "counts": d.counts,
                })
            })
            .collect()
    };
    let runs: Vec<Value> = c
        .ol_runs
        .iter()
        .map(|r| {
            json!({
                "job": format!("{}.{}", r.job_namespace, r.job_name), "run_id": r.run_id, "state": r.state(),
                "events": r.events, "inputs": side(&r.inputs), "outputs": side(&r.outputs), "dropped": r.dropped,
            })
        })
        .collect();
    json!({
        "total": runs.len(),
        "runs": runs,
        "imported_edges": { "tables": c.imported.tables.len(), "columns": c.imported.columns.len() },
        "external_assets": c.imported.externals.len(),
        "note": "imported edges are proposals: they never replace or remove a compiled edge; an imported edge against a compiled one is listed as a contradiction on the lineage page",
    })
}
