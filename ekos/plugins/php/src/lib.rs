//! RFC 0324 — the PHP observer: one `ObservationArtifact` per `.php` file, its raw source captured
//! and nothing parsed here (`recovery::php_analyzer` reads it). Like every observer, the source goes
//! through RFC 0043's redaction at `ekos build` before it is stored.
//!
//! A `.php` file is PHP whatever it holds; HTML outside `<?php … ?>` is the parser's to skip.
//! Composer's `vendor/` is third-party code and skipped by name, as `node_modules` is for
//! JavaScript.

use async_trait::async_trait;
use ekos_artifact::ObservationArtifact;
use ekos_observation_sdk::{ObservationPackage, ObserveError, Observer, ScanContext};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

/// The observer's name, and the `source_kind` of its artifacts.
pub const OBSERVER: &str = "php";

/// Directories of third-party code, never observed.
const SKIPPED_DIRS: &[&str] = &["vendor"];

#[derive(Debug, Default)]
pub struct PhpObserver;

impl PhpObserver {
    pub fn new() -> Self {
        Self
    }
}

/// `path` relative to `root`, `/`-separated; a bare-file root gives the file's own name.
fn relative(root: &std::path::Path, path: &std::path::Path) -> Option<String> {
    match path.strip_prefix(root) {
        Ok(r) if r.as_os_str().is_empty() => path
            .file_name()
            .map(|n| n.to_string_lossy().replace('\\', "/")),
        Ok(r) => Some(r.to_string_lossy().replace('\\', "/")),
        Err(_) => None,
    }
}

#[async_trait]
impl Observer for PhpObserver {
    fn name(&self) -> &str {
        OBSERVER
    }

    async fn scan(&self, ctx: &ScanContext) -> Result<ObservationPackage, ObserveError> {
        let root = &ctx.workspace_root;
        let mut pkg = ObservationPackage::new(OBSERVER, root.display().to_string());
        let walker = WalkDir::new(root).into_iter().filter_entry(|e| {
            let name = e.file_name().to_str().unwrap_or_default();
            !(e.file_type().is_dir()
                && (ctx.ignore_patterns.iter().any(|p| name == p.as_str())
                    || SKIPPED_DIRS.contains(&name)))
        });
        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(err) => {
                    tracing::warn!("php observer: skipping unreadable entry: {err}");
                    pkg.meta.error_count += 1;
                    continue;
                }
            };
            let path = entry.path();
            let is_php = path
                .extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|e| e.eq_ignore_ascii_case("php"));
            if !entry.file_type().is_file() || !is_php {
                continue;
            }
            let Some(rel_path) = relative(root, path).filter(|r| !ctx.is_ignored(r)) else {
                continue;
            };
            // Bytes, not a string: a PHP file in a legacy encoding is still read, lossily.
            let source = match tokio::fs::read(path).await {
                Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                Err(err) => {
                    tracing::warn!("php observer: cannot read {}: {err}", path.display());
                    pkg.meta.error_count += 1;
                    continue;
                }
            };
            let data = serde_json::json!({
                "path": rel_path,
                "size_bytes": source.len(),
                "content_sha256": hex::encode(Sha256::digest(source.as_bytes())),
                "source": source,
            });
            pkg.push(
                ObservationArtifact::new(OBSERVER, &rel_path, data)
                    .with_producer("ekos-plugin-php"),
            );
        }
        Ok(pkg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_artifact_per_php_file_vendor_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::create_dir_all(p.join("core/class")).unwrap();
        std::fs::create_dir_all(p.join("vendor/x")).unwrap();
        std::fs::write(p.join("core/class/a.class.php"), "<?php class A {}").unwrap();
        std::fs::write(p.join("index.PHP"), "<?php echo 1;").unwrap();
        std::fs::write(p.join("vendor/x/b.php"), "<?php").unwrap();
        std::fs::write(p.join("readme.txt"), "x").unwrap();
        let pkg = PhpObserver::new().scan(&ScanContext::new(p)).await.unwrap();
        let mut targets: Vec<&str> = pkg
            .artifacts
            .iter()
            .map(|a| a.content.target.as_str())
            .collect();
        targets.sort();
        assert_eq!(targets, ["core/class/a.class.php", "index.PHP"]);
        assert_eq!(
            pkg.artifacts[0].content.data["source"]
                .as_str()
                .map(|s| s.starts_with("<?php")),
            Some(true)
        );
    }
}
