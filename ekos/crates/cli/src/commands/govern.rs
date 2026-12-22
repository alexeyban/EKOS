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
        "{} asset(s){}",
        v["total"],
        if items.len() < v["total"].as_u64().unwrap_or(0) as usize {
            format!(", first {}", items.len())
        } else {
            String::new()
        }
    );
    for a in items {
        println!(
            "  {:<8} {}",
            a["type"].as_str().unwrap_or_default(),
            a["qualified_name"].as_str().unwrap_or_default()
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
