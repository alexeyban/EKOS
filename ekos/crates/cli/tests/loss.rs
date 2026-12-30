//! RFC 0329 part D, through the real binary: everything observed can be read back, or the report
//! says what cannot and `--fail-on-loss` fails.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn ekos(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ekos"));
    for var in [
        "EKOS_PROJECT",
        "EKOS_TENANT",
        "EKOS_CONFIG",
        "EKOS_WORKSPACE",
    ] {
        c.env_remove(var);
    }
    let out = c.args(args).current_dir(dir).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn loss(dir: &Path) -> (bool, Value) {
    let (ok, text) = ekos(dir, &["coverage", "--loss", "--fail-on-loss", "--json"]);
    (ok, serde_json::from_str(&text).unwrap())
}

#[test]
fn everything_is_readable_until_a_source_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let body: String = (0..1000)
        .map(|i| format!("    let _x{i} = {i};\n"))
        .collect();
    std::fs::write(dir.join("long.rs"), format!("fn long() {{\n{body}}}\n")).unwrap();
    std::fs::write(dir.join("broken.rs"), "fn broken( {\n").unwrap();
    std::fs::write(
        dir.join("macros.rs"),
        "thread_local! { static A: u8 = 1; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("page.md"),
        format!("# Page\n\n{}\n", "word ".repeat(1200)),
    )
    .unwrap();
    std::fs::write(
        dir.join("k.rs"),
        "pub const API_KEY: &str = \"abcd1234efgh\";\n",
    )
    .unwrap();
    assert!(ekos(dir, &["init"]).0);
    for step in ["build", "recover", "resolve", "compile", "commit"] {
        assert!(ekos(dir, &[step]).0, "{step}");
    }

    let (ok, r) = loss(dir);
    assert!(ok, "{r}");
    assert_eq!(r["files_readable"], r["files_observed"]);
    assert_eq!(r["bytes_readable"], r["bytes_observed"]);
    assert_eq!(
        (&r["cut_texts"], &r["cut_texts_by_reference"]),
        (&1.into(), &1.into())
    );
    assert_eq!(r["files_unparsed"][0]["what"], "broken.rs");
    assert_eq!(r["files_with_redactions"], serde_json::json!(["k.rs"]));

    std::fs::write(dir.join("long.rs"), "fn long() {}\n").unwrap();
    let (ok, r) = loss(dir);
    assert!(!ok);
    assert_eq!(r["files_unreadable"][0]["what"], "long.rs");
    assert_eq!(r["cut_texts_unreachable"].as_array().unwrap().len(), 1);
}
