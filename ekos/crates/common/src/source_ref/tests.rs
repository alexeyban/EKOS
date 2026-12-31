use super::*;

const BODY: &str = "fn f() {\n    let token = \"AKIAABCDEFGHIJKLMNOP\";\n}";

fn reader<'a>(
    base: &Path,
    redaction: &'a RedactionConfig,
    head: Option<String>,
) -> SourceReader<'a> {
    SourceReader {
        bases: vec![base.to_path_buf()],
        redaction,
        git_head: head,
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_span_is_read_moved_or_taken_from_git_and_never_guessed() {
    let dir = tempfile::tempdir().unwrap();
    let config = RedactionConfig::default();
    let file = dir.path().join("a.rs");
    std::fs::write(&file, format!("// top\n{BODY}\n")).unwrap();
    let hash = text_hash(&lines_of(&redact(BODY, &config), 1, 3));
    let ask = |head| reader(dir.path(), &config, head).span("a.rs", (2, 4), &hash, "fn f() {");

    let found = ask(None).unwrap();
    assert_eq!((found.start_line, &found.origin), (2, &Origin::File));
    assert!(found.text.contains("[REDACTED") && !found.text.contains("AKIAABCD"));

    std::fs::write(&file, format!("// top\n\nfn f() {{\n}}\n\n{BODY}\n")).unwrap();
    let found = ask(None).unwrap();
    assert_eq!((found.start_line, &found.origin), (6, &Origin::Moved));

    std::fs::write(&file, format!("// top\n{BODY}\n")).unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-qm", "x"]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    std::fs::write(&file, "// top\nfn f() {\n    edited();\n}\n").unwrap();
    assert_eq!(ask(None), Err(Unavailable::Changed));
    let found = ask(Some(head.clone())).unwrap();
    assert_eq!(found.origin, Origin::Git(head));
    assert!(!found.text.contains("AKIAABCD"), "git text is redacted too");

    std::fs::remove_file(&file).unwrap();
    assert_eq!(ask(None), Err(Unavailable::Missing));
}

#[test]
fn an_excluded_or_outside_path_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("in");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(inner.join(".env"), "x").unwrap();
    std::fs::write(dir.path().join("out.txt"), "x").unwrap();
    let config = RedactionConfig::default();
    let r = reader(&inner, &config, None);
    let hash = ContentHash::of(b"x").as_str().to_string();
    assert_eq!(r.file(".env", &hash), Err(Unavailable::Excluded));
    assert_eq!(r.file("../out.txt", &hash), Err(Unavailable::Missing));
    let absolute = dir.path().join("out.txt");
    assert_eq!(
        r.file(absolute.to_str().unwrap(), &hash),
        Err(Unavailable::Missing)
    );
}
