//! `ekos govern` (RFC 0315): the governance catalog's assets — search them and read one asset's page. The same
//! answers as the MCP tools `ekos_govern_search` and `ekos_govern_asset` (`ekos-read`'s `govern` module). Reads
//! only; no model call.

use super::store::open_store_read_only;
use anyhow::Result;
use ekos_compiler_core::EkosConfig;
use serde_json::{Value, json};
use std::path::Path;

type Store = Box<dyn ekos_ledger::KnowledgeStore>;

fn open(config: &EkosConfig, cwd: &Path) -> Result<Store> {
    open_store_read_only(config, cwd)
        .map_err(|e| anyhow::anyhow!("{e}\nRun the pipeline (`ekos build` … `ekos commit`) first."))
}

/// The catalog, from `<state>/govern/assets.json` when its key still matches, else built and written there.
/// A cache is a memo, not stored validity: any write to the ledger or a new compile changes the key. Shared with
/// the MCP server.
pub fn catalog(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn ekos_ledger::KnowledgeReader,
) -> Result<ekos_read::govern::Catalog> {
    use ekos_read::govern::{Cached, build_index, cache_key, cache_path};
    // Labels take their evidence from the review's PII items: bring the review state up to date first (it is
    // recomputed only when its own key changed).
    let _ = super::review::review_state(config, cwd, ledger);
    let key = cache_key(config, cwd, ledger)?;
    let path = cache_path(config, cwd);
    let hit = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Cached>(&b).ok())
        .filter(|c| c.key == key);
    let cached = match hit {
        Some(c) => c,
        None => {
            let c = build_index(config, cwd, ledger, key)?;
            // Best effort: a failed write only means the next read builds again.
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(cwd)).and_then(|()| {
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, serde_json::to_vec(&c).unwrap_or_default())?;
                std::fs::rename(&tmp, &path)
            });
            c
        }
    };
    Ok(ekos_read::govern::catalog(config, cwd, cached))
}

