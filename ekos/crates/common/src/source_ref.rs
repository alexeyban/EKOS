//! RFC 0329 — source text by reference: the ledger keeps where a text is and its hash, and the
//! text is read again when someone asks for it.
//!
//! Text is returned only when its hash is the recorded one, so an answer never shows today's code
//! as the code the ledger describes. A span that only moved is found where it now is; a span that
//! was edited is looked up in git at the commit the ledger was compiled from. The whole file is
//! redacted before a span is cut from it (RFC 0043), as `ekos recover` did when it recorded the
//! hash, and an excluded path is never opened.

use std::path::{Path, PathBuf};

use crate::ContentHash;
use crate::redaction::{RedactionConfig, is_excluded_path, redact};

/// The object property that holds the hash of a symbol's whole span, redacted.
pub const SPAN_HASH: &str = "source_sha256";
/// The object property that holds the hash of a file's bytes as observed.
pub const FILE_HASH: &str = "content_sha256";

/// At most this many places are hashed when looking for a span that moved.
const MAX_CANDIDATES: usize = 64;

/// The hash recorded for a span's text.
pub fn text_hash(text: &str) -> String {
    ContentHash::of_str(text).as_str().to_string()
}

/// The text of a 1-indexed, inclusive line range.
pub fn lines_of(source: &str, start: u64, end: u64) -> String {
    let take = (end.saturating_sub(start) + 1) as usize;
    source
        .lines()
        .skip(start.saturating_sub(1) as usize)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where a text was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The file as it is now, at the recorded lines.
    File,
    /// The file as it is now, but the span has moved to another line.
    Moved,
    /// Git, at this commit: the file has changed since.
    Git(String),
}

/// A text that is what the ledger refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub text: String,
    /// The line the text starts at, in the version it was read from.
    pub start_line: u64,
    pub origin: Origin,
}

/// Why there is no text. Never an empty answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unavailable {
    #[error("the security rules exclude this file, so it is not read")]
    Excluded,
    #[error("the source is not reachable from here: no such file under the project's sources")]
    Missing,
    #[error(
        "the source has changed since the ledger was compiled, and git has no matching version"
    )]
    Changed,
}

/// Reads texts the ledger refers to.
pub struct SourceReader<'a> {
    /// The directories evidence paths are relative to. A path may exist under several; the hash
    /// says which one is meant.
    pub bases: Vec<PathBuf>,
    pub redaction: &'a RedactionConfig,
    /// The commit the ledger was compiled from, when known.
    pub git_head: Option<String>,
}

impl SourceReader<'_> {
    /// The span `start..=end` of `path` whose redacted text hashes to `hash`. `first_line` is the
    /// span's first line, which is how a moved span is recognised.
    pub fn span(
        &self,
        path: &str,
        (start, end): (u64, u64),
        hash: &str,
        first_line: &str,
    ) -> Result<Found, Unavailable> {
        self.find(path, |raw, origin| {
            let source = redact(&String::from_utf8_lossy(raw), self.redaction);
            let text = lines_of(&source, start, end);
            if text_hash(&text) == hash {
                return Some(Found {
                    text,
                    start_line: start,
                    origin,
                });
            }
            if origin != Origin::File {
                return None;
            }
            let length = end.saturating_sub(start);
            source
                .lines()
                .enumerate()
                .filter(|(_, line)| *line == first_line)
                .take(MAX_CANDIDATES)
                .find_map(|(i, _)| {
                    let at = i as u64 + 1;
                    let text = lines_of(&source, at, at + length);
                    (text_hash(&text) == hash).then_some(Found {
                        text,
                        start_line: at,
                        origin: Origin::Moved,
                    })
                })
        })
    }

    /// The whole of `path`, redacted, when its bytes hash to `hash`.
    pub fn file(&self, path: &str, hash: &str) -> Result<Found, Unavailable> {
        self.find(path, |raw, origin| {
            (ContentHash::of(raw).as_str() == hash).then(|| Found {
                text: redact(&String::from_utf8_lossy(raw), self.redaction),
                start_line: 1,
                origin,
            })
        })
    }

    fn find(
        &self,
        path: &str,
        accept: impl Fn(&[u8], Origin) -> Option<Found>,
    ) -> Result<Found, Unavailable> {
        if is_excluded_path(path, self.redaction) {
            return Err(Unavailable::Excluded);
        }
        let inside = Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside {
            return Err(Unavailable::Missing);
        }
        let mut seen = false;
        for base in &self.bases {
            // A base may be one file (`[observe] paths = ["README.md"]`), named by its own name.
            let file = match base.file_name() {
                Some(name) if base.is_file() && name == path => base.clone(),
                _ => base.join(path),
            };
            if let Ok(raw) = std::fs::read(&file) {
                seen = true;
                if let Some(found) = accept(&raw, Origin::File) {
                    return Ok(found);
                }
            }
        }
        if let Some(commit) = &self.git_head {
            for base in &self.bases {
                if let Some(raw) = git_show(base, commit, path) {
                    seen = true;
                    if let Some(found) = accept(&raw, Origin::Git(commit.clone())) {
                        return Ok(found);
                    }
                }
            }
        }
        Err(if seen {
            Unavailable::Changed
        } else {
            Unavailable::Missing
        })
    }
}

/// `path` (relative to `base`) as it was at `commit`.
fn git_show(base: &Path, commit: &str, path: &str) -> Option<Vec<u8>> {
    if commit.is_empty() || !commit.as_bytes().iter().all(u8::is_ascii_hexdigit) || !base.is_dir() {
        return None;
    }
    let out = std::process::Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["cat-file", "blob", &format!("{commit}:./{path}")])
        .current_dir(base)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

#[cfg(test)]
mod tests {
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
}
