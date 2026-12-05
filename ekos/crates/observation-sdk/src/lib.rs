//! Observation SDK — contract between the compiler and connectors.
//!
//! Every connector (file system, git, SQL, Confluence …) implements the `Observer`
//! trait and returns an `ObservationPackage`. The package is a typed, content-
//! addressable collection of `ObservationArtifact`s that the compiler then turns
//! into KIR during the knowledge-recovery phase.

use std::collections::HashMap;
use std::path::PathBuf;

use async_trait::async_trait;
use ekos_artifact::ObservationArtifact;
use thiserror::Error;

/// RFC 0212 / 0256: an application dictionary (iDempiere's `AD_Table`, `AD_Process`), any engine.
pub mod app_dictionary;
pub mod conventions;
/// RFC 0211 / 0235: the artifact shape every live database observer emits.
pub mod live_catalog;
pub mod overlap;
pub mod probe;
pub mod profile;
pub mod signals;
pub mod usage;

/// Error returned by an observer during scanning.
#[derive(Debug, Error)]
pub enum ObserveError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("connector error: {0}")]
    Connector(String),
}

impl ObserveError {
    pub fn connector(msg: impl Into<String>) -> Self {
        Self::Connector(msg.into())
    }
}

/// Opaque configuration map passed to an observer from `ekos.toml`'s
/// `[connectors.<name>]` section.
#[derive(Debug, Clone, Default)]
pub struct ConnectorConfig(pub HashMap<String, serde_json::Value>);

impl ConnectorConfig {
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.0.get(key)?.as_str()
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.0.get(key)?.as_bool()
    }
}

/// Context provided to an observer when the compiler initiates a scan.
pub struct ScanContext {
    /// Root of the workspace being compiled.
    pub workspace_root: PathBuf,
    /// Connector-specific configuration from ekos.toml.
    pub config: ConnectorConfig,
    /// Path components to skip (`.git`, `target`, …).
    pub ignore_patterns: Vec<String>,
}

impl ScanContext {
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            config: ConnectorConfig::default(),
            ignore_patterns: vec![
                ".ekos".into(),
                ".git".into(),
                "target".into(),
                "node_modules".into(),
            ],
        }
    }

    pub fn with_config(mut self, config: ConnectorConfig) -> Self {
        self.config = config;
        self
    }

    pub fn with_ignore_patterns(mut self, patterns: Vec<String>) -> Self {
        self.ignore_patterns = patterns;
        self
    }

    /// Returns true if any path component matches an ignore pattern.
    pub fn is_ignored(&self, rel_path: &str) -> bool {
        for component in rel_path.split('/') {
            if self.ignore_patterns.iter().any(|p| component == p.as_str()) {
                return true;
            }
        }
        false
    }
}

/// Cheap pre-scan signature for a source tree (Phase 13 — Optimizer).
///
/// Hashes `(relative path, size, mtime)` for every non-ignored file under
/// `ctx.workspace_root` without reading file contents. Two scans of an unchanged
/// tree produce the same fingerprint; any add/remove/modify changes it. Used as a
/// pre-`Observer::scan` gate: unchanged fingerprint means the whole scan can be
/// skipped, not just deduped after the fact like content-addressed artifacts are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint(pub String);

/// A directory a tool generated from sources another observer reads (RFC 0262 D5). Content
/// observers skip it. ([`walk_observed`] does not: it feeds the build fingerprint, which must stay
/// byte-identical.)
///
/// - Talend Studio's `poms/` beside a `talend.project` holds the Java, contexts and keys it builds
///   from the job items: derived text, and `routines/system/keys.properties` holds the key that
///   decrypts every password in the project.
/// - Talend's `documentations/generated/` beside a `talend.project` holds the HTML and PDF pages
///   Studio renders from the same items. Read as documents, their tables became `Table` objects
///   that made a workspace without any schema look as if it had one (fixture E, devlog_346).
pub fn is_generated_tool_output(dir: &std::path::Path) -> bool {
    let name = dir.file_name().and_then(std::ffi::OsStr::to_str);
    let beside_project = |d: Option<&std::path::Path>| {
        d.is_some_and(|project| project.join("talend.project").is_file())
    };
    match name {
        Some("poms") => beside_project(dir.parent()),
        Some("generated") => {
            let docs = dir.parent();
            docs.and_then(std::path::Path::file_name)
                .and_then(std::ffi::OsStr::to_str)
                == Some("documentations")
                && beside_project(docs.and_then(std::path::Path::parent))
        }
        _ => false,
    }
}

