//! `ekos govern policy|request|audit` (RFC 0318 §5–6, P6.15): access policies written by the target's owner and
//! approved by a second person, access requests decided by the owner, and the audit trail of both. Nothing here is
//! enforced yet — P6.17 compiles approved policies for the SQL endpoint — and every read says so.
//!
//! Human-only (`review_guard::HUMAN_ONLY`): `policy_approve`, `policy_withdraw`, `request_approve`,
//! `request_refuse`. MCP names none of them.

use super::govern::catalog;
use super::store::open_store_read_only;
use anyhow::{Context as _, Result};
use ekos_compiler_core::EkosConfig;
use ekos_govern::policies::{
    Act, Grantee, Policy, PolicyStatus, Request, Spec, Target, TargetKind,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

type Store = Box<dyn ekos_ledger::KnowledgeStore>;

fn open(config: &EkosConfig, cwd: &Path) -> Result<Store> {
    open_store_read_only(config, cwd)
        .map_err(|e| anyhow::anyhow!("{e}\nRun the pipeline (`ekos build` … `ekos commit`) first."))
}

fn person(by: Option<String>) -> Result<String> {
    by.filter(|b| !b.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("who is this? Pass --as <you>"))
}

fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn append(config: &EkosConfig, cwd: &Path, objects: &[ekos_kir::KirObject]) -> Result<()> {
    let w = super::store::open_store(config, cwd)?;
    w.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "govern".into(),
        source_artifact_id: None,
    }));
    for o in objects {
        w.append_object(o)?;
    }
    Ok(())
}

fn print(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("-").to_string()
}

/// A row filter is one SQL expression over the target table's own columns: no subquery, nothing after it.
pub fn check_row_filter(filter: &str, columns: Option<&[String]>) -> Result<()> {
    use sqlparser::ast::{Expr, Visit, Visitor};
    use std::ops::ControlFlow;
    let dialect = sqlparser::dialect::GenericDialect {};
    let mut parser = sqlparser::parser::Parser::new(&dialect)
        .try_with_sql(filter)
        .map_err(|e| anyhow::anyhow!("row filter: {e}"))?;
    let expr = parser
        .parse_expr()
        .map_err(|e| anyhow::anyhow!("row filter: {e}"))?;
    anyhow::ensure!(
        parser.peek_token().token == sqlparser::tokenizer::Token::EOF,
        "row filter: one expression, nothing after it"
    );
    struct Names(Vec<String>, bool);
    impl Visitor for Names {
        type Break = ();
        fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
            match e {
                Expr::Identifier(i) => self.0.push(i.value.to_lowercase()),
                Expr::CompoundIdentifier(p) => {
                    if let Some(last) = p.last() {
                        self.0.push(last.value.to_lowercase());
                    }
                }
                Expr::Subquery(_) | Expr::Exists { .. } | Expr::InSubquery { .. } => self.1 = true,
                _ => {}
            }
            ControlFlow::Continue(())
        }
    }
    let mut names = Names(Vec::new(), false);
    let _ = expr.visit(&mut names);
    anyhow::ensure!(
        !names.1,
        "row filter: no subquery — a filter reads only the table's own row"
    );
    if let Some(cols) = columns {
        let known: Vec<String> = cols
            .iter()
            .map(String::as_str)
            .map(str::to_lowercase)
            .collect();
        let unknown: Vec<String> = names.0.into_iter().filter(|n| !known.contains(n)).collect();
        anyhow::ensure!(
            unknown.is_empty(),
            "row filter: {} is no column of the table",
            unknown.join(", ")
        );
    }
    Ok(())
}

// ── Policies ──

pub fn policy_list(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::policies(&c, &today());
    if json_out {
        return print(&v);
    }
    println!("{}", s(&v["note"]));
    for p in v["policies"].as_array().into_iter().flatten() {
        println!(
            "  {:<36} {:<10} {} → {}:{}",
            s(&p["name"]),
            s(&p["status"]),
            s(&p["on"]),
            s(&p["to"]["kind"]),
            s(&p["to"]["name"])
        );
    }
    Ok(())
}

