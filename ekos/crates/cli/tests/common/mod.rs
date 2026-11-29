//! What the end-to-end tests on `tests/fixtures/ossie-tpcds` share: running the real `ekos`
//! binary in a scratch workspace and compiling the fixture's schema.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/ossie-tpcds")
}

pub fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ekos"))
        .args(args)
        .current_dir(cwd)
        .env("EKOS_HOME", cwd.join(".home"))
        .env("NO_COLOR", "1")
        .env_remove("EKOS_PROJECT")
        .env_remove("EKOS_TENANT")
        .env_remove("EKOS_CONFIG")
        .env_remove("EKOS_WORKSPACE")
        .env_remove("EKOS_READ_SCOPE")
        .output()
        .expect("running the ekos binary")
}

pub fn ok(cwd: &Path, args: &[&str]) -> String {
    let out = run(cwd, args);
    assert!(
        out.status.success(),
        "`ekos {}` failed:\n{}\n{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// A workspace with the fixture's schema and `[semantics]` on, not yet compiled.
pub fn tpcds_workspace(dir: &Path) -> PathBuf {
    let ws = dir.join("ws");
    copy_dir(&fixture().join("db"), &ws.join("db"));
    ok(&ws, &["init"]);
    let mut toml = std::fs::read_to_string(ws.join("ekos.toml")).unwrap();
    toml.push_str("\n[semantics]\nenabled = true\n");
    if toml.contains("[recover.sql]") {
        toml = toml.replace(
            "[recover.sql]",
            "[recover.sql]\ndefault-dialect = \"postgres\"",
        );
    } else {
        toml.push_str("\n[recover.sql]\ndefault-dialect = \"postgres\"\n");
    }
    std::fs::write(ws.join("ekos.toml"), toml).unwrap();
    ws
}

/// The five stages, in order; every stage's output.
pub fn pipeline(ws: &Path) -> String {
    let mut log = String::new();
    for stage in ["build", "recover", "resolve", "compile", "commit"] {
        log.push_str(&ok(ws, &[stage]));
    }
    log
}
