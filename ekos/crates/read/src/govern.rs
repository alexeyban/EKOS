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
pub const INDEX_VERSION: u32 = 14;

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
    Ok(Cached {
        key,
        current_known: current.is_some(),
        duplicates: index.duplicates,
        assets: index.assets,
        domains: ekos_govern::domains::latest(&list),
        terms: ekos_govern::glossary::latest(&list),
        column_edges: edges,
        label_decisions: ekos_govern::labels::latest(&list),
        rules,
        runs,
        checks,
        products: ekos_govern::products::latest(&list),
        product_drafts,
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

/// `govern_search`: assets whose name or qualified name contains `q` (case ignored), best match first: the exact
/// name, then a name that starts with it, then one that contains it, then the qualified name. Filters `type`,
/// `system`, `layer`, `domain` (a name, or `unassigned`). Ranking over descriptions, terms and products is P6.10.
pub fn search(c: &Catalog, args: &Value) -> Result<Value> {
    let q = args
        .get("q")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let limit = bounded_arg(args, "limit", 20, 1, 500)? as usize;
    let want_type = match args.get("type").and_then(Value::as_str) {
        Some(t) => Some(AssetType::parse(t).ok_or_else(|| {
            ReadError::Argument(format!(
                "type {t}: one of system, table, view, column, routine, mart, code"
            ))
        })?),
        None => None,
    };
    let system = args.get("system").and_then(Value::as_str);
    // A domain's name, or `unassigned`.
    let domain = args.get("domain").and_then(Value::as_str);
    let in_domain = |a: &Asset| match (domain, c.places.get(&a.id)) {
        (None, _) => true,
        (Some("unassigned"), p) => p.is_none(),
        (Some(d), Some(p)) => p.domain == d,
        (Some(_), None) => false,
    };
    let layer = args.get("layer").and_then(Value::as_str);
    let mut hits: Vec<(u8, &Asset)> = c
        .index
        .assets
        .iter()
        .filter(|a| want_type.is_none_or(|t| a.asset_type == t))
        .filter(|a| system.is_none_or(|s| a.system == s))
        .filter(|a| in_domain(a))
        .filter(|a| {
            layer.is_none_or(|l| {
                serde_json::to_value(&a.layer)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .as_deref()
                    == Some(l)
            })
        })
        .filter_map(|a| {
            let (name, qn) = (a.name.to_lowercase(), a.qualified_name.to_lowercase());
            let rank = if q.is_empty() || name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else if qn.contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, a))
        })
        .collect();
    hits.sort_by(|x, y| {
        (x.0, x.1.asset_type, &x.1.qualified_name).cmp(&(y.0, y.1.asset_type, &y.1.qualified_name))
    });
    let total = hits.len();
    let items: Vec<Value> = hits
        .into_iter()
        .take(limit)
        .map(|(_, a)| summary(a, c.places.get(&a.id)))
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
    let versions: Vec<Value> = ledger
        .object_history(&id)?
        .iter()
        .filter_map(|o| Term::from_object(o).map(|v| json!({ "at": o.created_at.to_rfc3339(), "status": v.status(), "definition": v.definition, "changed_by": v.changed_by })))
        .collect();
    let rels_of = |id: &KirId| ledger.relationships_for(id).unwrap_or_default();
    let impact = ekos_govern::glossary::impact(&c.index, t, &rels_of, 4);
    let mut v = term_summary(t);
    v["history"] = json!(versions);
    v["impact"] = json!(impact);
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
    }))
}
