//! `ekos docs generate --layout data-project` — RFC 0292, one documentation tree for a data
//! project, mapped onto the standard deliverables by a profile.
//!
//! The estate is built in process (`docs_estate::build`), and so are the curated architecture's
//! summary documents when the ledger holds application code; every other generator's tree comes
//! in with `--include <generator>=<dir>` (the lakehouse extension stages lakehouse-docs there —
//! public EKOS never runs it). `ekos_docs_gen::compose` does the placing; this file reads and
//! writes, with RFC 0208's file rules keyed on the composer's own marker.

use super::docs_estate;
use anyhow::{Context, Result};
use ekos_compiler_core::{EkosConfig, TwinPublish};
use ekos_docs_gen::compose::{self, ComposeInput, SignOff, SourcePage};
/// The profile level (`auto`, `must`, `should`, `enterprise`), for an extension calling [`generate`].
pub use ekos_docs_gen::profile::Level;
use ekos_docs_gen::profile::{GENERATORS, Profile};
use ekos_semantic::review::SignState;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The front-matter keys deletion keys on: the composer's own, and the standalone estate's — the
/// same generator's pages, so a tree first written by `--layout estate` (the lakehouse step 2's
/// `docs/estate`) loses its old root-level pages instead of publishing them beside `source/`.
const MARKERS: &[&str] = &["ekos_docs_profile:", "ekos_estate_version:"];

/// Under the state directory: the latest composition — where, how many pages, the coverage.
pub const RECORD: &str = "docs/data-project.json";

/// One `--include <generator>=<dir>`.
pub fn parse_include(s: &str) -> Result<(String, PathBuf)> {
    let (g, dir) = s
        .split_once('=')
        .with_context(|| format!("--include {s}: expected <generator>=<dir>"))?;
    anyhow::ensure!(
        GENERATORS.contains(&g) && g != "estate" && g != "curated",
        "--include {s}: unknown generator {g} (expected lakehouse-docs; the estate and the curated \
         architecture are built by EKOS itself)"
    );
    Ok((g.to_string(), PathBuf::from(dir)))
}

/// Every file under `dir`, as `(path relative to dir, text)`, sorted. Directories starting with
/// `_` or `.` (evidence, VCS) are skipped, and so is a file that is not UTF-8.
fn read_tree(dir: &Path) -> Result<Vec<(String, String)>> {
    anyhow::ensure!(dir.is_dir(), "{} is not a directory", dir.display());
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if !name.starts_with(['_', '.']) {
                    stack.push(path);
                }
                continue;
            }
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            match std::fs::read_to_string(&path) {
                Ok(text) => out.push((rel, text)),
                Err(_) => eprintln!("warning: {} is not text; left out", path.display()),
            }
        }
    }
    out.sort();
    Ok(out)
}

fn signoff(s: &SignState) -> Option<SignOff> {
    match s {
        SignState::Valid { signed_by, .. } => Some(SignOff::Valid {
            by: signed_by.clone(),
        }),
        SignState::Stale {
            added,
            removed,
            changed,
            ..
        } => Some(SignOff::Stale {
            reason: format!(
                "{} added, {} removed, {} changed since signing",
                added.len(),
                removed.len(),
                changed.len()
            ),
        }),
        SignState::None | SignState::Revoked { .. } => None,
    }
}

/// The ledger's commit as the docs name it: a hash of the manifest the latest `ekos commit`
/// promoted, which changes with every commit and only then.
pub fn ledger_commit(config: &EkosConfig, cwd: &Path) -> Option<String> {
    let path = config
        .ekos_dir(cwd)
        .join(crate::freshness::COMMITTED_MANIFEST);
    std::fs::read(&path)
        .ok()
        .map(|b| hex::encode(Sha256::digest(&b))[..12].to_string())
}

/// Composed page → the digest of what it is built from (RFC 0297, for `docs check`).
pub fn page_digests(
    profile: &Profile,
    datasets: &[ekos_docs_gen::estate::twin::TwinDataset],
) -> BTreeMap<String, String> {
    datasets
        .iter()
        .map(|d| {
            let page = match profile.place("estate", &d.page) {
                Some(ekos_docs_gen::profile::Place::Path(p)) => p,
                _ => d.page.clone(),
            };
            (page, d.digest.clone())
        })
        .collect()
}