/// `ekos govern policy compile` (RFC 0318 §5, P6.17): the document every enforcement point reads.
pub fn policy_compile(
    config: &EkosConfig,
    cwd: &Path,
    as_of: Option<&str>,
    json_out: bool,
) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let day = as_of.map(str::to_string).unwrap_or_else(today);
    anyhow::ensure!(
        day.len() == 10 && day.as_bytes()[4] == b'-' && day.as_bytes()[7] == b'-',
        "--as-of is a day, YYYY-MM-DD"
    );
    let compiled = ekos_govern::compile::compile(
        &c.policies,
        &c.labels.labels,
        &c.index,
        &c.products,
        &c.places,
        &day,
    );
    if json_out {
        return print(&serde_json::to_value(&compiled)?);
    }
    let columns: usize = compiled
        .labelled
        .values()
        .map(std::collections::BTreeMap::len)
        .sum();
    println!(
        "{} grant(s); {} labelled column(s) in {} table(s), masked unless a grant names them; as of {day}",
        compiled.grants.len(),
        columns,
        compiled.labelled.len()
    );
    for g in &compiled.grants {
        println!(
            "  {:<36} group {:<20} {} table(s){}{}",
            g.policy,
            g.group,
            g.tables.len(),
            g.row_filter
                .as_ref()
                .map(|f| format!(", rows {f}"))
                .unwrap_or_default(),
            if g.masks.is_empty() {
                String::new()
            } else {
                format!(", masks {:?}", g.masks)
            }
        );
    }
    for why in &compiled.skipped {
        println!("  not compiled: {why}");
    }
    Ok(())
}

pub fn policy_show(config: &EkosConfig, cwd: &Path, name: &str, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::policy(&c, ledger.as_ref(), name, &today())?;
    if json_out {
        return print(&v);
    }
    println!("{} ({})", name, s(&v["status"]));
    println!("{}", serde_json::to_string_pretty(&v["policy"])?);
    for p in v["problems"].as_array().into_iter().flatten() {
        println!("  problem: {}", s(p));
    }
    for e in v["events"].as_array().into_iter().flatten() {
        println!(
            "  {} {} {} {}",
            s(&e["at"]),
            s(&e["by"]),
            s(&e["what"]),
            s(&e["detail"])
        );
    }
    println!("{}", s(&v["note"]));
    Ok(())
}

/// What `policy add` was given: a YAML file, or flags over the current version.
#[derive(Default)]
pub struct PolicyChange {
    pub file: Option<PathBuf>,
    pub on: Option<String>,
    pub to: Option<String>,
    pub row_filter: Option<String>,
    /// `<label or column>=<null|hash|partial|none>`
    pub masks: Vec<String>,
    pub min_group_size: Option<u32>,
    pub expires: Option<String>,
}

fn from_flags(name: &str, base: Option<&Policy>, ch: PolicyChange, by: &str) -> Result<Policy> {
    let on = match (ch.on, base) {
        (Some(t), _) => Target::parse(&t).map_err(anyhow::Error::msg)?,
        (None, Some(b)) => b.on.clone(),
        (None, None) => {
            anyhow::bail!("a new policy needs --on product:|asset:|label:|domain:<name>")
        }
    };
    let to = match (ch.to, base) {
        (Some(t), _) => Grantee::parse(&t).map_err(anyhow::Error::msg)?,
        (None, Some(b)) => b.to.clone(),
        (None, None) => anyhow::bail!("a new policy needs --to group:|role:|person:<name>"),
    };
    let mut mask = base.map(|b| b.mask.clone()).unwrap_or_default();
    for m in ch.masks {
        let (k, v) = m.split_once('=').ok_or_else(|| {
            anyhow::anyhow!("--mask {m}: <label or column>=<null|hash|partial|none>")
        })?;
        mask.insert(k.trim().to_string(), v.trim().to_string());
    }
    Ok(Policy {
        name: name.to_string(),
        on,
        grant: vec!["read".into()],
        to,
        row_filter: ch
            .row_filter
            .map(|f| f.trim().to_string())
            .or_else(|| base.and_then(|b| b.row_filter.clone()))
            .filter(|f| !f.is_empty()),
        mask,
        min_group_size: ch
            .min_group_size
            .or_else(|| base.and_then(|b| b.min_group_size)),
        expires: ch
            .expires
            .or_else(|| base.and_then(|b| b.expires.clone()))
            .filter(|e| !e.is_empty()),
        author: by.to_string(),
        approval: base.and_then(|b| b.approval.clone()),
        withdrawn: None,
        from_request: base.and_then(|b| b.from_request.clone()),
    })
}