pub fn search(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::search(&c, &args)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let items = v["items"].as_array().cloned().unwrap_or_default();
    println!(
        "{} result(s){}",
        v["total"],
        if items.len() < v["total"].as_u64().unwrap_or(0) as usize {
            format!(", first {}", items.len())
        } else {
            String::new()
        }
    );
    for a in items {
        let key = a["qualified_name"]
            .as_str()
            .or_else(|| a["key"].as_str())
            .unwrap_or_default();
        let mut extra: Vec<String> = Vec::new();
        if let Some(st) = a["state"].as_str() {
            extra.push(st.to_string());
        }
        if let Some(q) = a["quality"].as_str() {
            extra.push(format!("quality {q}"));
        }
        if let Some(l) = a["labels"].as_array() {
            extra.push(
                l.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        println!(
            "  {:<8} {} {}",
            a["type"].as_str().unwrap_or_default(),
            key,
            extra.join("  ")
        );
    }
    if !c.current_known {
        println!("note: no compiled model found; objects from earlier compiles may be listed");
    }
    Ok(())
}

pub fn asset(config: &EkosConfig, cwd: &Path, name: &str, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let key = if name.parse::<uuid::Uuid>().is_ok() {
        "id"
    } else {
        "qualified_name"
    };
    let v = ekos_read::govern::asset(&c, ledger.as_ref(), &json!({ key: name }))?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    print!("{}", render(&v));
    Ok(())
}

/// `ekos govern lineage <name>`: the asset's lineage, upstream steps first.
pub fn lineage(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    mut args: Value,
    json_out: bool,
) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let key = if name.parse::<uuid::Uuid>().is_ok() {
        "id"
    } else {
        "qualified_name"
    };
    args[key] = json!(name);
    let v = ekos_read::govern::lineage(&c, ledger.as_ref(), &args)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    for n in v["nodes"].as_array().into_iter().flatten() {
        let labels: Vec<String> = n["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(s)
            .collect();
        println!(
            "{:>3}  {:<10} {}{}{}",
            n["step"],
            s(&n["layer"]),
            s(&n["name"]),
            if labels.is_empty() {
                String::new()
            } else {
                format!("  [{}]", labels.join(", "))
            },
            n["quality"]
                .as_str()
                .map(|q| format!("  quality {q}"))
                .unwrap_or_default()
        );
    }
    println!(
        "{} node(s), {} edge(s){}{}",
        v["nodes"].as_array().map_or(0, Vec::len),
        v["edges"].as_array().map_or(0, Vec::len),
        if v["truncated"] == true {
            ", cut at the node limit"
        } else {
            ""
        },
        match v["outside"].as_u64() {
            Some(0) | None => String::new(),
            Some(n) => format!(", {n} step(s) to objects outside the catalog"),
        }
    );
    Ok(())
}

fn render(p: &Value) -> String {
    let a = &p["asset"];
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out = format!(
        "{} {}\n  id {}  system {}  layer {}\n",
        s(&a["type"]),
        s(&a["qualified_name"]),
        s(&a["id"]),
        s(&a["system"]),
        s(&a["layer"])
    );
    for d in p["description"].as_array().into_iter().flatten() {
        out += &format!("  {} ({})\n", s(&d["text"]), s(&d["source"]));
    }
    if let Some(m) = p["about"].as_object().filter(|m| !m.is_empty()) {
        out += &format!(
            "  {}\n",
            m.iter()
                .map(|(k, v)| format!(
                    "{k}: {}",
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string())
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let cols = p["columns"].as_array().cloned().unwrap_or_default();
    if !cols.is_empty() {
        out += &format!("columns ({})\n", cols.len());
        for c in &cols {
            let review: Vec<String> = c["review"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    format!(
                        "{} {}",
                        s(&r["subject"]),
                        r["facts"]["class"].as_str().unwrap_or("")
                    )
                })
                .collect();
            out += &format!(
                "  {:<30} {:<14} {}{}\n",
                s(&c["name"]),
                s(&c["data_type"]),
                s(&c["description"]),
                if review.is_empty() {
                    String::new()
                } else {
                    format!("  [{}]", review.join("; "))
                }
            );
        }
    }
    let l = &p["lineage"];
    for (k, t) in [
        ("upstream", "upstream_total"),
        ("downstream", "downstream_total"),
        ("references", "references_total"),
    ] {
        let n = l[t].as_u64().unwrap_or(0);
        if n > 0 {
            out += &format!("{k} ({n})\n");
            for x in l[k].as_array().into_iter().flatten() {
                out += &format!("  {:<16} {}\n", s(&x["via"]), s(&x["name"]));
            }
        }
    }
    let elsewhere = p["elsewhere"].as_array().cloned().unwrap_or_default();
    if !elsewhere.is_empty() {
        out += "elsewhere (unconfirmed, by name)\n";
        for x in &elsewhere {
            out += &format!("  {:<16} {}\n", s(&x["via"]), s(&x["name"]));
        }
    }
    for r in p["review"].as_array().into_iter().flatten() {
        out += &format!(
            "review {}: proposed {} decision {}\n",
            s(&r["subject"]),
            r["proposed"],
            r["decision"]
        );
    }
    for so in p["approvals"].as_array().into_iter().flatten() {
        out += &format!(
            "sign-off {}: {}{} ({} of {} decided)\n",
            s(&so["subject"]),
            s(&so["state"]),
            so["signed_by"]
                .as_str()
                .map(|b| format!(" by {b}"))
                .unwrap_or_default(),
            so["decided"],
            so["items"]
        );
    }
    out += &format!(
        "evidence: {} record(s)\nnot yet: {}\n",
        p["evidence"].as_array().map_or(0, Vec::len),
        p["not_yet"]
            .as_array()
            .into_iter()
            .flatten()
            .map(s)
            .collect::<Vec<_>>()
            .join(", ")
    );
    out
}

// ── Domains (RFC 0315 §4) ──

fn person(by: Option<String>) -> Result<String> {
    by.filter(|b| !b.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("who is this? Pass --as <you>"))
}

fn current_domain(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
) -> Result<Option<ekos_govern::domains::Domain>> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    Ok(c.domains.into_iter().find(|d| d.name == name))
}

fn write_domain(config: &EkosConfig, cwd: &Path, d: &ekos_govern::domains::Domain) -> Result<()> {
    let ledger = super::store::open_store(config, cwd)?;
    ledger.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "govern".into(),
        source_artifact_id: None,
    }));
    ledger.append_object(&d.to_object())?;
    Ok(())
}

pub fn domain_list(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::domains(&c);
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |v: &Value| {
        v.as_array()
            .into_iter()
            .flatten()
            .map(s)
            .collect::<Vec<_>>()
            .join(", ")
    };
    for d in v["domains"].as_array().into_iter().flatten() {
        println!(
            "{} [{}] — {} asset(s){}",
            s(&d["name"]),
            s(&d["state"]),
            d["assets"],
            if d["also_matched_elsewhere"].as_u64().unwrap_or(0) > 0 {
                format!(
                    ", {} also matched by another domain",
                    d["also_matched_elsewhere"]
                )
            } else {
                String::new()
            }
        );
        println!(
            "  owners: {}   stewards: {}",
            list(&d["owners"]),
            list(&d["stewards"])
        );
        println!("  rules: {}", list(&d["rules"]));
    }
    println!("unassigned: {} asset(s)", v["unassigned"]);
    Ok(())
}

