//! RFC 0264 amendment (RFC 0278 D4): on every corpus project, the reader finds every job item the
//! census finds by root element (`evals/talend/corpus-census.json`, `job_items_anywhere`).
//!
//! Needs `EKOS_TALEND_CORPUS` (the directory `scripts/talend-fixtures.sh --corpus` fills, one
//! folder per corpus entry); skipped, saying so, when unset.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Distinct jobs as the census counts them: directory and the name before `_<version>`.
fn distinct_jobs(p: &ekos_talend::Project) -> usize {
    p.jobs
        .iter()
        .map(|j| {
            let (dir, file) = j.path.rsplit_once('/').unwrap_or(("", &j.path));
            let stem = file.trim_end_matches(".item");
            let name = match stem.rsplit_once('_') {
                Some((n, v)) if v.starts_with(|c: char| c.is_ascii_digit()) => n,
                _ => stem,
            };
            (dir.to_string(), name.to_string())
        })
        .collect::<BTreeSet<_>>()
        .len()
}

#[test]
fn every_job_item_of_the_corpus_is_read() {
    let Some(root) = std::env::var_os("EKOS_TALEND_CORPUS").map(PathBuf::from) else {
        eprintln!("skipped: EKOS_TALEND_CORPUS is not set (scripts/talend-fixtures.sh --corpus)");
        return;
    };
    let census: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../evals/talend/corpus-census.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut wrong = BTreeMap::new();
    let mut checked = 0;
    for (entry, e) in census.as_object().unwrap() {
        let dir = root.join(entry);
        assert!(dir.is_dir(), "{} is not fetched", dir.display());
        let read: BTreeMap<String, ekos_talend::Project> = common::projects(&dir)
            .into_iter()
            .map(|p| {
                (
                    if p.root.is_empty() {
                        ".".into()
                    } else {
                        p.root.clone()
                    },
                    p,
                )
            })
            .collect();
        for (project, c) in e["projects"].as_object().unwrap() {
            let want = c["job_items_anywhere"]["jobs"].as_u64().unwrap() as usize;
            let got = read.get(project).map_or(0, distinct_jobs);
            checked += 1;
            if got != want {
                wrong.insert(format!("{entry}/{project}"), (got, want));
            }
        }
    }
    assert!(checked > 0);
    assert!(wrong.is_empty(), "(read, census) per project: {wrong:#?}");
}