/// `ekos govern policy add [<name>] (--file <yaml> | --on … --to … [--row-filter …] [--mask k=v]… …) --as <owner>`:
/// a draft or a new version, written by an owner of its target. An edit of an approved policy leaves it changed.
pub fn policy_add(
    config: &EkosConfig,
    cwd: &Path,
    name: Option<String>,
    change: PolicyChange,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let mut p = if let Some(file) = &change.file {
        let text =
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
        let spec: Spec = serde_yaml::from_str(&text)
            .with_context(|| format!("{}: a policy as RFC 0318 §5 writes it", file.display()))?;
        let mut p = Policy::from_spec(spec, &by).map_err(anyhow::Error::msg)?;
        if let Some(n) = &name {
            anyhow::ensure!(n == &p.name, "the file names policy {}, not {n}", p.name);
        }
        if let Some(old) = c.policies.iter().find(|x| x.name == p.name) {
            p.approval = old.approval.clone();
            p.from_request = old.from_request.clone();
        }
        p
    } else {
        let name = name.ok_or_else(|| anyhow::anyhow!("name the policy, or give --file"))?;
        let base = c.policies.iter().find(|x| x.name == name);
        from_flags(&name, base, change, &by)?
    };
    p.author = by.clone();
    let problems = ekos_read::govern::policy_problems(&c, &p, &today());
    anyhow::ensure!(
        problems.is_empty(),
        "{}:\n  {}",
        p.name,
        problems.join("\n  ")
    );
    if let Some(f) = &p.row_filter {
        check_row_filter(f, ekos_read::govern::columns_of(&c, &p.on).as_deref())?;
    }
    let owners = ekos_read::govern::owners_of(&c, &p.on);
    anyhow::ensure!(
        owners.iter().any(|o| o == &by),
        "a policy is written by an owner of {} ({})",
        p.on.text(),
        if owners.is_empty() {
            "it has none yet".to_string()
        } else {
            owners.join(", ")
        }
    );
    if let Some(old) = c.policies.iter().find(|x| x.name == p.name) {
        anyhow::ensure!(
            old.withdrawn.is_none(),
            "{} was withdrawn: write a policy under a new name",
            p.name
        );
    }
    append(config, cwd, &[p.to_object()])?;
    println!("policy {}: {:?}", p.name, p.status(&today()));
    Ok(())
}

/// `ekos govern policy approve <name> --as <person>` — **human-only**: a second person, who wrote no version since
/// the last approval, approves the policy as it is now.
pub fn policy_approve(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let p = c
        .policies
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| anyhow::anyhow!("no policy {name}"))?;
    let status = p.status(&today());
    anyhow::ensure!(
        matches!(status, PolicyStatus::Draft | PolicyStatus::Changed),
        "{name} is {status:?}: nothing to approve"
    );
    let problems = ekos_read::govern::policy_problems(&c, p, &today());
    anyhow::ensure!(
        problems.is_empty(),
        "{name} cannot be approved:\n  {}",
        problems.join("\n  ")
    );
    let history: Vec<Policy> = ekos_read::govern::policy_history(ledger.as_ref(), name)?
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    ekos_govern::policies::may_approve(
        &by,
        &ekos_govern::policies::authors_since_approval(&history),
    )
    .map_err(anyhow::Error::msg)?;
    let mut v = p.clone();
    v.approval = Some(Act {
        by: by.clone(),
        at: now(),
        digest: p.digest(),
        reason: String::new(),
    });
    append(config, cwd, &[v.to_object()])?;
    println!(
        "policy {name}: approved by {by} (applied once compiled: `lakehouse policies compile`)"
    );
    Ok(())
}

/// `ekos govern policy withdraw <name> --reason <why> --as <owner>` — **human-only**: an owner of the target ends a
/// policy, with the reason. A withdrawn policy grants nothing and is not written again.
pub fn policy_withdraw(
    config: &EkosConfig,
    cwd: &Path,
    name: &str,
    reason: Option<String>,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let reason = reason
        .filter(|r| !r.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("a withdrawal needs --reason"))?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let p = c
        .policies
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| anyhow::anyhow!("no policy {name}"))?;
    anyhow::ensure!(p.withdrawn.is_none(), "{name} is already withdrawn");
    let owners = ekos_read::govern::owners_of(&c, &p.on);
    anyhow::ensure!(
        owners.iter().any(|o| o == &by),
        "only an owner of {} withdraws it ({})",
        p.on.text(),
        owners.join(", ")
    );
    let mut v = p.clone();
    v.withdrawn = Some(Act {
        by: by.clone(),
        at: now(),
        digest: String::new(),
        reason,
    });
    append(config, cwd, &[v.to_object()])?;
    println!("policy {name}: withdrawn by {by}");
    Ok(())
}

// ── Requests ──

