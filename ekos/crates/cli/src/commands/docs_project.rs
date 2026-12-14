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
use std::collections::{BTreeMap, BTreeSet};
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

/// RFC 0298: what the guide needs from an included generator's twin — its gold marts with the
/// source tables they read (through silver and bronze), and how each source table is loaded.
pub fn reader_input(
    config: &EkosConfig,
    includes: &[(String, PathBuf)],
) -> ekos_docs_gen::estate::guide::ReaderInput {
    use ekos_docs_gen::estate::guide::{Loaded, Mart, ReaderInput};
    let mut r = ReaderInput {
        core: config
            .docs
            .reader
            .as_ref()
            .map(|c| c.core.clone())
            .unwrap_or_default(),
        core_size: config
            .docs
            .reader
            .as_ref()
            .and_then(|c| c.core_size)
            .unwrap_or(0),
        ..Default::default()
    };
    for (g, dir) in includes {
        let Ok(entries) = std::fs::read_dir(dir.join("_model").join("datasets")) else {
            continue;
        };
        let mut sets: Vec<serde_json::Value> = entries
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter_map(|t| serde_yaml::from_str(&t).ok())
            .collect();
        sets.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        if sets.is_empty() {
            continue;
        }
        r.generator = g.clone();
        let str_of = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let list = |v: &serde_json::Value, k: &str| -> Vec<String> {
            v[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        };
        // bronze relation → source table (from the page it documents: `source/tables/<s>.<t>.md`).
        let mut bronze: BTreeMap<String, String> = BTreeMap::new();
        for b in sets.iter().filter(|v| v["layer"] == "bronze") {
            let page = str_of(b, "page");
            let Some(file) = page
                .strip_prefix("source/tables/")
                .and_then(|p| p.strip_suffix(".md"))
            else {
                continue;
            };
            // The estate keys a table by its name alone (`PUBLIC.RENTAL` → `RENTAL`).
            let table = ekos_docs_gen::estate::table_key(file.rsplit('.').next().unwrap_or(file));
            bronze.insert(str_of(b, "name"), table.clone());
            r.loaded.insert(
                table,
                Loaded {
                    bronze: str_of(b, "name"),
                    load_mode: b["load_mode"].as_str().map(str::to_string),
                    ..Default::default()
                },
            );
        }
        let specs = spec_pages(dir);
        let mut silver: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for s in sets.iter().filter(|v| v["layer"] == "silver") {
            let tables: BTreeSet<String> = list(s, "inputs")
                .iter()
                .filter_map(|i| bronze.get(i).cloned())
                .collect();
            for t in &tables {
                if let Some(l) = r.loaded.get_mut(t) {
                    l.silver = s["model"].as_str().map(str::to_string);
                    l.silver_page = s["page"].as_str().map(str::to_string);
                    l.spec = s["specification"]
                        .as_str()
                        .and_then(|id| specs.get(id).cloned());
                }
            }
            silver.insert(str_of(s, "name"), tables);
        }
        for m in sets.iter().filter(|v| v["layer"] == "gold") {
            let reads: BTreeSet<String> = list(m, "inputs")
                .iter()
                .flat_map(|i| {
                    silver
                        .get(i)
                        .cloned()
                        .or_else(|| bronze.get(i).map(|t| BTreeSet::from([t.clone()])))
                        .unwrap_or_default()
                })
                .collect();
            r.marts.push(Mart {
                name: m["model"]
                    .as_str()
                    .map_or_else(|| str_of(m, "name"), str::to_string),
                page: str_of(m, "page"),
                description: str_of(m, "description"),
                grain: list(m, "primary_key"),
                reads,
            });
        }
    }
    r
}

/// `TR-nnn` → its page, from an included tree's `target/transformations/`.
fn spec_pages(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_dir(dir.join("target").join("transformations"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let id = name.split('-').take(2).collect::<Vec<_>>().join("-");
            (id.starts_with("TR-") && name.ends_with(".md"))
                .then(|| (id, format!("target/transformations/{name}")))
        })
        .collect()
}

/// RFC 0298 §4.5: the attention page counts the manual sections nobody filled, over the other
/// pages' final text (so it is written once per run, and not at all when nothing changed).
fn fill_attention(pages: &mut [(String, String)]) {
    let mut by_dir: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (rel, body) in pages.iter() {
        if !rel.ends_with(".md") || rel == ATTENTION {
            continue;
        }
        let waiting = body.matches(ekos_docs_gen::md::TO_FILL).count();
        if waiting == 0 {
            continue;
        }
        let sections = body
            .split(ekos_docs_gen::md::TO_FILL)
            .nth(1)
            .map_or(0, |t| t.matches("<!-- ekos:manual id=").count());
        let dir = rel.split('/').next().unwrap_or("").to_string();
        let e = by_dir.entry(dir).or_default();
        e.0 += 1;
        e.1 += sections;
    }
    let Some((_, text)) = pages.iter_mut().find(|(rel, _)| rel == ATTENTION) else {
        return;
    };
    if !text.contains(ekos_docs_gen::estate::guide::TO_FILL_MARK) {
        return;
    }
    let total: usize = by_dir.values().map(|(_, s)| s).sum();
    let mut said = if total == 0 {
        "Every section for people is written.".to_string()
    } else {
        format!(
            "{total} section(s) on {} page(s) wait for a person — business meaning, owners, reasons. Each waits at the end of its page; write between its markers and the next generation moves it into place.\n\n",
            by_dir.values().map(|(p, _)| p).sum::<usize>()
        )
    };
    if total > 0 {
        let rows: Vec<String> = by_dir
            .iter()
            .map(|(d, (p, s))| format!("| `{d}/` | {p} | {s} |"))
            .collect();
        said.push_str(&format!(
            "| section of the tree | pages | sections |\n|---|---|---|\n{}\n",
            rows.join("\n")
        ));
    }
    *text = text.replace(ekos_docs_gen::estate::guide::TO_FILL_MARK, &said);
}

/// The guide's attention page, filled from the others.
const ATTENTION: &str = "guide/attention.md";

/// `ekos docs generate --layout data-project`
pub fn generate(
    config: &EkosConfig,
    cwd: &Path,
    output: &Path,
    level: Level,
    includes: &[(String, PathBuf)],
    twin: Option<TwinPublish>,
) -> Result<()> {
    generate_with(config, cwd, output, level, includes, twin, None)
}

/// RFC 0298 §4.4: narration, when asked for — whether a metered model may be called.
#[derive(Debug, Clone, Copy)]
pub struct Narration {
    pub allow_metered: bool,
}

/// [`generate`], with the guide's narration (`--narrate`).
pub fn generate_with(
    config: &EkosConfig,
    cwd: &Path,
    output: &Path,
    level: Level,
    includes: &[(String, PathBuf)],
    twin: Option<TwinPublish>,
    narration: Option<Narration>,
) -> Result<()> {
    if let Some(n) = narration {
        // Before any work: a billed call needs the person's consent.
        super::migrate_logic::model_call_allowed(config, n.allow_metered)?;
    }
    // RFC 0297: asked (or refused) before any work, so nothing is written before the choice.
    let twin = super::docs_twin::resolve(config, cwd, twin)?;
    let profile = Profile::data_project();
    let started = std::time::Instant::now();
    let ms = |t: std::time::Instant| t.elapsed().as_millis() as u64;
    let reader = reader_input(config, includes);
    let run = docs_estate::build_with(config, cwd, Some(&reader))?;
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
    // RFC 0298 §4.4: narration replaces the template text of the blocks it can support.
    let mut run = run;
    if let (Some(_), Some(g)) = (narration, run.guide.as_mut()) {
        let llm = super::recover::build_llm_provider_strict_for(
            config,
            ekos_recovery::Task::Description,
            &config.artifact_dir(cwd),
        )?;
        let n = super::docs_narrate::narrate_all(
            llm,
            &g.bundles,
            &super::docs_narrate::cache_dir(config, cwd),
        )?;
        super::docs_narrate::apply(&mut g.pages, &n);
        println!(
            "  narration: {} block(s) — {} model call(s), {} from the cache, {} kept the template text, {} sentence(s) removed by the claim check",
            g.bundles.len(),
            n.called,
            n.cached,
            n.fell_back,
            n.removed
        );
    }
    // RFC 0298: the reader layer, as estate pages under `guide/` (and the reference's scope).
    if let Some(g) = &run.guide {
        for p in &g.pages {
            pages.push(SourcePage {
                generator: "estate".into(),
                path: p.path.clone(),
                text: p.body.clone(),
            });
        }
    }
    if run.holds_code {
        let ledger = super::store::open_store_read_only(config, cwd)?;
        let (objects, relationships) =
            super::docs::sorted_by_id(ledger.all_objects()?, ledger.all_relationships()?);
        let t = std::time::Instant::now();
        // RFC 0298 R11/R12: pages for people — at most 30 data-flow sequences, each small.
        let curated =
            super::docs::curated_summary_pages(config, &objects, &relationships, Some(30));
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
    let w = docs_estate::write_files_with(output, &files, MARKERS, fill_attention)?;
    let coverage = serde_json::to_value(&composed.coverage)?;
    let twin_files = super::docs_twin::files(&super::docs_twin::TwinInput {
        choice: twin,
        profile: &profile,
        includes,
        source: &run.twin,
        coverage: &coverage,
        ledger_commit: ledger_commit.as_deref(),
        owners: &config.docs.owners,
        ranking: run.guide.as_ref().map(|g| g.ranking.as_slice()),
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

    /// The attention page is filled from the other pages before anything is written, so a run
    /// over an unchanged tree writes nothing (it was rewritten every time, with the same bytes).
    #[test]
    fn a_second_run_rewrites_no_page_the_attention_page_included() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![
            (
                ATTENTION.to_string(),
                format!(
                    "---\nekos_docs_profile: x\n---\n# What needs attention\n\n{}\n",
                    ekos_docs_gen::estate::guide::TO_FILL_MARK
                ),
            ),
            (
                "source/t.md".to_string(),
                "---\nekos_docs_profile: x\n---\n# T\n\nA table.\n\n<!-- ekos:manual id=\"t.notes\" -->\n<!-- Who owns it. -->\n<!-- /ekos:manual -->\n".to_string(),
            ),
        ];
        let first =
            docs_estate::write_files_with(dir.path(), &files, MARKERS, fill_attention).unwrap();
        assert_eq!(first.written.len(), 2);
        let page = std::fs::read_to_string(dir.path().join(ATTENTION)).unwrap();
        assert!(
            page.contains("1 section(s) on 1 page(s) wait for a person"),
            "{page}"
        );
        assert!(page.contains("| `source/` | 1 | 1 |"), "{page}");
        let second =
            docs_estate::write_files_with(dir.path(), &files, MARKERS, fill_attention).unwrap();
        assert!(second.written.is_empty(), "{:?}", second.written);
        assert_eq!(second.unchanged.len(), 2);
    }
}