/// Walk the source tree under `ctx.workspace_root` the way every connector does: `walkdir` with
/// `filter_entry` pruning any **directory whose name** matches an `ignore_patterns` entry (name
/// equality — not a glob, not a path prefix), plus a per-component `is_ignored` check on files.
///
/// `on_file(rel_path, metadata)` fires for each surviving file; `on_pruned_dir(dir_name)` fires
/// once per directory pruned by an ignore pattern. Both are `FnMut` so the caller accumulates.
/// This is the single source of "what would `ekos build` observe" — `source_fingerprint` and
/// `ekos config preview-scan` (RFC 0130) both go through it so they cannot drift.
pub fn walk_observed(
    ctx: &ScanContext,
    mut on_file: impl FnMut(&str, &std::fs::Metadata),
    mut on_pruned_dir: impl FnMut(&str),
) {
    for entry in walkdir::WalkDir::new(&ctx.workspace_root)
        .into_iter()
        .filter_entry(|e| {
            if e.file_type().is_dir()
                && let Some(name) = e.file_name().to_str()
                && ctx.ignore_patterns.iter().any(|p| name == p.as_str())
            {
                on_pruned_dir(name);
                return false;
            }
            true
        })
    {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel_path) = entry.path().strip_prefix(&ctx.workspace_root) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if ctx.is_ignored(&rel) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        on_file(&rel, &meta);
    }
}

/// One observed file's metadata, relative to `ctx.workspace_root` (RFC 0171).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileStamp {
    pub path: String,
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch; 0 when the platform has none.
    pub mtime_nanos: u128,
}

/// Every file `ekos build` would observe under `ctx.workspace_root`, with size and mtime, sorted
/// by path. Metadata only — no file is read (RFC 0171: no new raw-content entry point).
pub fn source_manifest(ctx: &ScanContext) -> Vec<FileStamp> {
    let mut entries: Vec<FileStamp> = Vec::new();
    walk_observed(
        ctx,
        |rel, meta| {
            let mtime_nanos = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            entries.push(FileStamp {
                path: rel.to_string(),
                size: meta.len(),
                mtime_nanos,
            });
        },
        |_| {},
    );
    entries.sort();
    entries
}

/// The `Fingerprint` of a manifest from [`source_manifest`] — the same hash
/// [`source_fingerprint`] has always produced, so existing `fingerprints.json` entries stay valid.
pub fn fingerprint_of(entries: &[FileStamp]) -> Fingerprint {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for e in entries {
        hasher.update(e.path.as_bytes());
        hasher.update(e.size.to_le_bytes());
        hasher.update(e.mtime_nanos.to_le_bytes());
    }
    Fingerprint(hex::encode(hasher.finalize()))
}

/// Compute a `Fingerprint` for the source tree rooted at `ctx.workspace_root`.
pub fn source_fingerprint(ctx: &ScanContext) -> Fingerprint {
    fingerprint_of(&source_manifest(ctx))
}

/// Metadata about a completed scan.
#[derive(Debug, Clone)]
pub struct PackageMeta {
    pub observer_name: String,
    pub scanned_at: chrono::DateTime<chrono::Utc>,
    pub file_count: usize,
    pub error_count: usize,
}

/// Collection of observation artifacts produced by one connector scan.
pub struct ObservationPackage {
    pub observer: String,
    pub target: String,
    pub artifacts: Vec<ObservationArtifact>,
    pub meta: PackageMeta,
}

impl ObservationPackage {
    pub fn new(observer: impl Into<String>, target: impl Into<String>) -> Self {
        let observer = observer.into();
        let target = target.into();
        let meta = PackageMeta {
            observer_name: observer.clone(),
            scanned_at: chrono::Utc::now(),
            file_count: 0,
            error_count: 0,
        };
        Self {
            observer,
            target,
            artifacts: Vec::new(),
            meta,
        }
    }

    pub fn push(&mut self, artifact: ObservationArtifact) {
        self.meta.file_count += 1;
        self.artifacts.push(artifact);
    }