/// `ekos govern request raise --on <target> --purpose <why> --days <n> --as <you>`: anyone with write access asks;
/// an API token may raise one (RFC 0318 §6).
pub fn request_raise(
    config: &EkosConfig,
    cwd: &Path,
    on: &str,
    purpose: &str,
    days: u32,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let target = Target::parse(on).map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        ekos_read::govern::target_exists(&c, &target),
        "no {} in the catalog",
        target.text()
    );
    anyhow::ensure!(
        target.kind != TargetKind::Label,
        "access is asked for a product, an asset or a domain; a label is not something to read"
    );
    let r = Request::new(&by, target, purpose, days, &now()).map_err(anyhow::Error::msg)?;
    append(config, cwd, &[r.to_object()])?;
    let owners = ekos_read::govern::owners_of(&c, &r.on);
    println!(
        "request {}: raised; {} decides it",
        r.id,
        if owners.is_empty() {
            "nobody yet (no owner)".to_string()
        } else {
            owners.join(" or ")
        }
    );
    Ok(())
}

pub fn request_list(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::requests(&c, &args, &today())?;
    if json_out {
        return print(&v);
    }
    for r in v["requests"].as_array().into_iter().flatten() {
        println!(
            "  {} {:<10} {} by {} for {} days: {}",
            s(&r["id"]),
            s(&r["state"]),
            s(&r["on"]),
            s(&r["requester"]),
            r["days"],
            s(&r["purpose"])
        );
    }
    println!("{}", s(&v["note"]));
    Ok(())
}

pub fn request_show(config: &EkosConfig, cwd: &Path, id: &str, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::request(&c, ledger.as_ref(), id, &today())?;
    if json_out {
        return print(&v);
    }
    println!("{} {} {}", s(&v["id"]), s(&v["state"]), s(&v["on"]));
    for e in v["events"].as_array().into_iter().flatten() {
        println!(
            "  {} {} {} {}",
            s(&e["at"]),
            s(&e["by"]),
            s(&e["what"]),
            s(&e["detail"])
        );
    }
    Ok(())
}

fn open_request(c: &ekos_read::govern::Catalog, id: &str, by: &str) -> Result<Request> {
    let r = c
        .requests
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| anyhow::anyhow!("no request {id}"))?;
    anyhow::ensure!(
        r.approved.is_none() && r.refused.is_none(),
        "request {id} is already decided"
    );
    ekos_govern::policies::may_decide(by, &ekos_read::govern::owners_of(c, &r.on), &r.requester)
        .map_err(anyhow::Error::msg)?;
    Ok(r.clone())
}

/// `ekos govern request approve <id> --as <owner>` — **human-only**: the target's owner approves; a grant policy
/// for the requester is written, approved by the owner, lasting the days asked for.
pub fn request_approve(
    config: &EkosConfig,
    cwd: &Path,
    id: &str,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let mut r = open_request(&c, id, &by)?;
    let at = now();
    let expires = (chrono::Utc::now().date_naive() + chrono::Days::new(u64::from(r.days)))
        .format("%Y-%m-%d")
        .to_string();
    let grant = r.grant(&by, &at, &expires);
    anyhow::ensure!(
        !c.policies.iter().any(|p| p.name == grant.name),
        "a policy {} exists already",
        grant.name
    );
    r.approved = grant.approval.clone();
    r.policy = Some(grant.name.clone());
    r.expires = Some(expires.clone());
    append(config, cwd, &[grant.to_object(), r.to_object()])?;
    println!(
        "request {id}: approved by {by}; grant {} until {expires} (applied once compiled: `lakehouse policies compile`)",
        grant.name
    );
    Ok(())
}

/// `ekos govern request refuse <id> --reason <why> --as <owner>` — **human-only**.
pub fn request_refuse(
    config: &EkosConfig,
    cwd: &Path,
    id: &str,
    reason: Option<String>,
    by: Option<String>,
) -> Result<()> {
    let by = person(by)?;
    let reason = reason
        .filter(|r| !r.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("a refusal needs --reason"))?;
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let mut r = open_request(&c, id, &by)?;
    r.refused = Some(Act {
        by: by.clone(),
        at: now(),
        digest: String::new(),
        reason,
    });
    append(config, cwd, &[r.to_object()])?;
    println!("request {id}: refused by {by}");
    Ok(())
}

/// `ekos govern audit [--subject …]`: every policy and request event, newest first.
pub fn audit(config: &EkosConfig, cwd: &Path, args: Value, json_out: bool) -> Result<()> {
    let ledger = open(config, cwd)?;
    let c = catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::audit(&c, ledger.as_ref(), &args)?;
    if json_out {
        return print(&v);
    }
    for e in v["events"].as_array().into_iter().flatten() {
        println!(
            "{} {:<12} {:<10} {} {}",
            s(&e["at"]),
            s(&e["by"]),
            s(&e["what"]),
            s(&e["subject"]),
            s(&e["detail"])
        );
    }
    Ok(())
}
