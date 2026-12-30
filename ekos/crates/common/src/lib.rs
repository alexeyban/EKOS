pub mod compress;
pub mod pii;
pub mod project;
pub mod redaction;
pub mod run_log;
pub mod source_ref;
pub mod tickets;

use sha2::{Digest, Sha256};

/// RFC 0135 Part A — version of EKOS's own observe-and-redact logic.
///
/// `ekos build` skips re-scanning an observe path whose source files are byte-for-byte unchanged
/// (`fingerprints.json`). That fingerprint is `(path, size, mtime)` only — it says nothing about
/// whether *EKOS's own code* that processes the bytes has changed. Before this constant existed, a
/// fix to [`redaction`] or an analyzer had no effect on an unchanged file until a manual full
/// `.ekos` wipe (see `devlog_100` / `devlog_112`).
///
/// This number is mixed into `build`'s fingerprint **cache key** (never the fingerprint value,
/// never any user-facing output). Bumping it invalidates every path's cache once, forcing a
/// single real re-scan; the re-scan re-derives artifact ids from post-redaction content
/// (RFC 0072), so genuinely-changed artifacts get persisted.
///
/// ## Bump it whenever any of these change in a way that alters observed/stored content:
/// - `ekos_common::redaction` (patterns, exclusions, the redact algorithm)
/// - any `Observer::scan` body, or `observation_sdk::walk_observed`
/// - the inline `File`-object construction in `crates/cli/src/commands/build.rs`
///
/// Per-workspace `[security]` config changes are handled automatically (the redaction config is
/// hashed into the same key) — this constant is only for changes to the code itself.
///
/// ## Changelog
/// - **v1** (RFC 0135, 2026-09-04): introduced.
/// - **v2** (RFC 0144, 2026-09-15): `ekos-plugin-localdocs` splits Markdown per heading and
///   records heading path + line range on each section.
/// - **v3** (RFC 0148 follow-up, 2026-09-18): `ekos-binary`'s .NET reader names every call
///   site's owner and target assembly in the declaration's own format, and the I/O classifier no
///   longer claims in-memory `System.Data` / `System.IO.Path` calls.
/// - **v4** (RFC 0200, 2026-10-18): redaction drops Kettle `Encrypted <hex>` passwords and the
///   text of XML password elements, which `.ktr`/`.kjb` artifacts used to carry.
/// - **v5** (RFC 0221, 2026-10-24): `ekos-plugin-localdocs` lifts Markdown front matter out of the
///   text into a `front_matter` field.
/// - **v6** (RFC 0253, 2026-11-10): `ekos-plugin-localdocs` reads images (OCR, per-block
///   `ocr_confidence`), XLSX/CSV sheets and PPTX slides, and redacts e-mail addresses and payment
///   card numbers from text recognised in images.
/// - **v7** (RFC 0262, 2026-11-20): redaction drops Talend's `enc:system.encryption.key.v1:…`
///   values, plain-text password parameters and `password="…"` attributes; the `talend` observer
///   captures Talend projects.
/// - **v8** (RFC 0264 Phase 2, 2026-11-21): the `talend` observer captures joblet items
///   (`joblets/**`), which it used to count without their text.
/// - **v9** (RFC 0262 D5, 2026-11-21): the `java` observer skips `poms/` beside a `talend.project`
///   (code Talend Studio generated from the job items); the `talend` observer reads items-export
///   `.zip` archives in place (`<archive>!/<member>`); redaction reads JSON held in an XML
///   attribute and replaces secret `storedValue`s (Talend component-framework `PROPERTIES`), which
///   earlier versions stored in plain text.
/// - **v10** (RFC 0262, 2026-11-21): the `file` observer also skips Talend's generated `poms/`, and
///   redaction covers the escaped `enc\:routine.…\:` form in generated context files and the
///   project's encryption key (`routine.encryption.key.v1=…`), both stored by earlier versions.
/// - **v11** (RFC 0262, 2026-11-21): the `localdocs` observer skips Talend's generated
///   `documentations/generated/` (pages Studio renders from the job items).
/// - **v12** (RFC 0324, 2026-12-18): the `php` observer captures every `.php` file. A workspace built
///   before it kept its cached build, so its PHP code was never observed (found on Dolibarr).
/// - **v13** (RFC 0329, 2026-12-30): `File` objects carry `content_sha256`, the reference
///   `ekos_source` reads a file by.
/// - **v14** (RFC 0329, 2026-12-30): redaction catches a quoted secret behind a type
///   (`API_KEY: &str = "…"`), stored as written by earlier versions, and leaves a declaration's type
///   alone, which made whole files unparsable.
pub const PIPELINE_LOGIC_VERSION: u32 = 14;

/// SHA-256 content hash used to address artifacts and ledger entries.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ContentHash(pub String);

impl ContentHash {
    pub fn of(bytes: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        Self(hex::encode(hasher.finalize()))
    }

    pub fn of_str(s: &str) -> Self {
        Self::of(s.as_bytes())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ContentHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_content_same_hash() {
        let h1 = ContentHash::of(b"hello");
        let h2 = ContentHash::of(b"hello");
        assert_eq!(h1, h2);
    }

    #[test]
    fn different_content_different_hash() {
        let h1 = ContentHash::of(b"hello");
        let h2 = ContentHash::of(b"world");
        assert_ne!(h1, h2);
    }
}