pub fn domain_suggest(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::suggest(&c, ledger.as_ref())?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    for x in v["suggestions"].as_array().into_iter().flatten() {
        let rules: Vec<&str> = x["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let shown = if rules.len() > 4 {
            format!("{} … ({} rules)", rules[..4].join(" "), rules.len())
        } else {
            rules.join(" ")
        };
        println!(
            "{:<24} {:>5} asset(s)  {:<11} {}",
            x["name"].as_str().unwrap_or_default(),
            x["assets"],
            x["method"].as_str().unwrap_or_default(),
            shown
        );
    }
    Ok(())
}

/// What `ekos govern domain add` and `remove` change.
pub struct DomainChange {
    pub description: Option<String>,
    pub owners: Vec<String>,
    pub stewards: Vec<String>,
    pub rules: Vec<String>,
}

/// `ekos govern domain add`: creates a domain, or adds owners, stewards and rules to it (a new version). An
/// admin's act (catalogue class admin); a rule change leaves a confirmed membership stale until its owner
/// confirms again.
pub fn domain_add(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    change: DomainChange,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    anyhow::ensure!(
        !name.trim().is_empty() && !name.contains('/'),
        "a domain's name is one word or phrase, without `/`"
    );
    let rules = change
        .rules
        .iter()
        .map(|r| ekos_govern::domains::Rule::parse(r).map_err(anyhow::Error::msg))
        .collect::<Result<Vec<_>>>()?;
    let mut d = current_domain(config, cwd, name)?.unwrap_or(ekos_govern::domains::Domain {
        name: name.to_string(),
        description: String::new(),
        owners: vec![],
        stewards: vec![],
        rules: vec![],
        confirmation: None,
        changed_by: String::new(),
    });
    if let Some(t) = change.description {
        d.description = t;
    }
    for o in change.owners {
        if !d.owners.contains(&o) {
            d.owners.push(o);
        }
    }
    for s in change.stewards {
        if !d.stewards.contains(&s) {
            d.stewards.push(s);
        }
    }
    for r in rules {
        if !d.rules.contains(&r) {
            d.rules.push(r);
        }
    }
    d.changed_by = by;
    write_domain(config, cwd, &d)?;
    println!(
        "domain {} [{:?}]: {} owner(s), {} steward(s), {} rule(s)",
        d.name,
        d.state(),
        d.owners.len(),
        d.stewards.len(),
        d.rules.len()
    );
    Ok(())
}

/// `ekos govern domain remove`: takes rules, owners or stewards off a domain (a new version).
pub fn domain_remove(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    change: DomainChange,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let mut d =
        current_domain(config, cwd, name)?.ok_or_else(|| anyhow::anyhow!("no domain {name}"))?;
    let rules = change
        .rules
        .iter()
        .map(|r| ekos_govern::domains::Rule::parse(r).map_err(anyhow::Error::msg))
        .collect::<Result<Vec<_>>>()?;
    let before = (d.rules.len(), d.owners.len(), d.stewards.len());
    d.rules.retain(|r| !rules.contains(r));
    d.owners.retain(|o| !change.owners.contains(o));
    d.stewards.retain(|s| !change.stewards.contains(s));
    anyhow::ensure!(
        before != (d.rules.len(), d.owners.len(), d.stewards.len()),
        "nothing to remove: no such rule, owner or steward on {name}"
    );
    d.changed_by = by;
    write_domain(config, cwd, &d)?;
    println!(
        "domain {} [{:?}]: {} owner(s), {} steward(s), {} rule(s)",
        d.name,
        d.state(),
        d.owners.len(),
        d.stewards.len(),
        d.rules.len()
    );
    Ok(())
}

/// `ekos govern domain confirm <name> --as <owner>` — **human-only** (`review_guard::HUMAN_ONLY`): the domain's
/// owner confirms its membership as the rules and owners are now. Only someone listed as an owner may.
pub fn domain_confirm(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let mut d =
        current_domain(config, cwd, name)?.ok_or_else(|| anyhow::anyhow!("no domain {name}"))?;
    anyhow::ensure!(
        !d.owners.is_empty(),
        "{name} has no owner; an admin adds one first (`ekos govern domain add {name} --owner …`)"
    );
    anyhow::ensure!(
        d.owners.contains(&by),
        "{by} is not an owner of {name} (owners: {})",
        d.owners.join(", ")
    );
    anyhow::ensure!(
        !d.rules.is_empty(),
        "{name} has no membership rule to confirm"
    );
    d.confirmation = Some(ekos_govern::domains::Confirmation {
        by: by.clone(),
        at: chrono::Utc::now().to_rfc3339(),
        digest: d.digest(),
    });
    d.changed_by = by;
    write_domain(config, cwd, &d)?;
    println!(
        "domain {}: membership confirmed ({} rule(s))",
        d.name,
        d.rules.len()
    );
    Ok(())
}

