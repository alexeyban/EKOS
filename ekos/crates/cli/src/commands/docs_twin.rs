//! RFC 0297: the machine-readable twin of `--layout data-project` (`_model/` beside the pages),
//! and where it goes (`[docs.twin] publish`).
//!
//! The twin holds what each generator wrote under its own `_model/` (lakehouse-docs: datasets,
//! the mapping, the registers, OpenLineage), the source tables' datasets from the estate, the
//! coverage and a manifest of every file with its SHA-256. A dataset's `page:` is rewritten to the
//! page's place in the composed tree and gains the `doc_id` of the artifact claiming it, so the
//! twin and the pages point at each other.

use anyhow::{Context, Result, bail};
use ekos_compiler_core::{EkosConfig, TwinPublish};
use ekos_docs_gen::profile::{Place, Profile};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub const DIR: &str = "_model";
pub const MANIFEST: &str = "manifest.json";

/// The project's `ekos.toml`.
pub fn config_file(config: &EkosConfig, cwd: &Path) -> PathBuf {
    config
        .location
        .as_ref()
        .map(ekos_compiler_core::ProjectLocation::config_path)
        .unwrap_or_else(|| cwd.join("ekos.toml"))
}

/// `config_text` with `[docs.twin] publish = <choice>`; everything else, comments included, kept.
pub fn with_twin(config_text: &str, choice: TwinPublish) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = config_text.parse().context("parsing ekos.toml")?;
    // A new `[docs]` is implicit: the file gets `[docs.twin]` alone, not an empty `[docs]` above it.
    let mut implicit = toml_edit::Table::new();
    implicit.set_implicit(true);
    let docs = doc
        .entry("docs")
        .or_insert(toml_edit::Item::Table(implicit));
    let Some(docs) = docs.as_table_like_mut() else {
        bail!("ekos.toml: `docs` is not a table");
    };
    let twin = docs
        .entry("twin")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    let Some(twin) = twin.as_table_like_mut() else {
        bail!("ekos.toml: `docs.twin` is not a table");
    };
    twin.insert("publish", toml_edit::value(choice.as_str()));
    let text = doc.to_string();
    let _: EkosConfig = toml::from_str(&text).context("the edited ekos.toml is invalid")?;
    Ok(text)
}

/// `ekos docs twin <choice>`: save the choice in the project's `ekos.toml`.
pub fn set(config: &EkosConfig, cwd: &Path, choice: TwinPublish) -> Result<PathBuf> {
    let path = config_file(config, cwd);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(&path, with_twin(&text, choice)?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

/// What the run does with the twin: the flag, else `[docs.twin] publish`, else — at a terminal —
/// the answer to a question, saved; a run nobody can ask fails, naming the setting.
pub fn resolve(config: &EkosConfig, cwd: &Path, flag: Option<TwinPublish>) -> Result<TwinPublish> {
    if let Some(c) = flag.or_else(|| config.docs.twin.as_ref().map(|t| t.publish)) {
        return Ok(c);
    }
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        bail!(
            "[docs.twin] publish is not set. Choose where the machine-readable twin (_model/) goes \
             before the first --layout data-project run — `ekos docs twin repo|wiki|both|none` \
             (or `--twin` for one run):\n{}",
            choices()
        );
    }
    eprintln!(
        "Where should the machine-readable twin (_model/) of the documentation go?\n{}",
        choices()
    );
    loop {
        eprint!("choice [repo/wiki/both/none]: ");
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            bail!("no answer: [docs.twin] publish is still not set");
        }
        if let Some(c) = TwinPublish::parse(line.trim()) {
            let path = set(config, cwd, c)?;
            eprintln!(
                "saved [docs.twin] publish = \"{}\" in {}",
                c.as_str(),
                path.display()
            );
            return Ok(c);
        }
    }
}

