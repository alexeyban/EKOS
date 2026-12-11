//! `ekos docs check` — RFC 0297: is the generated documentation still true?
//!
//! * **ledger** — the ledger moved on since the docs were generated, and these pages' tables changed
//!   (the page digests the generation recorded, recomputed from the ledger now);
//! * **twin** — a `_model/` file no longer has the hash its manifest records (edited by hand), is
//!   missing, was added by hand, or names a page the tree does not have;
//! * **manual** — a section a person wrote names `table.column` for a documented table that no
//!   longer has that column;
//! * **coverage** — Must coverage below `--min-must`.
//!
//! Live drift (the physical model against the live catalog) needs the lakehouse's start-of-run
//! comparison and is `ekos-lakehouse lakehouse docs check --live`.

use super::docs_project::{RECORD, ledger_commit, page_digests};
use super::docs_twin::{self, DIR, MANIFEST};
use anyhow::{Context, Result};
use ekos_compiler_core::EkosConfig;
use ekos_docs_gen::profile::Profile;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// ledger | twin | manual | coverage | live
    pub check: String,
    pub subject: String,
    pub detail: String,
}

fn finding(check: &str, subject: impl Into<String>, detail: impl Into<String>) -> Finding {
    Finding {
        check: check.into(),
        subject: subject.into(),
        detail: detail.into(),
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub docs: String,
    pub generated_at: Option<String>,
    pub ledger_commit: Option<String>,
    pub ledger_commit_now: Option<String>,
    pub twin: String,
    pub must_pct: Option<f64>,
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.findings.is_empty()
    }
}

fn record(config: &EkosConfig, cwd: &Path) -> Result<serde_json::Value> {
    let path = config.ekos_dir(cwd).join(RECORD);
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "no --layout data-project generation is recorded ({}): run `ekos docs generate --layout data-project` first",
            path.display()
        )
    })?;
    Ok(serde_json::from_str(&text)?)
}

fn digests_of(v: &serde_json::Value) -> BTreeMap<String, String> {
    v.as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Pages whose tables changed between two digest sets: changed, documented-then-gone, new.
pub fn changed_pages(
    then: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for (page, d) in then {
        match now.get(page) {
            Some(n) if n == d => {}
            Some(_) => out.push((page.clone(), "its table changed")),
            None => out.push((page.clone(), "its table is gone or out of scope")),
        }
    }
    for page in now.keys().filter(|p| !then.contains_key(*p)) {
        out.push((page.clone(), "a new table has no page yet"));
    }
    out
}

/// Twin drift: hashes, missing and hand-added files, dataset pages the tree lacks.
pub fn twin_findings(docs: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(listed) = docs_twin::listed(docs) else {
        if docs.join(DIR).exists() {
            out.push(finding(
                "twin",
                format!("{DIR}/{MANIFEST}"),
                "missing or not the generator's: the twin cannot be checked",
            ));
        }
        return out;
    };
    let base = docs.join(DIR);
    for (rel, want) in &listed {
        match std::fs::read(base.join(rel)) {
            Err(_) => out.push(finding("twin", format!("{DIR}/{rel}"), "listed in the manifest but missing")),
            Ok(bytes) if hex::encode(Sha256::digest(&bytes)) != *want => out.push(finding(
                "twin",
                format!("{DIR}/{rel}"),
                "edited by hand: its hash is not the one in the manifest (regenerate, or move the change into the source)",
            )),
            Ok(bytes) => {
                if rel.starts_with("datasets/")
                    && let Some(page) = String::from_utf8_lossy(&bytes)
                        .lines()
                        .find_map(|l| l.strip_prefix("page: ").map(|p| p.trim().to_string()))
                    && !docs.join(&page).is_file()
                {
                    out.push(finding(
                        "twin",
                        format!("{DIR}/{rel}"),
                        format!("disagrees with the pages: its page {page} is not in the tree"),
                    ));
                }
            }
        }
    }
    let mut stack = vec![base.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p
                .strip_prefix(&base)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if rel != MANIFEST && !listed.contains_key(&rel) {
                out.push(finding(
                    "twin",
                    format!("{DIR}/{rel}"),
                    "not written by the generator",
                ));
            }
        }
    }
    out.sort_by(|a, b| a.subject.cmp(&b.subject));
    out
}