    pub fn len(&self) -> usize {
        self.artifacts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.artifacts.is_empty()
    }
}

/// Core connector extension point.
///
/// # Contract
/// - `scan` must not modify the workspace.
/// - `scan` is safe to call multiple times; identical workspace state → identical artifact IDs.
#[async_trait]
pub trait Observer: Send + Sync {
    fn name(&self) -> &str;

    async fn scan(&self, ctx: &ScanContext) -> Result<ObservationPackage, ObserveError>;
}

// Keep old name as an alias so other stubs that use ObserverError still compile.
pub use ObserveError as ObserverError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_talend_generated_directories_beside_a_project_are_generated_output() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("P");
        for d in ["poms", "documentations/generated", "documentations/mine"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("other/documentations/generated")).unwrap();
        std::fs::write(p.join("talend.project"), "<x/>").unwrap();
        assert!(is_generated_tool_output(&p.join("poms")));
        assert!(is_generated_tool_output(
            &p.join("documentations/generated")
        ));
        assert!(!is_generated_tool_output(&p.join("documentations/mine")));
        assert!(!is_generated_tool_output(&p.join("documentations")));
        assert!(!is_generated_tool_output(
            &dir.path().join("other/documentations/generated")
        ));
    }

    /// RFC 0171 moved the walk into `source_manifest`; the hash must be byte-identical to the
    /// pre-0171 tuple-based one, or every workspace's `fingerprints.json` would miss once.
    #[test]
    fn fingerprint_is_unchanged_by_the_manifest_refactor() {
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/b.rs"), "fn b() {}").unwrap();
        std::fs::write(dir.path().join("a.sql"), "create table t (id int);").unwrap();
        let ctx = ScanContext::new(dir.path());

        let mut old: Vec<(String, u64, u128)> = Vec::new();
        walk_observed(
            &ctx,
            |rel, meta| {
                let m = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                old.push((rel.to_string(), meta.len(), m));
            },
            |_| {},
        );
        old.sort();
        let mut h = Sha256::new();
        for (p, size, m) in &old {
            h.update(p.as_bytes());
            h.update(size.to_le_bytes());
            h.update(m.to_le_bytes());
        }
        assert_eq!(source_fingerprint(&ctx).0, hex::encode(h.finalize()));

        let manifest = source_manifest(&ctx);
        let paths: Vec<&str> = manifest.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["a.sql", "src/b.rs"]);
    }

    #[test]
    fn is_ignored_catches_prefix_segments() {
        let ctx = ScanContext::new(".");
        assert!(ctx.is_ignored(".git/config"));
        assert!(ctx.is_ignored("target/debug/build/foo"));
        assert!(!ctx.is_ignored("src/main.rs"));
    }

    #[test]
    fn observation_package_counts() {
        let mut pkg = ObservationPackage::new("test", "/tmp");
        assert!(pkg.is_empty());
        pkg.push(ObservationArtifact::new("test", "a", serde_json::json!({})));
        assert_eq!(pkg.len(), 1);
        assert_eq!(pkg.meta.file_count, 1);
    }

    #[test]
    fn fingerprint_stable_across_repeated_scans() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
        let ctx = ScanContext::new(dir.path());
        let fp1 = source_fingerprint(&ctx);
        let fp2 = source_fingerprint(&ctx);
        assert_eq!(fp1, fp2);
    }

    #[test]
    fn fingerprint_changes_on_new_file() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
        let ctx = ScanContext::new(dir.path());
        let fp1 = source_fingerprint(&ctx);
        std::fs::write(dir.path().join("b.txt"), b"world").unwrap();
        let fp2 = source_fingerprint(&ctx);
        assert_ne!(fp1, fp2);
    }

    #[test]
    fn fingerprint_ignores_ignored_paths() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
        let ctx = ScanContext::new(dir.path());
        let fp1 = source_fingerprint(&ctx);
        std::fs::create_dir_all(dir.path().join("target")).unwrap();
        std::fs::write(dir.path().join("target").join("out.bin"), b"junk").unwrap();
        let fp2 = source_fingerprint(&ctx);
        assert_eq!(
            fp1, fp2,
            "changes under an ignored directory must not affect the fingerprint"
        );
    }
}
