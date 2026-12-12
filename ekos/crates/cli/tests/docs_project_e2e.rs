//! RFC 0292 end to end through the binary: `ekos docs generate --layout data-project` on the
//! TPC-DS fixture workspace, alone and with another generator's tree included.

mod common;

use common::{ok, run};
use std::collections::BTreeMap;
use std::path::Path;

/// Every file under `dir`, path → bytes.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

fn generate(ws: &Path, out: &Path, extra: &[&str]) -> String {
    let out = out.to_string_lossy().to_string();
    let mut args = vec![
        "docs",
        "generate",
        "--layout",
        "data-project",
        "--output",
        out.as_str(),
    ];
    args.extend_from_slice(extra);
    // RFC 0297: a run must know where the twin goes; tests that do not care keep it in the repo.
    if !extra.contains(&"--twin") {
        args.extend_from_slice(&["--twin", "repo"]);
    }
    ok(ws, &args)
}

fn check(ws: &Path, extra: &[&str]) -> (bool, String) {
    let mut args = vec!["docs", "check"];
    args.extend_from_slice(extra);
    let o = run(ws, &args);
    (
        o.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// RFC 0297 "Done when": the check passes on a fresh generation and fails after a hand edit of
/// a dataset file, after a ledger commit that changes a documented table, and on a manual section
/// naming a column that is gone; nothing runs before the twin's destination is chosen.
#[test]
fn docs_check_passes_fresh_and_fails_on_each_kind_of_drift() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let out = dir.path().join("docs");
    let o_str = out.to_string_lossy().to_string();
    let base = [
        "docs",
        "generate",
        "--layout",
        "data-project",
        "--output",
        o_str.as_str(),
    ];

    // Unset and nobody to ask: refused, naming the setting; nothing written.
    let o = run(&ws, &base);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("[docs.twin] publish is not set"));
    assert!(!out.exists());

    ok(&ws, &["docs", "twin", "repo"]);
    assert!(
        std::fs::read_to_string(ws.join("ekos.toml"))
            .unwrap()
            .contains("publish = \"repo\"")
    );
    ok(&ws, &base);
    let model = out.join("_model");
    let store = model.join("datasets/source.store.yaml");
    let yaml = std::fs::read_to_string(&store).unwrap();
    assert!(
        yaml.contains("page: source/data-model/") && yaml.contains("doc_id: "),
        "{yaml}"
    );
    assert!(model.join("coverage.json").is_file() && model.join("manifest.json").is_file());
    let (passed, text) = check(&ws, &[]);
    assert!(passed, "{text}");
    assert!(text.contains("ok: no finding"), "{text}");

    // A hand edit of a dataset file.
    std::fs::write(&store, yaml.replace("name: store", "name: shop")).unwrap();
    let (passed, text) = check(&ws, &[]);
    assert!(!passed && text.contains("edited by hand"), "{text}");
    ok(&ws, &base);
    assert!(check(&ws, &[]).0, "a regeneration puts the twin back");

    // A manual section naming a column the table does not have.
    let page = out.join("business/index.md");
    let text = std::fs::read_to_string(&page).unwrap();
    // An unfilled section waits at the end of the page as a comment (RFC 0298 §4.5): a person
    // writes between its markers.
    let edited = text.replacen(
        "<!-- To be written",
        "See `store.s_no_such_column`.\n<!-- To be written",
        1,
    );
    assert_ne!(
        edited, text,
        "the business overview is a stub with a manual section"
    );
    std::fs::write(&page, edited).unwrap();
    let (passed, text) = check(&ws, &["--json"]);
    assert!(!passed, "{text}");
    let report: serde_json::Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
    assert_eq!(report["findings"][0]["check"], "manual", "{report:#}");
    std::fs::write(
        &page,
        std::fs::read_to_string(&page)
            .unwrap()
            .replace("See `store.s_no_such_column`.\n", ""),
    )
    .unwrap();
    assert!(check(&ws, &[]).0);

    // A ledger commit that changes a documented table.
    let sql = ws.join("db/tpcds.sql");
    let ddl = std::fs::read_to_string(&sql).unwrap();
    std::fs::write(
        &sql,
        ddl.replace(
            "    s_store_name         varchar(50),\n",
            "    s_store_name         varchar(50),\n    s_manager            varchar(40),\n",
        ),
    )
    .unwrap();
    common::pipeline(&ws);
    let (passed, text) = check(&ws, &[]);
    assert!(!passed, "{text}");
    assert!(
        text.contains("ledger") && text.contains("store.md: its table changed"),
        "{text}"
    );
    ok(&ws, &base);
    assert!(check(&ws, &[]).0, "regenerated: in step again");

    // `none` removes the twin; the check then looks at the ledger only.
    let o = generate(&ws, &out, &["--twin", "none"]);
    assert!(o.contains("old file(s) removed"), "{o}");
    assert!(!model.exists());
    let (passed, text) = check(&ws, &[]);
    assert!(
        passed && text.contains("only ledger drift is checked"),
        "{text}"
    );
}