// ── Glossary (RFC 0316 §2) ──

fn split_key(key: &str) -> Result<(String, String)> {
    let (d, n) = key
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("`{key}`: a term is named <domain>/<name>"))?;
    anyhow::ensure!(
        !d.trim().is_empty() && !n.trim().is_empty(),
        "`{key}`: a term is named <domain>/<name>"
    );
    Ok((d.trim().to_string(), n.trim().to_string()))
}

fn write_term(config: &EkosConfig, cwd: &Path, t: &ekos_govern::glossary::Term) -> Result<()> {
    let ledger = super::store::open_store(config, cwd)?;
    ledger.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "govern".into(),
        source_artifact_id: None,
    }));
    ledger.append_object(&t.to_object())?;
    Ok(())
}

pub fn term_list(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::terms(&c, &args)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    for t in v["terms"].as_array().into_iter().flatten() {
        println!(
            "{:<40} [{}] {}",
            t["term"].as_str().unwrap_or_default(),
            t["status"].as_str().unwrap_or_default(),
            t["definition"].as_str().unwrap_or_default()
        );
    }
    println!("{} term(s)", v["total"]);
    Ok(())
}

pub fn term_show(config: &EkosConfig, cwd: &Path, key: &str, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::term(&c, ledger.as_ref(), key)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    println!(
        "{} [{}]\n  {}",
        s(&v["term"]),
        s(&v["status"]),
        s(&v["definition"])
    );
    println!(
        "  owner: {}  synonyms: {}  source: {}",
        s(&v["owner"]),
        v["synonyms"],
        s(&v["source"])
    );
    for l in v["links"].as_array().into_iter().flatten() {
        println!("  link: {} ({})", s(&l["asset"]), s(&l["how"]));
    }
    if let Some(m) = v["impact"].as_object() {
        println!("a change affects:");
        for (kind, list) in m {
            println!(
                "  {kind} ({}): {}",
                list.as_array().map_or(0, Vec::len),
                list.as_array()
                    .into_iter()
                    .flatten()
                    .map(s)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    println!("history:");
    for h in v["history"].as_array().into_iter().flatten() {
        println!(
            "  {} {} by {}: {}",
            s(&h["at"]),
            s(&h["status"]),
            s(&h["changed_by"]),
            s(&h["definition"])
        );
    }
    Ok(())
}

pub fn term_propose(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::term_proposals(config, cwd, &c, ledger.as_ref())?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    if v["semantics"] == false {
        println!(
            "note: no business meanings were derived (`[semantics] enabled = true`, then commit)"
        );
    }
    for p in v["proposals"].as_array().into_iter().flatten() {
        let links: Vec<&str> = p["links"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["asset"].as_str())
            .collect();
        println!(
            "{} [{}] {}\n  source {}  links: {}{}",
            p["name"].as_str().unwrap_or_default(),
            p["status"].as_str().unwrap_or_default(),
            p["definition"].as_str().unwrap_or_default(),
            p["source"].as_str().unwrap_or_default(),
            links.join(", "),
            p["existing"]
                .as_str()
                .map(|e| format!("  (in the glossary as {e})"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

/// What `ekos govern term add` sets or adds.
pub struct TermChange {
    pub definition: Option<String>,
    pub synonyms: Vec<String>,
    pub parent: Option<String>,
    pub owner: Option<String>,
    pub links: Vec<String>,
    /// A business meaning's id: its definition, links and source fill what is not given.
    pub from_concept: Option<String>,
}

/// `ekos govern term add <domain>/<name>`: a draft term, or a new version of one (an edit of an approved term
/// leaves it `changed` until approved again). The domain must exist; links must name assets.
pub fn term_add(
    config: &EkosConfig,
    cwd: &Path,
    key: &str,
    change: TermChange,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let (domain, name) = split_key(key)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    anyhow::ensure!(
        c.domains.iter().any(|d| d.name == domain),
        "no domain {domain}; an admin creates it first (`ekos govern domain add`)"
    );
    let mut t = c
        .terms
        .iter()
        .find(|t| t.domain == domain && t.name == name)
        .cloned()
        .unwrap_or(ekos_govern::glossary::Term {
            domain,
            name,
            definition: String::new(),
            synonyms: vec![],
            parent: None,
            owner: None,
            links: vec![],
            source: "person".into(),
            approval: None,
            deprecated: None,
            changed_by: String::new(),
        });
    if let Some(id) = &change.from_concept {
        let props = ekos_read::govern::term_proposals(config, cwd, &c, ledger.as_ref())?;
        let p = props["proposals"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| {
                p["source"]
                    .as_str()
                    .is_some_and(|s| s.ends_with(id.as_str()))
            })
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "no business meaning {id} among the proposals (`ekos govern term propose`)"
                )
            })?;
        if t.definition.is_empty() {
            t.definition = p["definition"].as_str().unwrap_or_default().to_string();
        }
        for l in p["links"].as_array().into_iter().flatten() {
            let link: ekos_govern::glossary::Link = serde_json::from_value(l.clone())?;
            if !t.links.contains(&link) {
                t.links.push(link);
            }
        }
        if t.source == "person" {
            t.source = p["source"].as_str().unwrap_or_default().to_string();
        }
    }
    if let Some(d) = change.definition {
        t.definition = d;
    }
    for s in change.synonyms {
        if !t.synonyms.contains(&s) {
            t.synonyms.push(s);
        }
    }
    if change.parent.is_some() {
        t.parent = change.parent;
    }
    if change.owner.is_some() {
        t.owner = change.owner;
    }
    for asset in change.links {
        anyhow::ensure!(
            c.index.by_qualified_name(&asset).is_some(),
            "no asset {asset} (`ekos govern search`)"
        );
        let link = ekos_govern::glossary::Link {
            asset,
            how: "person".into(),
        };
        if !t.links.iter().any(|l| l.asset == link.asset) {
            t.links.push(link);
        }
    }
    t.changed_by = by;
    write_term(config, cwd, &t)?;
    println!(
        "term {} [{:?}]: {} link(s)",
        t.key(),
        t.status(),
        t.links.len()
    );
    Ok(())
}

/// Who may approve or deprecate a term: its owner, or an owner of its domain.
fn may_decide(
    c: &ekos_read::govern::Catalog,
    t: &ekos_govern::glossary::Term,
    by: &str,
) -> Result<()> {
    let domain_owners: Vec<String> = c
        .domains
        .iter()
        .find(|d| d.name == t.domain)
        .map(|d| d.owners.clone())
        .unwrap_or_default();
    anyhow::ensure!(
        t.owner.as_deref() == Some(by) || domain_owners.iter().any(|o| o == by),
        "{by} may not decide {}: its owner ({}) or an owner of {} ({}) does",
        t.key(),
        t.owner.as_deref().unwrap_or("none"),
        t.domain,
        domain_owners.join(", ")
    );
    Ok(())
}

fn decided_term(
    config: &EkosConfig,
    cwd: &Path,
    key: &str,
    by: &str,
) -> Result<ekos_govern::glossary::Term> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let t = c
        .terms
        .iter()
        .find(|t| t.key() == key)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no term {key}"))?;
    may_decide(&c, &t, by)?;
    Ok(t)
}

/// `ekos govern term approve <domain>/<name> --as <person>` — **human-only** (`review_guard::HUMAN_ONLY`): the
/// approval is bound to the term's definition, synonyms, parent and links as they are now.
pub fn term_approve(config: &EkosConfig, cwd: &Path, key: &str, by: Option<String>) -> Result<()> {
    let by = person(by)?;
    let mut t = decided_term(config, cwd, key, &by)?;
    anyhow::ensure!(
        !t.definition.trim().is_empty(),
        "{key} has no definition to approve"
    );
    t.approval = Some(ekos_govern::glossary::Approval {
        by: by.clone(),
        at: chrono::Utc::now().to_rfc3339(),
        digest: t.digest(),
    });
    t.deprecated = None;
    t.changed_by = by;
    write_term(config, cwd, &t)?;
    println!("term {}: approved", t.key());
    Ok(())
}

/// `ekos govern term deprecate <domain>/<name> --as <person>` — **human-only**: the term stays, with its history.
pub fn term_deprecate(
    config: &EkosConfig,
    cwd: &Path,
    key: &str,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let mut t = decided_term(config, cwd, key, &by)?;
    t.deprecated = Some(ekos_govern::glossary::Approval {
        by: by.clone(),
        at: chrono::Utc::now().to_rfc3339(),
        digest: t.digest(),
    });
    t.changed_by = by;
    write_term(config, cwd, &t)?;
    println!("term {}: deprecated", t.key());
    Ok(())
}

// ── Labels (RFC 0316 §4) ──

pub fn label_list(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::labels(&c, &args)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    if v["review_state"] == false {
        println!(
            "note: no review state; run `ekos review status` (labels take their evidence from the PII review)"
        );
    }
    for l in v["per_label"].as_array().into_iter().flatten() {
        println!(
            "{:<16} {:>5} own  {:>5} propagated",
            l["label"].as_str().unwrap_or_default(),
            l["own"],
            l["propagated"]
        );
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    for p in v["labels"].as_array().into_iter().flatten().take(200) {
        println!(
            "  {:<10} {:<14} {:<10} {}",
            s(&p["state"]),
            s(&p["label"]),
            s(&p["origin"]),
            s(&p["node"])
        );
    }
    if v["total"].as_u64().unwrap_or(0) > 200 {
        println!("  … {} in all (--json for every one)", v["total"]);
    }
    for e in v["exceptions"].as_array().into_iter().flatten() {
        println!(
            "exception {} {}: {}",
            s(&e["label"]),
            s(&e["node"]),
            s(&e["reason"])
        );
    }
    Ok(())
}

pub fn label_taxonomy(json_out: bool) -> Result<()> {
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&ekos_govern::labels::TAXONOMY)?
        );
        return Ok(());
    }
    for d in ekos_govern::labels::TAXONOMY {
        println!("{:<16} {:<12} {}", d.name, d.family, d.level);
    }
    Ok(())
}

fn label_decision(
    config: &EkosConfig,
    cwd: &Path,
    node: &str,
    label: &str,
    state: &str,
    reason: String,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    anyhow::ensure!(
        ekos_govern::labels::def(label).is_some(),
        "`{label}` is no label of the taxonomy (`ekos govern label taxonomy`)"
    );
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    anyhow::ensure!(
        c.labels
            .labels
            .iter()
            .any(|p| p.node == node && p.label == label),
        "{node} does not carry {label}; `ekos govern label list --label {label}` lists where it is"
    );
    let d = ekos_govern::labels::Decision {
        node: node.into(),
        label: label.into(),
        state: state.into(),
        reason,
        by,
        at: chrono::Utc::now().to_rfc3339(),
    };
    let w = super::store::open_store(config, cwd)?;
    w.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "govern".into(),
        source_artifact_id: None,
    }));
    w.append_object(&d.to_object())?;
    println!("{label} on {node}: {state}");
    Ok(())
}