fn choices() -> String {
    TwinPublish::ALL
        .iter()
        .map(|c| format!("  {:<5} {}", c.as_str(), c.meaning()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A dataset file's `page:` line moved to the composed tree, with the claiming artifact's
/// `doc_id` (and the steward the configuration names for it) after it.
fn place_dataset(
    text: &str,
    generator: &str,
    profile: &Profile,
    owners: &BTreeMap<String, String>,
) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let Some(page) = line.strip_prefix("page: ") else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let page = page.trim().trim_matches(|c| c == '\'' || c == '"');
        let placed = match profile.place(generator, page) {
            Some(Place::Path(p)) => p,
            _ => page.to_string(),
        };
        out.push_str(&format!("page: {placed}\n"));
        if let Some(a) = profile.claim(&placed) {
            out.push_str(&format!("doc_id: {}\n", a.id));
            // A dataset without a steward of its own gets the person `[docs] owners` names for
            // the artifact that documents it.
            if !text.contains("\nsteward:")
                && let Some(s) = owners.get(&a.id).or_else(|| owners.get(&a.owner_role))
            {
                out.push_str(&format!("steward:\n- {s:?}\n"));
            }
        }
    }
    out
}

/// Every file of a generator's `_model/` except its own manifest, as (relative path, bytes).
fn read_generator_twin(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let base = dir.join(DIR);
    let mut out = Vec::new();
    let mut stack = vec![base.clone()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(bytes) = std::fs::read(&p) {
                let rel = p
                    .strip_prefix(&base)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel != MANIFEST {
                    out.push((rel, bytes));
                }
            }
        }
    }
    out.sort();
    out
}

/// What [`write`] needs.
pub struct TwinInput<'a> {
    pub choice: TwinPublish,
    pub profile: &'a Profile,
    pub includes: &'a [(String, PathBuf)],
    pub source: &'a [ekos_docs_gen::estate::twin::TwinDataset],
    pub coverage: &'a serde_json::Value,
    pub ledger_commit: Option<&'a str>,
    pub owners: &'a BTreeMap<String, String>,
    /// RFC 0298: the guide's ranking of the source tables, as `ranking.json`.
    pub ranking: Option<&'a [ekos_docs_gen::estate::guide::Rank]>,
}

/// What a write did, by file.
#[derive(Debug, Default)]
pub struct TwinWritten {
    pub written: Vec<String>,
    pub unchanged: Vec<String>,
    pub removed: Vec<String>,
    pub files: usize,
}

/// The twin's files, in memory (`choice == none`: none).
pub fn files(t: &TwinInput<'_>) -> BTreeMap<String, Vec<u8>> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    if !t.choice.writes() {
        return files;
    }
    for (generator, dir) in t.includes {
        for (rel, bytes) in read_generator_twin(dir) {
            let bytes = if rel.starts_with("datasets/") && rel.ends_with(".yaml") {
                place_dataset(
                    &String::from_utf8_lossy(&bytes),
                    generator,
                    t.profile,
                    t.owners,
                )
                .into_bytes()
            } else {
                bytes
            };
            files.insert(rel, bytes);
        }
    }
    for d in t.source {
        files.insert(
            d.file.clone(),
            place_dataset(&d.yaml, "estate", t.profile, t.owners).into_bytes(),
        );
    }
    files.insert(
        "coverage.json".into(),
        format!("{:#}\n", t.coverage).into_bytes(),
    );
    if let Some(r) = t.ranking {
        let v = serde_json::json!({ "ekos_ranking": 1, "tables": r });
        files.insert("ranking.json".into(), format!("{v:#}\n").into_bytes());
    }
    let manifest = serde_json::json!({
        "ekos_twin": 1,
        "profile": t.profile.tag(),
        "ledger_commit": t.ledger_commit,
        "generators": std::iter::once("estate").chain(t.includes.iter().map(|(g, _)| g.as_str())).collect::<Vec<_>>(),
        "files": files.iter().map(|(k, v)| (k.clone(), sha(v))).collect::<BTreeMap<_, _>>(),
    });
    files.insert(MANIFEST.into(), format!("{manifest:#}\n").into_bytes());
    files
}

/// The files the manifest under `output` lists (and the manifest itself), when there is one.
pub fn listed(output: &Path) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(output.join(DIR).join(MANIFEST)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("ekos_twin")?;
    v.get("files")?.as_object().map(|m| {
        m.iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
            .collect()
    })
}