/// Documented tables → their columns (lower case), from the twin's dataset files: each table under
/// its full name and its last name part, and a model under its model name.
pub fn known_columns(docs: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(docs.join(DIR).join("datasets")) else {
        return out;
    };
    for e in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else {
            continue;
        };
        let Ok(v) = serde_yaml::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let cols: BTreeSet<String> = v["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["name"].as_str().map(str::to_ascii_lowercase))
            .collect();
        let name = v["name"].as_str().unwrap_or("").to_ascii_lowercase();
        let mut keys = vec![
            name.clone(),
            name.rsplit('.').next().unwrap_or("").to_string(),
        ];
        if let Some(m) = v["model"].as_str() {
            keys.push(m.to_ascii_lowercase());
        }
        for k in keys.into_iter().filter(|k| !k.is_empty()) {
            out.entry(k).or_default().extend(cols.iter().cloned());
        }
    }
    out
}

/// The bodies of the manual sections of one page.
fn manual_sections(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!-- ekos:manual id=\"") {
        let after = &rest[start + 21..];
        let Some(q) = after.find('"') else { break };
        let id = after[..q].to_string();
        let Some(open_end) = after.find("-->") else {
            break;
        };
        let body_start = &after[open_end + 3..];
        let Some(end) = body_start.find("<!-- /ekos:manual -->") else {
            break;
        };
        out.push((id, body_start[..end].to_string()));
        rest = &body_start[end..];
    }
    out
}

/// Every Markdown page under `docs` (folders starting with `_` or `.` skipped), as (path, text).
fn pages(docs: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![docs.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with(['_', '.']) {
                    stack.push(p);
                }
            } else if name.ends_with(".md")
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                let rel = p
                    .strip_prefix(docs)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, text));
            }
        }
    }
    out
}

/// A backticked `table.column` / `schema.table.column` naming a documented table without that
/// column: the reason, else `None`.
fn missing_column(token: &str, known: &BTreeMap<String, BTreeSet<String>>) -> Option<String> {
    let parts: Vec<&str> = token.split('.').collect();
    let identifier =
        |x: &&str| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !(2..=3).contains(&parts.len()) || !parts.iter().all(identifier) {
        return None;
    }
    let column = parts[parts.len() - 1].to_ascii_lowercase();
    let table = parts[..parts.len() - 1].join(".").to_ascii_lowercase();
    let short = parts[parts.len() - 2].to_ascii_lowercase();
    let cols = known.get(&table).or_else(|| known.get(&short))?;
    (!cols.contains(&column))
        .then(|| format!("names `{token}`, but {table} has no column {column}"))
}