/// `ekos govern label confirm <column> <label> --as <person>` — **human-only** (`review_guard::HUMAN_ONLY`).
pub fn label_confirm(
    config: &EkosConfig,
    cwd: &Path,
    node: &str,
    label: &str,
    reason: Option<String>,
    by: Option<String>,
) -> Result<()> {
    label_decision(
        config,
        cwd,
        node,
        label,
        "confirmed",
        reason.unwrap_or_default(),
        by,
    )
}

/// `ekos govern label downgrade <column> <label> --reason <why> --as <person>` — **human-only**: only a person takes a
/// label off (the RFC 0157 rule), always with the reason; propagation stops there and the reason is shown.
pub fn label_downgrade(
    config: &EkosConfig,
    cwd: &Path,
    node: &str,
    label: &str,
    reason: Option<String>,
    by: Option<String>,
) -> Result<()> {
    let reason = reason.filter(|r| !r.trim().is_empty()).ok_or_else(|| {
        anyhow::anyhow!("a downgrade needs --reason: what removes the reason for the label here")
    })?;
    label_decision(config, cwd, node, label, "downgraded", reason, by)
}

// ── Quality (RFC 0318 §2–3) ──

/// `ekos govern quality`: tables worst first with their score, and the roll-up per domain.
pub fn quality(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::quality(&c, &args)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or("-").to_string();
    let pct = |v: &Value| {
        v.as_f64()
            .map(|x| format!("{:.1}%", x * 100.0))
            .unwrap_or_else(|| "-".into())
    };
    println!(
        "{} rules; {} tables without a rule",
        v["rules"], v["tables_without_rules"]
    );
    for d in v["domains"].as_array().into_iter().flatten() {
        println!(
            "domain {:<24} {:>7} {:<10} {:<8} {} rules: {} passed, {} failed, {} not run",
            s(&d["domain"]),
            pct(&d["score"]),
            s(&d["state"]),
            s(&d["band"]),
            d["rules"],
            d["passed"],
            d["failed"],
            d["not_run"]
        );
    }
    for a in v["assets"].as_array().into_iter().flatten() {
        let sc = &a["score"];
        if sc["state"] == "no_rules" {
            continue;
        }
        println!(
            "  {:>7} {:<10} {:<8} {}",
            pct(&sc["score"]),
            s(&sc["state"]),
            s(&sc["band"]),
            s(&a["asset"])
        );
        for w in sc["worst"].as_array().into_iter().flatten().take(3) {
            println!(
                "           {} {} on {}: {}",
                s(&w["result"]["outcome"]),
                s(&w["check"]),
                s(&w["asset"]),
                s(&w["result"]["basis"])
            );
        }
    }
    Ok(())
}