/// `ekos docs generate --layout data-project`
pub fn generate(
    config: &EkosConfig,
    cwd: &Path,
    output: &Path,
    level: Level,
    includes: &[(String, PathBuf)],
    twin: Option<TwinPublish>,
) -> Result<()> {
    // RFC 0297: asked (or refused) before any work, so nothing is written before the choice.
    let twin = super::docs_twin::resolve(config, cwd, twin)?;
    let profile = Profile::data_project();
    let started = std::time::Instant::now();
    let ms = |t: std::time::Instant| t.elapsed().as_millis() as u64;
    let run = docs_estate::build(config, cwd)?;
    ekos_common::run_log::emit(
        "docs",
        "estate built",
        &serde_json::json!({"pages": run.pages.len(), "ms": ms(started)}),
    );
    let mut pages: Vec<SourcePage> = run
        .pages
        .iter()
        .map(|p| SourcePage {
            generator: "estate".into(),
            path: p.path.clone(),
            text: p.body.clone(),
        })
        .collect();
    if run.holds_code {
        let ledger = super::store::open_store_read_only(config, cwd)?;
        let (objects, relationships) =
            super::docs::sorted_by_id(ledger.all_objects()?, ledger.all_relationships()?);
        let t = std::time::Instant::now();
        let curated = super::docs::curated_summary_pages(config, &objects, &relationships);
        ekos_common::run_log::emit(
            "docs",
            "curated summary built",
            &serde_json::json!({"pages": curated.len(), "ms": ms(t)}),
        );
        for p in curated {
            pages.push(SourcePage {
                generator: "curated".into(),
                path: p.file_name,
                text: p.content,
            });
        }
    }
    for (g, dir) in includes {
        let tree = read_tree(dir)?;
        anyhow::ensure!(
            tree.iter().any(|(p, _)| p.ends_with(".md")),
            "--include {g}={}: no Markdown pages there",
            dir.display()
        );
        for (path, text) in tree {
            pages.push(SourcePage {
                generator: g.clone(),
                path,
                text,
            });
        }
    }

    let committed_path = config
        .ekos_dir(cwd)
        .join(crate::freshness::COMMITTED_MANIFEST);
    let committed = crate::freshness::read_manifest(&committed_path);
    let last_updated = committed
        .as_ref()
        .and_then(|m| m.committed_at)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    let ledger_commit = ledger_commit(config, cwd);
    let signoffs: BTreeMap<String, SignOff> = run
        .signoffs
        .iter()
        .filter_map(|(k, s)| Some((k.clone(), signoff(s)?)))
        .collect();
    let t = std::time::Instant::now();
    let composed = compose::compose(&ComposeInput {
        profile: &profile,
        level,
        pages: &pages,
        project: &run.provenance.project,
        last_updated: last_updated.as_deref(),
        ledger_commit: ledger_commit.as_deref(),
        source_revision: run.provenance.git_head.as_deref(),
        owners: &config.docs.owners,
        signoffs: &signoffs,
    })
    .map_err(anyhow::Error::msg)?;
    ekos_common::run_log::emit(
        "docs",
        "composed",
        &serde_json::json!({"pages": composed.pages.len(), "ms": ms(t)}),
    );
    let files: Vec<(String, String)> = composed
        .pages
        .iter()
        .map(|p| (p.path.clone(), p.text.clone()))
        .collect();
    let w = docs_estate::write_files(output, &files, MARKERS)?;
    let coverage = serde_json::to_value(&composed.coverage)?;
    let twin_files = super::docs_twin::files(&super::docs_twin::TwinInput {
        choice: twin,
        profile: &profile,
        includes,
        source: &run.twin,
        coverage: &coverage,
        ledger_commit: ledger_commit.as_deref(),
        owners: &config.docs.owners,
    });
    let tw = super::docs_twin::write(output, &twin_files)?;

    let record = serde_json::json!({
        "output": crate::home::canonical_dir(output)
            .unwrap_or_else(|_| output.to_path_buf())
            .display()
            .to_string(),
        "pages": files.len(),
        "written": w.written.len(),
        "unchanged": w.unchanged.len(),
        "removed": w.removed.len(),
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "committed_at": last_updated,
        "generators": pages.iter().map(|p| p.generator.as_str()).collect::<std::collections::BTreeSet<_>>(),
        "coverage": composed.coverage,
        // RFC 0297: what `ekos docs check` compares against.
        "twin": twin.as_str(),
        "ledger_commit": ledger_commit,
        "digests": page_digests(&profile, &run.twin),
    });
    let record_path = config.ekos_dir(cwd).join(RECORD);
    if let Some(dir) = record_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&record_path, format!("{record:#}\n")) {
        eprintln!("warning: {}: {e}", record_path.display());
    }
    ekos_common::run_log::emit("docs", "data-project pages written", &record);
    println!(
        "data-project docs: {} file(s) — {} written, {} unchanged, {} removed → {}",
        files.len(),
        w.written.len(),
        w.unchanged.len(),
        w.removed.len(),
        output.display()
    );
    println!("  {}", composed.coverage.headline);
    if twin.writes() {
        println!(
            "  twin: {} file(s) in {}/ — {} written, {} removed ([docs.twin] publish = \"{}\")",
            tw.files,
            super::docs_twin::DIR,
            tw.written.len(),
            tw.removed.len(),
            twin.as_str()
        );
    } else if !tw.removed.is_empty() {
        println!("  twin: none; {} old file(s) removed", tw.removed.len());
    }
    if !composed.coverage.unclaimed.is_empty() {
        println!(
            "  {} page(s) belong to no artifact: kept under architecture/other/",
            composed.coverage.unclaimed.len()
        );
    }
    for (s, l) in &run.licences {
        if !ekos_docs_gen::estate::licence_allows_text(l) {
            println!(
                "  {s}: licence {l} — its text is left out (set [docs-estate] licences.{s} to use it)"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_name_a_known_outside_generator() {
        let (g, d) = parse_include("lakehouse-docs=/tmp/x").unwrap();
        assert_eq!(g, "lakehouse-docs");
        assert_eq!(d, PathBuf::from("/tmp/x"));
        assert!(parse_include("estate=/tmp/x").is_err());
        assert!(parse_include("mkdocs=/tmp/x").is_err());
        assert!(parse_include("/tmp/x").is_err());
    }

    #[test]
    fn a_tree_is_read_sorted_without_evidence_or_vcs_directories() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("b")).unwrap();
        std::fs::create_dir_all(d.join("_evidence")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join("b/x.md"), "x").unwrap();
        std::fs::write(d.join("a.md"), "a").unwrap();
        std::fs::write(d.join("_evidence/e.json"), "{}").unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(d.join("img.png"), [0xff, 0xfe, 0x00]).unwrap();
        let t = read_tree(d).unwrap();
        let paths: Vec<&str> = t.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, vec!["a.md", "b/x.md"]);
    }
}