#[test]
fn the_estate_alone_composes_into_one_tree_and_a_rerun_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let out = dir.path().join("docs");
    let first = generate(&ws, &out, &[]);
    assert!(first.contains("Must: "), "{first}");
    let a = tree(&out);
    for p in [
        "index.md",
        "coverage.md",
        "business/glossary.md",
        "source/overview.md",
    ] {
        assert!(
            a.contains_key(p),
            "{p} missing: {:?}",
            a.keys().collect::<Vec<_>>()
        );
    }
    assert!(
        a.keys().any(|k| k.starts_with("source/data-model/")),
        "the estate's tables are under source/"
    );
    let coverage = String::from_utf8(a["coverage.md"].clone()).unwrap();
    assert!(coverage.contains("| `DM-TGT-PHY` |"), "{coverage}");
    assert!(
        coverage.contains("not applicable"),
        "no lakehouse: target slots"
    );
    let home = String::from_utf8(a["source/overview.md"].clone()).unwrap();
    assert!(home.contains("doc_id: DA-SRC\n"), "{home}");
    assert!(home.contains("ekos_docs_profile: data-project@2\n"));

    let second = generate(&ws, &out, &[]);
    assert!(second.contains(" 0 written,"), "{second}");
    assert_eq!(
        a,
        tree(&out),
        "a rerun on the same ledger is byte-identical"
    );

    // The coverage is recorded for the console beside the estate's record.
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(ws.join(".ekos/docs/data-project.json")).unwrap())
            .unwrap();
    assert_eq!(record["coverage"]["profile"], "data-project@2");
    assert_eq!(record["coverage"]["level"], "auto");
}

#[test]
fn an_included_tree_is_composed_and_its_stale_pages_go_on_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let lh = dir.path().join("lh");
    let page = |path: &str, title: &str, body: &str| {
        let p = lh.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            p,
            format!("---\ntitle: \"{title}\"\norder: 1\nekos_generated: true\n---\n\n# {title}\n\n{body}\n"),
        )
        .unwrap();
    };
    page(
        "index.md",
        "tpcds — data documentation",
        "## At a glance\n\n| | Value |\n|---|---|\n| Silver models | 3 |\n",
    );
    page("business/index.md", "Business", "[Glossary](glossary.md)");
    page(
        "business/glossary.md",
        "Glossary",
        "| term |\n|---|\n| Store |",
    );
    page("target/index.md", "Target", "[Home](../index.md)");
    page("extra/odd.md", "Odd", "x");
    let include = format!("lakehouse-docs={}", lh.display());
    let out = dir.path().join("docs");
    let text = generate(&ws, &out, &["--include", &include]);
    assert!(text.contains("1 page(s) belong to no artifact"), "{text}");
    let t = tree(&out);
    let business = String::from_utf8(t["business/index.md"].clone()).unwrap();
    assert!(business.contains("doc_id: BUS-OVW\n"), "{business}");
    assert!(business.contains("status: generated\n"), "{business}");
    let glossary = String::from_utf8(t["business/glossary.md"].clone()).unwrap();
    assert!(
        glossary.contains("## Terms of the data product"),
        "{glossary}"
    );
    assert!(t.contains_key("architecture/other/extra/odd.md"));
    let home = String::from_utf8(t["index.md"].clone()).unwrap();
    assert!(
        home.contains("Silver models"),
        "the included home's numbers are on the composed home"
    );

    // A page the standalone estate layout left in the same directory goes too.
    std::fs::create_dir_all(out.join("data-model")).unwrap();
    std::fs::write(
        out.join("data-model/old.md"),
        "---\ntitle: \"old\"\nekos_estate_version: 3\n---\n\n# old\n",
    )
    .unwrap();
    // A hand-written page stays; a composed page no longer produced goes.
    std::fs::write(out.join("notes.md"), "# mine\n").unwrap();
    std::fs::remove_file(lh.join("extra/odd.md")).unwrap();
    let text = generate(&ws, &out, &["--include", &include]);
    assert!(text.contains("2 removed"), "{text}");
    assert!(!out.join("data-model").exists());
    assert!(out.join("notes.md").exists());
    assert!(!out.join("architecture/other/extra/odd.md").exists());
}

#[test]
fn flags_of_the_layout_are_refused_elsewhere_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let o = run(
        &ws,
        &[
            "docs",
            "generate",
            "--layout",
            "estate",
            "--profile",
            "must",
        ],
    );
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("data-project only"));
    let o = run(
        &ws,
        &[
            "docs",
            "generate",
            "--layout",
            "data-project",
            "--profile",
            "most",
        ],
    );
    assert!(!o.status.success());
    let o = run(
        &ws,
        &[
            "docs",
            "generate",
            "--layout",
            "data-project",
            "--include",
            "estate=/tmp",
        ],
    );
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown generator"));
}