// ── Estate health (RFC 0318 §7) ──

/// The open count the latest commit wrote to the conflicts manifest (`<state>/conflicts/current.json`), if any.
fn open_conflicts(config: &EkosConfig, cwd: &Path) -> Option<u64> {
    let b = std::fs::read(ekos_read::conflicts::manifest_path(config, cwd)).ok()?;
    serde_json::from_slice::<Value>(&b).ok()?["open"].as_u64()
}

/// `ekos govern health`: per domain coverage and list counts; with `--list`, the items and their actions.
pub fn health(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::health(&c, &args, open_conflicts(config, cwd))?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or("-").to_string();
    if let Some(l) = v.get("list") {
        println!(
            "{} {} of {}",
            l["total"],
            s(&l["name"]),
            l["domain"].as_str().unwrap_or("every domain")
        );
        for i in l["items"].as_array().into_iter().flatten() {
            println!(
                "  {:<60} {} → {}",
                s(&i["subject"]),
                s(&i["detail"]),
                s(&i["action"]["words"])
            );
        }
        return Ok(());
    }
    for d in v["domains"].as_array().into_iter().flatten() {
        let n = |k: &str| d[k].as_u64().unwrap_or(0);
        println!(
            "{}: {}/{} assets owned, {}/{} columns described, {}/{} terms approved, {}/{} labels confirmed",
            s(&d["domain"]),
            n("owned"),
            n("assets"),
            n("described"),
            n("columns"),
            n("approved_terms"),
            n("terms"),
            n("labels_confirmed"),
            n("labels_own")
        );
        let counts: Vec<String> = d["counts"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, c)| c.as_u64().unwrap_or(0) > 0)
            .map(|(k, c)| format!("{k} {c}"))
            .collect();
        if !counts.is_empty() {
            println!("  {}", counts.join(", "));
        }
    }
    let e = &v["estate"];
    println!(
        "estate: {} open conflicts, {} stale sign-offs",
        e["open_conflicts"]
            .as_u64()
            .map_or_else(|| "unknown".to_string(), |n| format!("{n}")),
        e["stale_signoffs"].as_array().map_or(0, Vec::len)
    );
    Ok(())
}

