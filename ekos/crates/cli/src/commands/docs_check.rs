//! `ekos docs check` — RFC 0297: is the generated documentation still true?
//!
//! * **ledger** — the ledger moved on since the docs were generated, and these pages' tables changed
//!   (the page digests the generation recorded, recomputed from the ledger now);
//! * **twin** — a `_model/` file no longer has the hash its manifest records (edited by hand), is
//!   missing, was added by hand, or names a page the tree does not have;
//! * **manual** — a section a person wrote names `table.column` for a documented table that no
//!   longer has that column;
//! * **coverage** — Must coverage below `--min-must`;
//! * **readability** (RFC 0298, `--readability`) — rules R1–R15 on every page
//!   (`ekos_docs_gen::readability`), warnings unless `[docs.readability] severity` or `--strict`
//!   makes them failures, written to `_model/readability.json`; `--reader-eval` runs a file of
//!   newcomer questions against the pages.
//!
//! Live drift (the physical model against the live catalog) needs the lakehouse's start-of-run
//! comparison and is `ekos-lakehouse lakehouse docs check --live`.

use super::docs_project::{RECORD, ledger_commit, page_digests};
use super::docs_twin::{self, DIR, MANIFEST};
use anyhow::{Context, Result};
use ekos_compiler_core::EkosConfig;
use ekos_docs_gen::profile::Profile;
use ekos_docs_gen::readability::{self, ReaderAnswer, ReaderEval, Severity, Thresholds};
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
    /// RFC 0298: the readability rules, when asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readability: Option<readability::Report>,
    /// RFC 0298: the reader eval, when asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reader_eval: Vec<ReaderAnswer>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.findings.is_empty()
            && !self
                .readability
                .as_ref()
                .is_some_and(readability::Report::failed)
            && self.reader_eval.iter().all(|a| a.passed)
    }
}

/// What `ekos docs check` runs besides the drift checks.
#[derive(Debug, Default, Clone)]
pub struct Options {
    pub min_must: Option<f64>,
    /// RFC 0298: run R1–R15.
    pub readability: bool,
    /// Every readability warning is a failure.
    pub strict: bool,
    /// RFC 0298: a reader-eval file.
    pub reader_eval: Option<PathBuf>,
}

/// The readability file `docs check` writes into the twin; not listed in its manifest.
pub const READABILITY: &str = "readability.json";

/// `[docs.readability]` as thresholds; `strict` turns every warning into a failure.
pub fn thresholds(config: &EkosConfig, strict: bool) -> Result<Thresholds> {
    let mut t = Thresholds::default();
    if let Some(c) = config.docs.readability.as_ref() {
        let set = |v: Option<usize>, slot: &mut usize| {
            if let Some(v) = v {
                *slot = v;
            }
        };
        set(c.lead_words, &mut t.lead_words);
        set(c.repeat, &mut t.repeat);
        set(c.empty_column_pct, &mut t.empty_column_pct);
        set(c.guide_words, &mut t.guide_words);
        set(c.table_columns, &mut t.table_columns);
        set(c.table_rows, &mut t.table_rows);
        set(c.guide_diagram_nodes, &mut t.guide_diagram_nodes);
        set(c.reference_diagram_nodes, &mut t.reference_diagram_nodes);
        set(c.banner_rows, &mut t.banner_rows);
        set(c.identifier_pct, &mut t.identifier_pct);
        for (rule, sev) in &c.severity {
            let rule = rule.to_ascii_uppercase();
            if !readability::RULES.contains(&rule.as_str()) {
                anyhow::bail!("[docs.readability] severity: unknown rule {rule} (R1 to R15)");
            }
            let sev = Severity::parse(sev).with_context(|| {
                format!("[docs.readability] severity.{rule} = \"{sev}\": use off, warn or fail")
            })?;
            t.severity.insert(rule, sev);
        }
    }
    if strict {
        for rule in readability::RULES {
            let s = t.severity_of(rule);
            if s == Severity::Warn {
                t.severity.insert(rule.to_string(), Severity::Fail);
            }
        }
    }
    Ok(t)
}