/// Manual-section drift: a backticked `table.column` (or `schema.table.column`) whose table is
/// documented and whose column it does not have.
pub fn manual_findings(docs: &Path, known: &BTreeMap<String, BTreeSet<String>>) -> Vec<Finding> {
    if known.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Finding> = pages(docs)
        .into_iter()
        .flat_map(|(page, text)| {
            manual_sections(&text)
                .into_iter()
                .flat_map(|(id, body)| {
                    body.split('`')
                        .skip(1)
                        .step_by(2)
                        .filter_map(|t| missing_column(t, known))
                        .map(|why| finding("manual", format!("{page}#{id}"), why))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    out.sort_by(|a, b| a.subject.cmp(&b.subject).then(a.detail.cmp(&b.detail)));
    out
}

fn must_pct(coverage: &serde_json::Value) -> Option<f64> {
    let m = coverage.get("counts")?.get("must")?;
    // Artifact counts are small: u32 converts to f64 exactly, without a cast.
    let n = |k: &str| {
        m.get(k)
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0)
    };
    let total = n("total");
    (total > 0).then(|| f64::from(n("generated") + n("approved")) * 100.0 / f64::from(total))
}

/// Run every check.
pub fn check(
    config: &EkosConfig,
    cwd: &Path,
    docs: Option<PathBuf>,
    min_must: Option<f64>,
) -> Result<Report> {
    let rec = record(config, cwd)?;
    let docs = docs.unwrap_or_else(|| PathBuf::from(rec["output"].as_str().unwrap_or_default()));
    let then = rec["ledger_commit"].as_str().map(str::to_string);
    let now = ledger_commit(config, cwd);
    let mut report = Report {
        docs: docs.display().to_string(),
        generated_at: rec["at"].as_str().map(str::to_string),
        ledger_commit: then.clone(),
        ledger_commit_now: now.clone(),
        twin: rec["twin"].as_str().unwrap_or("none").to_string(),
        must_pct: must_pct(&rec["coverage"]),
        findings: Vec::new(),
        notes: Vec::new(),
    };
    if rec.get("digests").is_none() {
        report.notes.push(
            "the generation predates RFC 0297 (no page digests): regenerate to check ledger drift"
                .into(),
        );
    } else if then != now {
        let run = super::docs_estate::build(config, cwd)?;
        let fresh = page_digests(&Profile::data_project(), &run.twin);
        let changed = changed_pages(&digests_of(&rec["digests"]), &fresh);
        let (a, b) = (
            then.as_deref().unwrap_or("?"),
            now.as_deref().unwrap_or("?"),
        );
        if changed.is_empty() {
            report.notes.push(format!(
                "the ledger moved from {a} to {b}; no documented table changed"
            ));
        }
        for (page, why) in changed {
            report.findings.push(finding(
                "ledger",
                page,
                format!("{why} since the docs were generated (ledger {a} → {b})"),
            ));
        }
    }
    if report.twin != "none" || docs.join(DIR).exists() {
        if report.twin != "none" && docs_twin::listed(&docs).is_none() {
            report.findings.push(finding(
                "twin",
                DIR,
                format!(
                    "[docs.twin] publish = \"{}\" but the tree holds no twin manifest",
                    report.twin
                ),
            ));
        }
        report.findings.extend(twin_findings(&docs));
        report
            .findings
            .extend(manual_findings(&docs, &known_columns(&docs)));
    } else {
        report
            .notes
            .push("no twin ([docs.twin] publish = \"none\"): only ledger drift is checked".into());
    }
    if let (Some(min), Some(pct)) = (min_must, report.must_pct)
        && pct < min
    {
        report.findings.push(finding(
            "coverage",
            "Must",
            format!("{pct:.0}% of the Must artifacts are generated, below {min:.0}%"),
        ));
    }
    Ok(report)
}

pub fn print(r: &Report) {
    println!(
        "docs check: {} — generated {} at ledger {}, ledger now {}; twin {}",
        r.docs,
        r.generated_at.as_deref().unwrap_or("?"),
        r.ledger_commit.as_deref().unwrap_or("?"),
        r.ledger_commit_now.as_deref().unwrap_or("?"),
        r.twin
    );
    for n in &r.notes {
        println!("  note: {n}");
    }
    for f in &r.findings {
        println!("  {:<8} {}: {}", f.check, f.subject, f.detail);
    }
    println!(
        "{}",
        if r.ok() {
            "ok: no finding".to_string()
        } else {
            format!("{} finding(s)", r.findings.len())
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_change_when_their_digest_does() {
        let then = BTreeMap::from([
            ("a.md".to_string(), "1".to_string()),
            ("b.md".into(), "2".into()),
        ]);
        let now = BTreeMap::from([
            ("a.md".to_string(), "1".to_string()),
            ("b.md".into(), "3".into()),
            ("c.md".into(), "4".into()),
        ]);
        let c = changed_pages(&then, &now);
        assert_eq!(
            c,
            vec![
                ("b.md".to_string(), "its table changed"),
                ("c.md".into(), "a new table has no page yet")
            ]
        );
        assert!(changed_pages(&then, &then).is_empty());
    }

    #[test]
    fn a_manual_section_naming_a_missing_column_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("_model/datasets")).unwrap();
        std::fs::write(
            d.join("_model/datasets/silver.public__customer.yaml"),
            "name: iceberg.silver_public.customer\nmodel: public__customer\ncolumns:\n- name: email\n",
        )
        .unwrap();
        std::fs::write(
            d.join("page.md"),
            "x\n<!-- ekos:manual id=\"notes\" -->\nSee `public__customer.email`, `customer.phone` and `other.thing` and `1.5`.\n<!-- /ekos:manual -->\n`customer.gone` outside a manual section is the generator's.\n",
        )
        .unwrap();
        let f = manual_findings(d, &known_columns(d));
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].subject, "page.md#notes");
        assert!(f[0].detail.contains("customer.phone"));
    }

    #[test]
    fn must_coverage_is_generated_and_approved_over_all() {
        let c = serde_json::json!({"counts": {"must": {"total": 20, "generated": 15, "approved": 1, "partial": 2, "missing": 2}}});
        assert_eq!(must_pct(&c), Some(80.0));
    }
}