// ── Data products (RFC 0318 §4) ──

fn write_product(
    config: &EkosConfig,
    cwd: &Path,
    p: &ekos_govern::products::Product,
) -> Result<()> {
    let ledger = super::store::open_store(config, cwd)?;
    ledger.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "govern".into(),
        source_artifact_id: None,
    }));
    ledger.append_object(&p.to_object())?;
    Ok(())
}

pub fn product_list(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::products(&c);
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or("-").to_string();
    for p in v["products"].as_array().into_iter().flatten() {
        let score = p["quality"]["score"]
            .as_f64()
            .map(|x| format!("{:.1}%", x * 100.0))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<36} {:<10} owner {:<12} quality {:>6} {}",
            s(&p["name"]),
            s(&p["status"]),
            s(&p["owner"]),
            score,
            s(&p["purpose"])
        );
        let missing: Vec<&str> = p["missing_for_publication"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !missing.is_empty() {
            println!("{:<36} to publish it needs: {}", "", missing.join(", "));
        }
    }
    println!("{} product(s)", v["total"]);
    Ok(())
}

pub fn product_show(config: &EkosConfig, cwd: &Path, name: &str, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::product(&c, ledger.as_ref(), name)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or("-").to_string();
    let p = &v["product"];
    println!(
        "{} [{}]\n{}",
        s(&p["name"]),
        s(&v["status"]),
        s(&p["purpose"])
    );
    println!("owner {}  domain {}", s(&p["owner"]), s(&p["domain"]));
    for t in p["contents"].as_array().into_iter().flatten() {
        println!("  {:<9} {}", s(&t["role"]), s(&t["asset"]));
    }
    println!(
        "reads: {}",
        p["reads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    );
    let sp = &p["spec"];
    println!(
        "specification {} approved by {} at {}; model merged by {} — built from it: {}",
        s(&sp["path"]),
        s(&sp["approved_by"]),
        s(&sp["approved_at"]),
        s(&sp["merged_by"]),
        sp["model_matches_spec"]
    );
    let q = &v["quality"];
    println!(
        "quality {} {} ({} of {} rules passed)",
        q["score"]
            .as_f64()
            .map(|x| format!("{:.1}%", x * 100.0))
            .unwrap_or_else(|| "-".into()),
        s(&q["state"]),
        q["passed"],
        q["rules"]
    );
    for f in v["service_levels"]["freshness_observed"]
        .as_array()
        .into_iter()
        .flatten()
    {
        println!("last gold run {} ({})", s(&f["last_run"]), s(&f["status"]));
    }
    println!(
        "access: {}",
        if p["access"].as_str().unwrap_or_default().is_empty() {
            "not stated by the owner".to_string()
        } else {
            s(&p["access"])
        }
    );
    let missing: Vec<&str> = v["missing_for_publication"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !missing.is_empty() {
        println!("to publish it needs: {}", missing.join(", "));
    }
    Ok(())
}

#[derive(Default)]
pub struct ProductChange {
    pub purpose: Option<String>,
    pub owner: Option<String>,
    pub domain: Option<String>,
    pub access: Option<String>,
    pub terms: Vec<String>,
}

/// `ekos govern product add <name>`: write the draft (from its mart's approved specification) or a new version of a
/// written product. An edit of a published product leaves it `changed` until its owner publishes again.
pub fn product_add(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    change: ProductChange,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let (base, _) = ekos_read::govern::find_product(&c, name)
        .ok_or_else(|| anyhow::anyhow!("no product {name}: a product is drafted from a mart's approved specification (`ekos govern product list`)"))?;
    let mut p = base.clone();
    if let Some(d) = &change.domain {
        anyhow::ensure!(c.domains.iter().any(|x| &x.name == d), "no domain {d}");
        p.domain = Some(d.clone());
    }
    for k in &change.terms {
        anyhow::ensure!(
            c.terms.iter().any(|t| &t.key() == k),
            "no term {k} (`ekos govern term list`)"
        );
        if !p.terms.contains(k) {
            p.terms.push(k.clone());
        }
    }
    if let Some(x) = change.purpose {
        p.purpose = x;
    }
    if let Some(x) = change.owner {
        p.owner = Some(x);
    }
    if let Some(x) = change.access {
        p.access = x;
    }
    p.changed_by = by;
    write_product(config, cwd, &p)?;
    let status = serde_json::to_value(p.status())?;
    println!(
        "product {}: {}",
        p.name,
        status.as_str().unwrap_or_default()
    );
    Ok(())
}

/// `ekos govern product publish <name> --as <owner>` — **human-only**, and only by the product's owner. Refused
/// while anything publication needs is missing (an owner, a purpose, how to get access, an approved specification
/// whose model was built from it).
pub fn product_publish(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let (base, written) = ekos_read::govern::find_product(&c, name)
        .ok_or_else(|| anyhow::anyhow!("no product {name}"))?;
    anyhow::ensure!(
        written,
        "{name} is a proposal: write it first (`ekos govern product add {name} --owner … --access …`)"
    );
    anyhow::ensure!(
        base.owner.as_deref() == Some(by.as_str()),
        "only the product's owner publishes it ({})",
        base.owner.as_deref().unwrap_or("no owner yet")
    );
    let missing = base.missing_for_publication();
    anyhow::ensure!(
        missing.is_empty(),
        "{name} cannot be published yet: it needs {}",
        missing.join(", ")
    );
    let mut p = base.clone();
    p.publication = Some(ekos_govern::products::Publication {
        by: by.clone(),
        at: chrono::Utc::now().to_rfc3339(),
        digest: p.digest(),
    });
    p.changed_by = by;
    write_product(config, cwd, &p)?;
    println!("product {}: published", p.name);
    Ok(())
}

/// `ekos govern home --json`: the catalog home in one read (the console's Catalog page).
pub fn home(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::home(&c)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    println!(
        "{} assets; by type {}",
        v["assets"]["total"], v["assets"]["by_type"]
    );
    println!(
        "domains: {}",
        v["domains"]["domains"].as_array().map_or(0, Vec::len)
    );
    println!(
        "quality: {} rules; per domain {}",
        v["quality"]["rules"], v["quality"]["domains"]
    );
    println!("products: {}", v["products"].as_array().map_or(0, Vec::len));
    println!("terms: {}", v["terms"]["by_status"]);
    println!("labels: {}", v["labels"]["per_label"]);
    Ok(())
}