/// Write the twin under `output/_model/`: only changed files; a file the previous manifest listed
/// and this twin lacks is deleted (a file nobody generated is never touched).
pub fn write(output: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<TwinWritten> {
    let base = output.join(DIR);
    let mut w = TwinWritten {
        files: files.len(),
        ..Default::default()
    };
    let old: Vec<String> = listed(output)
        .map(|l| {
            l.into_keys()
                .chain(std::iter::once(MANIFEST.into()))
                .collect()
        })
        .unwrap_or_default();
    for (rel, bytes) in files {
        let f = base.join(rel);
        if std::fs::read(&f).ok().as_deref() == Some(bytes.as_slice()) {
            w.unchanged.push(rel.clone());
            continue;
        }
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&f, bytes).with_context(|| format!("writing {}", f.display()))?;
        w.written.push(rel.clone());
    }
    for rel in old {
        if !files.contains_key(&rel) && base.join(&rel).is_file() {
            std::fs::remove_file(base.join(&rel))?;
            w.removed.push(rel);
        }
    }
    remove_empty_dirs(&base);
    Ok(w)
}

fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        if e.path().is_dir() {
            remove_empty_dirs(&e.path());
        }
    }
    let _ = std::fs::remove_dir(dir); // fails, as intended, while it holds anything
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_saved_without_touching_the_rest() {
        let text = "# mine\n[docs]\nowners = { \"Data Steward\" = \"Ana\" }\n";
        let out = with_twin(text, TwinPublish::Repo).unwrap();
        assert!(out.starts_with("# mine\n"), "{out}");
        let c: EkosConfig = toml::from_str(&out).unwrap();
        assert_eq!(c.docs.twin.unwrap().publish, TwinPublish::Repo);
        assert_eq!(c.docs.owners["Data Steward"], "Ana");
        let again = with_twin(&out, TwinPublish::None).unwrap();
        let c: EkosConfig = toml::from_str(&again).unwrap();
        assert_eq!(c.docs.twin.unwrap().publish, TwinPublish::None);
        // No `[docs]` yet: only `[docs.twin]` is written, never an empty `[docs]` header.
        assert_eq!(
            with_twin("[workspace]\nroot = \".\"\n", TwinPublish::Wiki).unwrap(),
            "[workspace]\nroot = \".\"\n\n[docs.twin]\npublish = \"wiki\"\n"
        );
    }

    #[test]
    fn a_dataset_points_at_its_composed_page_and_artifact() {
        let p = Profile::data_project();
        let owners = BTreeMap::from([("Data Steward".to_string(), "Ana".to_string())]);
        let y = place_dataset(
            "name: x\npage: governance/data-dictionary.md\ncolumns: []\n",
            "lakehouse-docs",
            &p,
            &owners,
        );
        assert!(
            y.contains(
                "page: governance/data-dictionary.md\ndoc_id: DM-TGT-DICT\nsteward:\n- \"Ana\"\n"
            ),
            "{y}"
        );
        let s = place_dataset("page: data-model/c/c_order.md\n", "estate", &p, &owners);
        assert!(
            s.starts_with("page: source/data-model/c/c_order.md\ndoc_id: "),
            "{s}"
        );
    }

    #[test]
    fn a_rewrite_keeps_unchanged_files_and_drops_only_listed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = BTreeMap::new();
        files.insert("a.yaml".to_string(), b"a\n".to_vec());
        files.insert("sub/b.json".to_string(), b"{}\n".to_vec());
        let manifest = serde_json::json!({"ekos_twin": 1, "files": {"a.yaml": sha(b"a\n"), "sub/b.json": sha(b"{}\n")}});
        files.insert(MANIFEST.into(), format!("{manifest:#}\n").into_bytes());
        let w = write(dir.path(), &files).unwrap();
        assert_eq!(w.written.len(), 3);
        std::fs::write(dir.path().join("_model/mine.txt"), "hand").unwrap();
        files.remove("sub/b.json");
        let w = write(dir.path(), &files).unwrap();
        assert_eq!(w.removed, ["sub/b.json"]);
        assert!(dir.path().join("_model/mine.txt").exists());
        assert!(
            !dir.path().join("_model/sub").exists(),
            "an emptied folder goes"
        );
    }
}