/// Every file under `docs` except in `_`/`.` folders, relative.
fn files(docs: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![docs.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with(['_', '.']) {
                    stack.push(p);
                }
            } else {
                out.insert(
                    p.strip_prefix(docs)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    out
}

/// RFC 0298: the readability rules over a tree (and the reader eval, if given).
pub fn readability_of(
    docs: &Path,
    t: &Thresholds,
    eval: Option<&Path>,
) -> Result<(readability::Report, Vec<ReaderAnswer>)> {
    let mut pages = pages(docs);
    pages.sort();
    let report = readability::check(&pages, &files(docs), t);
    let answers = match eval {
        None => Vec::new(),
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("reading the reader eval {}", path.display()))?;
            let eval: ReaderEval = serde_yaml::from_str(&text)
                .with_context(|| format!("{} is not a reader eval", path.display()))?;
            readability::reader_eval(&pages.into_iter().collect(), &eval)
        }
    };
    Ok((report, answers))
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
            if rel != MANIFEST && rel != READABILITY && !listed.contains_key(&rel) {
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
    opts: &Options,
) -> Result<Report> {
    let rec = match record(config, cwd) {
        Ok(rec) => Some(rec),
        // Readability needs only the tree.
        Err(_) if (opts.readability || opts.reader_eval.is_some()) && docs.is_some() => None,
        Err(e) => return Err(e),
    };
    let Some(rec) = rec else {
        let docs = docs.unwrap_or_default();
        let mut report = Report {
            docs: docs.display().to_string(),
            generated_at: None,
            ledger_commit: None,
            ledger_commit_now: None,
            twin: "none".into(),
            must_pct: None,
            findings: Vec::new(),
            notes: vec![
                "no generation is recorded for this project: only readability and the reader eval are checked".into(),
            ],
            readability: None,
            reader_eval: Vec::new(),
        };
        add_readability(config, &docs, opts, &mut report)?;
        return Ok(report);
    };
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
        readability: None,
        reader_eval: Vec::new(),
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
    if let (Some(min), Some(pct)) = (opts.min_must, report.must_pct)
        && pct < min
    {
        report.findings.push(finding(
            "coverage",
            "Must",
            format!("{pct:.0}% of the Must artifacts are generated, below {min:.0}%"),
        ));
    }
    add_readability(config, &docs, opts, &mut report)?;
    Ok(report)
}

fn add_readability(
    config: &EkosConfig,
    docs: &Path,
    opts: &Options,
    report: &mut Report,
) -> Result<()> {
    if !opts.readability && opts.reader_eval.is_none() {
        return Ok(());
    }
    let t = thresholds(config, opts.strict)?;
    let (r, answers) = readability_of(docs, &t, opts.reader_eval.as_deref())?;
    if opts.readability {
        if docs.join(DIR).is_dir() {
            std::fs::write(
                docs.join(DIR).join(READABILITY),
                serde_json::to_string_pretty(&r)? + "\n",
            )?;
        }
        report.readability = Some(r);
    }
    report.reader_eval = answers;
    Ok(())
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
    if let Some(rd) = &r.readability {
        print!("{}", readability::render(rd));
    }
    for a in &r.reader_eval {
        let mark = if a.passed { "pass" } else { "FAIL" };
        let missing = if a.missing.is_empty() {
            String::new()
        } else {
            format!(" — missing: {}", a.missing.join(", "))
        };
        println!(
            "  reader {mark} {} ({}): {}{missing}",
            a.id, a.page, a.detail
        );
    }
    println!(
        "{}",
        if r.ok() {
            "ok: no finding".to_string()
        } else {
            let failures = r.readability.as_ref().map_or(0, |x| x.failures);
            let unanswered = r.reader_eval.iter().filter(|a| !a.passed).count();
            format!(
                "{} finding(s), {failures} readability failure(s), {unanswered} reader question(s) unanswered",
                r.findings.len()
            )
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

    #[test]
    fn strict_turns_warnings_into_failures_and_config_names_rules() {
        let mut config = EkosConfig::default();
        let t = thresholds(&config, false).unwrap();
        assert_eq!(t.severity_of("R1"), Severity::Warn);
        config.docs.readability = Some(ekos_compiler_core::config::DocsReadabilityConfig {
            repeat: Some(9),
            severity: BTreeMap::from([("r12".to_string(), "off".to_string())]),
            ..Default::default()
        });
        let t = thresholds(&config, true).unwrap();
        assert_eq!(t.repeat, 9);
        assert_eq!(t.severity_of("R1"), Severity::Fail);
        assert_eq!(
            t.severity_of("R12"),
            Severity::Off,
            "off stays off under --strict"
        );
        config.docs.readability = Some(ekos_compiler_core::config::DocsReadabilityConfig {
            severity: BTreeMap::from([("R99".to_string(), "warn".to_string())]),
            ..Default::default()
        });
        assert!(thresholds(&config, false).is_err());
    }

    #[test]
    fn readability_runs_on_a_tree_with_no_recorded_generation_and_leaves_the_twin_valid() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(docs.join(DIR)).unwrap();
        std::fs::write(
            docs.join("index.md"),
            "# Home\n\n| a | b |\n|---|---|\n| x | 0 |\n",
        )
        .unwrap();
        let opts = Options {
            readability: true,
            ..Default::default()
        };
        let r = check(
            &EkosConfig::default(),
            dir.path(),
            Some(docs.clone()),
            &opts,
        )
        .unwrap();
        let rd = r.readability.as_ref().unwrap();
        assert_eq!(rd.pages, 1);
        assert!(rd.by_rule.contains_key("R1") && rd.by_rule.contains_key("R15"));
        assert!(r.ok(), "warnings alone do not fail");
        assert!(docs.join(DIR).join(READABILITY).is_file());
        // The file docs check wrote is not a hand edit of the twin.
        assert!(
            twin_findings(&docs)
                .iter()
                .all(|f| !f.subject.ends_with(READABILITY))
        );
        let strict = Options {
            readability: true,
            strict: true,
            ..Default::default()
        };
        let r = check(&EkosConfig::default(), dir.path(), Some(docs), &strict).unwrap();
        assert!(!r.ok());
    }
}
