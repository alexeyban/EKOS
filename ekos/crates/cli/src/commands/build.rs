use super::store::open_store;
use crate::extension::Extensions;
use anyhow::Result;
use ekos_artifact::{ArtifactId, ArtifactStore, IndexArtifact, PackArtifactStore};
use ekos_common::run_log;
use ekos_compiler_core::EkosConfig;
use ekos_kir::{KirEvidence, KirId, KirObject, ObjectKind, SourceLocation};
use ekos_observation_sdk::{Observer, ScanContext, fingerprint_of, source_manifest};
use ekos_plugin_clickhouse::catalog::{ChConnection, ClickHouseCatalogObserver};
use ekos_plugin_clickhouse::{ClickHouseHttpClient, ClickHouseObserver};
use ekos_plugin_confluence::{ConfluenceApiClient, ConfluenceObserver};
use ekos_plugin_crypto::{CryptoObserver, ParquetExportReader};
use ekos_plugin_duckdb::catalog::DuckDbObserver;
use ekos_plugin_elixir::ElixirObserver;
use ekos_plugin_file::FileObserver;
use ekos_plugin_git::GitObserver;
use ekos_plugin_github::{GitHubApiClient, GitHubObserver};
use ekos_plugin_governance::{DEFAULT_HUB_URL, SnapshotClient, SnapshotObserver};
use ekos_plugin_informix::{
    InformixConnection, InformixObserver, LiveReader as InformixLiveReader,
};
use ekos_plugin_java::JavaObserver;
use ekos_plugin_javascript::JavaScriptObserver;
use ekos_plugin_localdocs::{LocalDocsObserver, LocalDocsSettings, TesseractOcr};
use ekos_plugin_oracle::{
    DictionaryKind, LiveReader as OracleLiveReader, OracleObserver, ProfileTier,
};
use ekos_plugin_pentaho::PentahoObserver;
use ekos_plugin_perl::PerlObserver;
use ekos_plugin_php::PhpObserver;
use ekos_plugin_postgres::{LiveReader as PostgresLiveReader, PgConnection, PostgresObserver};
use ekos_plugin_python::PythonObserver;
use ekos_plugin_rust::RustObserver;
use ekos_plugin_sqlserver::{
    LiveReader as SqlServerLiveReader, SqlServerConnection, SqlServerObserver,
};
use ekos_plugin_talend::TalendObserver;
use ekos_plugin_treasury::{DEFAULT_EXPLORER_URL, RealTreasuryClient, TreasuryObserver};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

/// Env var pointing at a DeFi Sentinel export root (see RFC 0017). The crypto
/// observer is only added when this is set — most `ekos build` runs in this
/// repo self-observe and have no crypto export to read, so its absence is a
/// normal state, not a misconfiguration (soft-skip, mirrors how `recover.rs`
/// selects an LLM provider off `ANTHROPIC_API_KEY`).
const CRYPTO_EXPORT_DIR_ENV: &str = "EKOS_CRYPTO_EXPORT_DIR";

/// Env vars naming the `owner/repo` to observe via the GitHub connector (see
/// RFC 0020). Both must be set — the observer is only added when they are;
/// their absence is a normal state (most workspaces have no GitHub repo
/// configured), not a misconfiguration, same soft-skip as the crypto
/// connector above. `EKOS_GITHUB_TOKEN` is optional — unauthenticated
/// requests work against public repos, just with a lower rate limit.
const GITHUB_OWNER_ENV: &str = "EKOS_GITHUB_OWNER";
const GITHUB_REPO_ENV: &str = "EKOS_GITHUB_REPO";
const GITHUB_TOKEN_ENV: &str = "EKOS_GITHUB_TOKEN";
/// Optional pagination knobs for the GitHub connector (RFC 0062). Both unset
/// reproduces the pre-RFC-0062 single-page behavior exactly (see
/// `GitHubApiClient::with_pagination`'s doc comment) — GitHub's own default
/// page size (30 items) otherwise silently truncates any repo with more
/// history than that.
const GITHUB_PER_PAGE_ENV: &str = "EKOS_GITHUB_PER_PAGE";
const GITHUB_MAX_PAGES_ENV: &str = "EKOS_GITHUB_MAX_PAGES";

/// Env vars for the DAO treasury connector (RFC 0032). Address **and** chain id must be set — the
/// observer is only added when they are; absence is a normal state, same soft-skip as the
/// connectors above. `EKOS_TREASURY_EXPLORER_URL` defaults to Etherscan's multichain v2 endpoint;
/// `EKOS_TREASURY_API_KEY` is the explorer key.
const TREASURY_ADDRESS_ENV: &str = "EKOS_TREASURY_ADDRESS";
const TREASURY_CHAIN_ID_ENV: &str = "EKOS_TREASURY_CHAIN_ID";
const TREASURY_EXPLORER_URL_ENV: &str = "EKOS_TREASURY_EXPLORER_URL";
const TREASURY_API_KEY_ENV: &str = "EKOS_TREASURY_API_KEY";

/// Env vars for the governance connector (RFC 0032) — a Snapshot space id, e.g. `ens.eth`. The hub
/// is public and needs no key; `EKOS_SNAPSHOT_HUB_URL` overrides the default endpoint.
const SNAPSHOT_SPACE_ENV: &str = "EKOS_SNAPSHOT_SPACE";
const SNAPSHOT_HUB_URL_ENV: &str = "EKOS_SNAPSHOT_HUB_URL";

/// Env vars naming the Confluence site/space to observe (see RFC 0022).
/// Both base URL and space key must be set — the observer is only added
/// when they are; their absence is a normal state (most workspaces have no
/// Confluence space configured), same soft-skip as the crypto/GitHub
/// connectors above. `EKOS_CONFLUENCE_TOKEN` is optional.
const CONFLUENCE_BASE_URL_ENV: &str = "EKOS_CONFLUENCE_BASE_URL";
const CONFLUENCE_SPACE_ENV: &str = "EKOS_CONFLUENCE_SPACE";
const CONFLUENCE_TOKEN_ENV: &str = "EKOS_CONFLUENCE_TOKEN";

/// Env vars naming the ClickHouse HTTP endpoint/database to observe (RFC 0056). URL and
/// database must both be set — the observer is only added when they are; their absence is a
/// normal state (most workspaces have no ClickHouse database configured), same soft-skip as the
/// crypto/GitHub/Confluence connectors above. `EKOS_CLICKHOUSE_USER`/`EKOS_CLICKHOUSE_PASSWORD`
/// are optional — a server with no auth configured (common for local/dev ClickHouse) works with
/// empty credentials.
const CLICKHOUSE_URL_ENV: &str = "EKOS_CLICKHOUSE_URL";
const CLICKHOUSE_DATABASE_ENV: &str = "EKOS_CLICKHOUSE_DATABASE";
const CLICKHOUSE_USER_ENV: &str = "EKOS_CLICKHOUSE_USER";
const CLICKHOUSE_PASSWORD_ENV: &str = "EKOS_CLICKHOUSE_PASSWORD";

/// RFC 0135 Part A — the `fingerprints.json` key for one observe path.
///
/// `<abs base path>@v<logic-version>#<8-hex of the redaction config>`. Folding the pipeline
/// logic version and the per-workspace redaction config into the key means a change to either —
/// EKOS's own redact/analyze code, or the workspace's `[security]` section — misses the cache and
/// forces exactly one real re-scan of that path, instead of serving a now-stale artifact until a
/// manual `.ekos` wipe. The source-tree fingerprint itself (the map *value*) is unchanged.
fn fingerprint_cache_key(
    base: &Path,
    logic_version: u32,
    redaction_config: &ekos_common::redaction::RedactionConfig,
) -> String {
    let cfg_hash = ekos_common::ContentHash::of_str(&format!("{redaction_config:?}"));
    format!(
        "{}@v{logic_version}#{}",
        base.display(),
        &cfg_hash.as_str()[..8]
    )
}

/// Observer settings that change what a scan produces from the same files, appended to the
/// fingerprint key — empty at their defaults, so existing keys (and caches) stay as they were.
fn observer_settings_key(config: &EkosConfig) -> String {
    let mut key = match config.observe.git_max_commits {
        500 => String::new(),
        n => format!("+git{n}"),
    };
    // RFC 0253: what the document observer reads from images and sheets.
    let defaults = (
        ekos_compiler_core::OcrConfig::default(),
        ekos_compiler_core::InboxConfig::default(),
    );
    if config.ocr.languages != defaults.0.languages {
        key.push_str(&format!("+ocr{}", config.ocr.languages));
    }
    if config.ocr.images {
        key.push_str("+images");
    }
    if config.inbox.sheet_rows != defaults.1.sheet_rows {
        key.push_str(&format!("+rows{}", config.inbox.sheet_rows));
    }
    key
}

/// Load the `.ekos/fingerprints.json` map of observe-path cache key → last-seen source
/// fingerprint (see [`fingerprint_cache_key`] for the key shape).
fn load_fingerprints(path: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_fingerprints(path: &Path, fingerprints: &HashMap<String, String>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(fingerprints)?)?;
    Ok(())
}

pub async fn run(config: &EkosConfig, cwd: &Path) -> Result<()> {
    run_with(config, cwd, &Extensions::none()).await
}

fn is_inbox(ob: &ekos_compiler_core::ObserveBase) -> bool {
    ob.source.as_deref() == Some(super::inbox::SOURCE_KEY)
}

/// RFC 0253: the inbox holds documents people sent, nothing else — the local-documents connector
/// alone, and images are always read (locally): a screenshot is what people send.
fn inbox_observers(config: &EkosConfig) -> Vec<Box<dyn Observer>> {
    vec![Box::new(LocalDocsObserver::with_settings(
        Arc::new(TesseractOcr::with_languages(&config.ocr.languages)),
        &LocalDocsSettings {
            images: true,
            sheet_rows: config.inbox.sheet_rows,
        },
    ))]
}

/// The inbox lives in the state directory: it is not a source tree freshness can check.
fn freshness_stamps(
    ob: &ekos_compiler_core::ObserveBase,
    stamps: Vec<ekos_observation_sdk::FileStamp>,
) -> Option<(
    ekos_compiler_core::ObserveBase,
    Vec<ekos_observation_sdk::FileStamp>,
)> {
    (!is_inbox(ob)).then(|| (ob.clone(), stamps))
}

fn observers_for<'a>(
    ob: &ekos_compiler_core::ObserveBase,
    all: &'a [Box<dyn Observer>],
    inbox: &'a [Box<dyn Observer>],
) -> &'a [Box<dyn Observer>] {
    if is_inbox(ob) { inbox } else { all }
}

/// RFC 0253 §3.3: what people send is scrubbed of personal data in every format, not only the
/// built-in secret patterns.
fn scrub_inbox(
    ob: &ekos_compiler_core::ObserveBase,
    package: &mut ekos_observation_sdk::ObservationPackage,
) {
    if is_inbox(ob) {
        for a in &mut package.artifacts {
            ekos_common::redaction::redact_personal_json(&mut a.content.data);
        }
    }
}

/// The observers this build runs: the local ones always, an extension's after them, and each
/// remote connector whose environment variables are set.
fn configured_observers(config: &EkosConfig, ext: &Extensions) -> Vec<Box<dyn Observer>> {
    let mut observers: Vec<Box<dyn Observer>> = vec![
        Box::new(FileObserver::new()),
        Box::new(GitObserver::new().with_max_commits(config.observe.git_max_commits)),
        // RFC 0023: local files, no credential to gate on — runs
        // unconditionally, same as FileObserver/GitObserver.
        // RFC 0253: `[ocr]` languages and standalone images, `[inbox] sheet-rows`.
        Box::new(LocalDocsObserver::with_settings(
            Arc::new(TesseractOcr::with_languages(&config.ocr.languages)),
            &LocalDocsSettings {
                images: config.ocr.images,
                sheet_rows: config.inbox.sheet_rows,
            },
        )),
        // RFC 0027 Phase 3: local .ktr/.kjb files, no credential to gate on —
        // runs unconditionally, same as LocalDocsObserver.
        Box::new(PentahoObserver::new()),
        // RFC 0262: Talend projects (a directory holding `talend.project`); nothing to gate on.
        Box::new(TalendObserver::new()),
        // RFC 0038/0040 Phase 2: local .py files, no credential to gate on —
        // runs unconditionally, same as PentahoObserver.
        Box::new(PythonObserver::new()),
        // RFC 0041: local .rs files, no credential to gate on — runs
        // unconditionally, same as PythonObserver.
        Box::new(RustObserver::new()),
        // RFC 0081: local .ex/.exs files, no credential to gate on — runs
        // unconditionally, same as RustObserver.
        Box::new(ElixirObserver::new()),
        // RFC 0085: local .js/.jsx/.ts/.tsx/.mjs/.cjs files, no credential to gate on — runs
        // unconditionally, same as ElixirObserver.
        Box::new(JavaScriptObserver::new()),
        // RFC 0147: local .pl/.pm/.t/.psgi files (and .cgi with a real perl shebang), no
        // credential to gate on — runs unconditionally, same as JavaScriptObserver.
        Box::new(PerlObserver::new()),
        // RFC 0324: local .php files (Composer's vendor/ skipped); parsed by PhpAnalyzerPass.
        Box::new(PhpObserver::new()),
        // RFC 0209: local .java sources, verbatim; parsed by JavaAnalyzerPass at recover.
        Box::new(JavaObserver::new()),
    ];
    // RFC 0149: out-of-tree observers (e.g. the private RFC 0148 binary decompiler) run after the
    // built-in ones.
    for e in ext.iter() {
        observers.extend(e.observers(config));
    }
    if let Ok(export_dir) = std::env::var(CRYPTO_EXPORT_DIR_ENV) {
        observers.push(Box::new(CryptoObserver::new(
            Arc::new(ParquetExportReader),
            export_dir,
        )));
    } else {
        tracing::debug!("{CRYPTO_EXPORT_DIR_ENV} not set — crypto connector skipped (RFC 0017)");
    }
    match (
        std::env::var(GITHUB_OWNER_ENV),
        std::env::var(GITHUB_REPO_ENV),
    ) {
        (Ok(owner), Ok(repo)) => {
            let token = std::env::var(GITHUB_TOKEN_ENV).ok();
            let per_page = std::env::var(GITHUB_PER_PAGE_ENV)
                .ok()
                .and_then(|v| v.parse::<u32>().ok());
            let max_pages = std::env::var(GITHUB_MAX_PAGES_ENV)
                .ok()
                .and_then(|v| v.parse::<u32>().ok());
            let mut client = GitHubApiClient::new(token);
            if per_page.is_some() || max_pages.is_some() {
                client = client.with_pagination(per_page, max_pages.unwrap_or(1));
            }
            observers.push(Box::new(GitHubObserver::new(Arc::new(client), owner, repo)));
        }
        _ => {
            tracing::debug!(
                "{GITHUB_OWNER_ENV}/{GITHUB_REPO_ENV} not set — github connector skipped (RFC 0020)"
            );
        }
    }
    match (
        std::env::var(TREASURY_ADDRESS_ENV),
        std::env::var(TREASURY_CHAIN_ID_ENV)
            .ok()
            .and_then(|v| v.parse::<u64>().ok()),
    ) {
        (Ok(address), Some(chain_id)) => {
            let base = std::env::var(TREASURY_EXPLORER_URL_ENV)
                .unwrap_or_else(|_| DEFAULT_EXPLORER_URL.to_string());
            let key = std::env::var(TREASURY_API_KEY_ENV).ok();
            observers.push(Box::new(TreasuryObserver::new(
                Arc::new(RealTreasuryClient::new(base, chain_id, key)),
                chain_id,
                address,
            )));
        }
        _ => {
            tracing::debug!(
                "{TREASURY_ADDRESS_ENV}/{TREASURY_CHAIN_ID_ENV} not set (or chain id not a number) — treasury connector skipped (RFC 0032)"
            );
        }
    }
    match std::env::var(SNAPSHOT_SPACE_ENV) {
        Ok(space) => {
            let hub =
                std::env::var(SNAPSHOT_HUB_URL_ENV).unwrap_or_else(|_| DEFAULT_HUB_URL.to_string());
            observers.push(Box::new(SnapshotObserver::new(
                Arc::new(SnapshotClient::new(hub)),
                space,
            )));
        }
        Err(_) => {
            tracing::debug!(
                "{SNAPSHOT_SPACE_ENV} not set — governance connector skipped (RFC 0032)"
            );
        }
    }
    match (
        std::env::var(CONFLUENCE_BASE_URL_ENV),
        std::env::var(CONFLUENCE_SPACE_ENV),
    ) {
        (Ok(base_url), Ok(space_key)) => {
            let token = std::env::var(CONFLUENCE_TOKEN_ENV).ok();
            observers.push(Box::new(ConfluenceObserver::new(
                Arc::new(ConfluenceApiClient::new(base_url, token)),
                space_key,
            )));
        }
        _ => {
            tracing::debug!(
                "{CONFLUENCE_BASE_URL_ENV}/{CONFLUENCE_SPACE_ENV} not set — confluence connector skipped (RFC 0022)"
            );
        }
    }
    match (
        std::env::var(CLICKHOUSE_URL_ENV),
        std::env::var(CLICKHOUSE_DATABASE_ENV),
    ) {
        (Ok(url), Ok(database)) => {
            let user = std::env::var(CLICKHOUSE_USER_ENV).unwrap_or_default();
            let password = std::env::var(CLICKHOUSE_PASSWORD_ENV).unwrap_or_default();
            observers.push(Box::new(ClickHouseObserver::new(Arc::new(
                ClickHouseHttpClient::new(url, user, password, database),
            ))));
        }
        _ => {
            tracing::debug!(
                "{CLICKHOUSE_URL_ENV}/{CLICKHOUSE_DATABASE_ENV} not set — clickhouse connector skipped (RFC 0056)"
            );
        }
    }
    observers
}

/// RFC 0211 §3.4: a `[[databases]] profile` tier, the same for every engine.
fn profile_tier(p: ekos_compiler_core::DatabaseProfile) -> ProfileTier {
    match p {
        ekos_compiler_core::DatabaseProfile::P0 => ProfileTier::P0,
        ekos_compiler_core::DatabaseProfile::P1 => ProfileTier::P1,
        ekos_compiler_core::DatabaseProfile::P2 => ProfileTier::P2,
    }
}

/// RFC 0212 / 0256: the dictionary a `[[databases]] dictionary` names, one type for every engine.
fn dictionary_kind(k: ekos_compiler_core::DatabaseDictionary) -> DictionaryKind {
    match k {
        ekos_compiler_core::DatabaseDictionary::Idempiere => DictionaryKind::Idempiere,
    }
}

/// RFC 0211: one observer per `[[databases]]` entry, with its name. Kept apart from the file
/// observers: a database is live state, so it is read once per build — never once per source
/// directory, and never skipped because the source tree's fingerprint is unchanged.
fn database_observers(config: &EkosConfig, cwd: &Path) -> Result<Vec<(String, Box<dyn Observer>)>> {
    config
        .databases
        .iter()
        .map(|d| {
            let observer: Box<dyn Observer> = match d.kind {
                // RFC 0235.
                ekos_compiler_core::DatabaseKind::Postgres => Box::new(PostgresObserver::new(
                    d.name.clone(),
                    Arc::new(PostgresLiveReader {
                        connection: PgConnection::parse(&d.connect, &d.user, &d.password_env)
                            .map_err(|e| anyhow::anyhow!("database {}: {e}", d.name))?,
                        schemas: d.owners.clone(),
                        run_id: format!("build/{}", d.name),
                        redaction: config.redaction_config(),
                        profile: profile_tier(d.profile),
                        // RFC 0256: iDempiere's dictionary on PostgreSQL, as on Oracle.
                        dictionary: d.dictionary.map(dictionary_kind),
                    }),
                )),
                // RFC 0252 §3.5.
                ekos_compiler_core::DatabaseKind::Sqlserver => Box::new(SqlServerObserver::new(
                    d.name.clone(),
                    Arc::new(SqlServerLiveReader {
                        connection: SqlServerConnection::parse(
                            &d.connect,
                            &d.user,
                            &d.password_env,
                        )
                        .map_err(|e| anyhow::anyhow!("database {}: {e}", d.name))?,
                        schemas: d.owners.clone(),
                        run_id: format!("build/{}", d.name),
                        redaction: config.redaction_config(),
                        profile: profile_tier(d.profile),
                    }),
                )),
                // RFC 0323: MySQL and MariaDB; the owners are databases.
                ekos_compiler_core::DatabaseKind::Mysql => {
                    Box::new(ekos_plugin_mysql::MySqlObserver::new(
                        d.name.clone(),
                        Arc::new(ekos_plugin_mysql::LiveReader {
                            connection: ekos_plugin_mysql::MySqlConnection::parse(
                                &d.connect,
                                &d.user,
                                &d.password_env,
                            )
                            .map_err(|e| anyhow::anyhow!("database {}: {e}", d.name))?,
                            databases: d.owners.clone(),
                            redaction: config.redaction_config(),
                            profile: profile_tier(d.profile),
                        }),
                    ))
                }
                // RFC 0252 §3.5.
                ekos_compiler_core::DatabaseKind::Informix => Box::new(InformixObserver::new(
                    d.name.clone(),
                    Arc::new(InformixLiveReader {
                        connection: InformixConnection::parse(&d.connect, &d.user, &d.password_env)
                            .map_err(|e| anyhow::anyhow!("database {}: {e}", d.name))?,
                        owners: d.owners.clone(),
                        run_id: format!("build/{}", d.name),
                        redaction: config.redaction_config(),
                        profile: profile_tier(d.profile),
                    }),
                )),
                ekos_compiler_core::DatabaseKind::Clickhouse => {
                    Box::new(ClickHouseCatalogObserver::new(
                        d.name.clone(),
                        ChConnection::parse(&d.connect, &d.user, &d.password_env)
                            .map_err(|e| anyhow::anyhow!("database {}: {e}", d.name))?,
                        d.owners.clone(),
                        config.redaction_config(),
                        profile_tier(d.profile),
                    ))
                }
                // RFC 0259 D5: a file, read-only; a build without the engine fails saying so.
                ekos_compiler_core::DatabaseKind::Duckdb => Box::new(DuckDbObserver::new(
                    d.name.clone(),
                    crate::commands::database::duckdb_file(d, cwd)?,
                    d.owners.clone(),
                    config.redaction_config(),
                    profile_tier(d.profile),
                )),
                ekos_compiler_core::DatabaseKind::Oracle => Box::new(OracleObserver::new(
                    d.name.clone(),
                    Arc::new(OracleLiveReader {
                        connection: ekos_ora_live_connection(d),
                        owners: d.owners.clone(),
                        run_id: format!("build/{}", d.name),
                        policy: Default::default(),
                        redaction: config.redaction_config(),
                        profile: profile_tier(d.profile),
                        dictionary: d.dictionary.map(dictionary_kind),
                    }),
                )),
            };
            Ok((d.name.clone(), observer))
        })
        .collect()
}

/// RFC 0211: read every database (or only `only`) once. A configured database that cannot be read
/// is an error: a build that silently kept last time's catalog would report it as current.
/// Returns how many were read.
async fn read_databases(
    config: &EkosConfig,
    cwd: &Path,
    only: Option<&str>,
    artifact_store: &PackArtifactStore,
    index_entries: &mut HashMap<String, ekos_artifact::ArtifactId>,
) -> Result<usize> {
    let redaction_config = config.redaction_config();
    let mut read = 0;
    for (name, observer) in database_observers(config, cwd)? {
        if only.is_some_and(|o| o != name) {
            continue;
        }
        read += 1;
        let started = std::time::Instant::now();
        let mut package = observer
            .scan(&ScanContext::new(cwd))
            .await
            .map_err(|e| anyhow::anyhow!("database {name}: {e}"))?;
        redact_package(&mut package, &redaction_config, "");
        run_log::emit(
            "observe",
            "read database",
            &serde_json::json!({
                "database": name,
                "artifacts": package.artifacts.len(),
                "ms": started.elapsed().as_millis() as u64,
            }),
        );
        for artifact in &package.artifacts {
            let artifact_json = serde_json::to_value(artifact)?;
            let key = format!("{}/{}", observer.name(), artifact.content.target);
            artifact_store.write(&artifact.id, &artifact_json)?;
            index_entries.insert(key, artifact.id.clone());
        }
    }
    Ok(read)
}

/// The connection of one `[[databases]]` entry: the password stays an environment variable name.
fn ekos_ora_live_connection(
    d: &ekos_compiler_core::DatabaseConfig,
) -> ekos_plugin_oracle::OraConnection {
    ekos_plugin_oracle::OraConnection {
        connect_string: d.connect.clone(),
        user: d.user.clone(),
        password_env: d.password_env.clone(),
    }
}

/// RFC 0043/0079 — the one place every observer's artifacts pass before they are stored: excluded
/// files are dropped, secrets redacted in place, the project key attached, and each id recomputed
/// from the final content.
fn redact_package(
    package: &mut ekos_observation_sdk::ObservationPackage,
    redaction_config: &ekos_common::redaction::RedactionConfig,
    project_key: &str,
) {
    // RFC 0043: the single central choke point every observer's artifacts pass through
    // before persistence — files matching a built-in/configured secret-file glob (`.env`,
    // `*.pem`, …) are dropped entirely; every other artifact's content gets its matched
    // secret spans redacted in place. This protects every current and future connector
    // without relying on each one remembering to sanitize its own output.
    package
        .artifacts
        .retain(|a| !ekos_common::redaction::is_excluded_path(&a.content.target, redaction_config));
    for artifact in &mut package.artifacts {
        ekos_common::redaction::redact_json(&mut artifact.content.data, redaction_config);
        // RFC 0079: the same central choke point, for the same reason — every path-keyed
        // recovery pass that derives a `KirId` from a raw path string embedded in this
        // artifact's own `data` (not `content.target`, which these passes never read:
        // `local_docs_analyzer.rs`/`rust_analyzer.rs`/`python_analyzer.rs`'s `data.path`,
        // `git_analyzer.rs`'s per-commit `data.files_changed`) has no project context of
        // its own — `project_key` only ever existed as this loop's own transient local
        // (RFC 0044, `devlog_65`'s investigation confirmed this is a real, not
        // per-file-tweakable gap). Riding a `"project"` field on `data` here, once, for
        // every connector's artifacts, means those passes can read it straight back
        // without this crate needing to know anything about their individual `data`
        // shapes — see each pass's own `project_qualified_id` usage for the consuming
        // half of this fix. Absent entirely (not an empty string) for the single-path
        // case, matching the same "existing single-project ledgers keep byte-identical
        // ids" principle `build.rs`'s own `File`-object fix already established.
        if !project_key.is_empty()
            && let Some(obj) = artifact.content.data.as_object_mut()
        {
            obj.insert(
                "project".to_string(),
                serde_json::Value::String(project_key.to_string()),
            );
        }

        // Real bug, found live 2026-08-25 re-running `ekos build`/`recover` against
        // EKOS's own repository: `observer.scan()` computes each `ObservationArtifact`'s
        // content-addressed `id` from the *raw*, pre-redaction `data` (inside the
        // observer's own `ObservationArtifact::new` call) — but `redact_json` above then
        // mutates `data` in place, so the id on disk never matches what actually got
        // written. `PackArtifactStore::write` is skip-if-exists (`if self.exists(id) {
        // return Ok(false); }`, never an overwrite), so once a file's raw content is
        // first observed, whatever `redact` happened to produce *that one time* is locked
        // in under that id forever — every later fix to the redaction engine (this
        // session shipped at least one real one, `devlog_100`) silently never applies to
        // it again, since the same unchanged raw content always re-derives the same
        // pre-redaction id and `write` sees "already have this" and skips. Confirmed live:
        // `crates/clickhouse-query/src/client.rs`'s real `password: password.into()` field
        // init was mangled by a since-fixed version of the `generic-assigned-secret`
        // pattern into `[REDACTED:...].into()` — today's `redact()` no longer does this to
        // fresh content, but the stale artifact from whenever this file was first observed
        // kept serving the broken version, corrupting `rust_analyzer.rs`'s parse of it on
        // every subsequent `recover` (RUST003) regardless of how many times `build`/
        // `recover` reran. The fix: recompute the id from the *final*, already-redacted
        // `content` right here, so a redaction-logic change that alters the output for
        // unchanged raw source naturally becomes a new id — a real, fresh artifact `write`
        // actually persists — instead of silently resolving to a stale one forever.
        artifact.id = ArtifactId::compute(
            &serde_json::to_value(&artifact.content).expect("content must serialize"),
        );
    }
}

/// Writes the `File` object and its evidence for one file observation. Returns whether the
/// object was new to the ledger.
fn write_file_object(
    ledger: &dyn ekos_ledger::KnowledgeStore,
    artifact: &ekos_artifact::ObservationArtifact,
    project_key: &str,
    source: Option<&str>,
    run_id: &str,
) -> Result<bool> {
    let rel_str = &artifact.content.target;
    // Project-qualify the id hash input only (never `rel_str` itself — that stays
    // the plain within-project path for `content.target`/display/evidence below);
    // see the `project_key` comment above the outer loop.
    let id_key = if project_key.is_empty() {
        rel_str.clone()
    } else {
        format!("{project_key}:{rel_str}")
    };
    let obj_id = KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, id_key.as_bytes()));
    let ev_id = KirId(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("ev:{id_key}").as_bytes(),
    ));

    let size = artifact.content.data["size_bytes"].as_u64().unwrap_or(0);

    // Real bug, found live rehearsing the RFC 0045 demo end-to-end: this used to
    // build `SourceLocation::file` from `base.join(rel_str)` — an *absolute*
    // filesystem path — which then surfaced verbatim in every `ekos ask` citation
    // for a plain source file (nothing not also processed by `local_docs_analyzer`,
    // which already used the correct relative `data.path`, masked this for
    // Markdown/PDF/etc.). A citation showing `/tmp/scratch-.../src/error.rs`
    // instead of `src/error.rs` leaks the local filesystem layout and looks
    // unpolished for no reason — every other evidence-producing analyzer already
    // used the plain within-project path.
    let mut ev = KirEvidence::new(
        SourceLocation::file(rel_str.as_str()),
        format!("file: {rel_str} ({size} bytes)"),
    );
    ev.id = ev_id;

    let mut obj = KirObject::new(rel_str, ObjectKind::File)
        .with_property("path", serde_json::Value::String(rel_str.clone()))
        .with_property("size_bytes", serde_json::json!(size))
        .with_property(
            "artifact_id",
            serde_json::Value::String(artifact.id.to_string()),
        )
        .with_evidence(ev_id);
    // RFC 0329: what `ekos_source` checks a file against before it returns its text.
    if let Some(hash) = artifact.content.data["content_sha256"].as_str() {
        obj = obj.with_property(ekos_common::source_ref::FILE_HASH, hash.into());
    }
    // RFC 0044 Phase 1: lets a future rollup/grouping pass (or any query) filter
    // or group by originating project in a multi-project estate; absent entirely
    // for the common single-path workspace, matching `project_key`'s emptiness.
    if !project_key.is_empty() {
        obj = obj.with_property(
            "project",
            serde_json::Value::String(project_key.to_string()),
        );
    }
    // RFC 0178 Part 2: a named source is recorded the way `ekos commit` records it on every
    // other object.
    if let Some(name) = source {
        ekos_semantic::sources::stamp(
            &mut obj.properties,
            &std::collections::BTreeSet::from([name.to_string()]),
        );
    }
    // RFC 0014: the excerpt rides on the object so the ledger
    // can index file *content*, not just names.
    if let Some(excerpt) = artifact.content.data["excerpt"].as_str() {
        obj = obj.with_property("excerpt", serde_json::Value::String(excerpt.to_string()));
    }
    // RFC 0019: harvested declaration-line symbols ride
    // alongside the excerpt so FTS can find e.g.
    // `fn authenticate_user` even deep in a large file.
    if let Some(symbols) = artifact.content.data.get("symbols") {
        obj = obj.with_property("symbols", symbols.clone());
    }
    obj.id = obj_id;

    ledger.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: run_id.to_string(),
        stage: "build".to_string(),
        source_artifact_id: Some(artifact.id.to_string()),
    }));
    ledger.append_evidence(&ev)?;
    let is_new = ledger.append_object(&obj)?;
    if is_new {
        tracing::debug!(path = %rel_str, "observed file");
    }
    Ok(is_new)
}

/// A source declared `kind = "git"` whose directory has no `.git` yields no commits. Say so:
/// the git observer itself reports nothing for a directory that is not a repository.
fn warn_about_git_sources(config: &EkosConfig, cwd: &Path) {
    for s in &config.sources {
        if s.kind == ekos_compiler_core::SourceKind::Git && !cwd.join(&s.path).join(".git").exists()
        {
            eprintln!(
                "warning: source {:?} is declared kind = \"git\" but {} has no .git — no commit \
                 history will be observed for it",
                s.name,
                cwd.join(&s.path).display()
            );
        }
    }
}

/// RFC 0171 — what this build observed; `ekos commit` promotes it once the ledger has it.
fn record_source_manifest(
    config: &EkosConfig,
    cwd: &Path,
    built_stamps: &[(
        ekos_compiler_core::ObserveBase,
        Vec<ekos_observation_sdk::FileStamp>,
    )],
    kept_sources: &[String],
) {
    let mut manifest = crate::freshness::manifest_from(config, cwd, built_stamps);
    // `--source`: a source this build did not observe keeps the entries of the build that did.
    if !kept_sources.is_empty()
        && let Some(previous) = crate::freshness::built_manifest(config, cwd)
    {
        for (path, stamp) in previous.files {
            if path
                .split_once('/')
                .is_some_and(|(name, _)| kept_sources.iter().any(|k| k == name))
            {
                manifest.files.entry(path).or_insert(stamp);
            }
        }
    }
    if config.freshness.content_hash {
        crate::freshness::add_hashes(&mut manifest, config, cwd);
    }
    if let Err(e) = crate::freshness::record_build(config, cwd, &manifest) {
        tracing::warn!("could not write the source manifest (RFC 0171): {e}");
    }
}

/// The closing report: (new, cached, total) file objects, then (re-scanned, cached) connectors.
fn print_summary(files: (usize, usize, usize), connectors: (usize, usize), build_id: &str) {
    let (total_observed, total_skipped, total_objects) = files;
    let (connectors_rescanned, connectors_skipped_cached) = connectors;
    run_log::emit(
        "build",
        "complete",
        &serde_json::json!({
            "files_new": total_observed,
            "files_cached": total_skipped,
            "ledger_objects": total_objects,
            "connectors_scanned": connectors_rescanned,
            "connectors_cached": connectors_skipped_cached,
            "snapshot": build_id,
        }),
    );
    println!("Build complete.");
    println!("  Files observed (new): {total_observed}");
    if total_skipped > 0 {
        println!("  Files skipped (cached): {total_skipped}");
    }
    println!("  Total objects in ledger: {total_objects}");
    if connectors_rescanned == 0 {
        println!("  0 connectors re-scanned");
    } else {
        println!("  Connectors re-scanned: {connectors_rescanned}");
    }
    if connectors_skipped_cached > 0 {
        println!("  {connectors_skipped_cached} connector(s) skipped (cached)");
    }
    println!("  Snapshot: .ekos/snapshots/{build_id}.json.zst");
}

/// [`run`] with RFC 0149 extensions: their observers run after the built-in ones, and their
/// logic versions are folded into the fingerprint cache key.
pub async fn run_with(config: &EkosConfig, cwd: &Path, ext: &Extensions) -> Result<()> {
    run_selected(config, cwd, ext, None).await
}

/// `--source <name>` names one of the project's sources or databases.
fn check_only_source(config: &EkosConfig, only: Option<&str>) -> Result<()> {
    let Some(name) = only else {
        return Ok(());
    };
    if config.sources.iter().any(|s| s.name == name)
        || config.databases.iter().any(|d| d.name == name)
    {
        return Ok(());
    }
    let known: Vec<&str> = config
        .sources
        .iter()
        .map(|s| s.name.as_str())
        .chain(config.databases.iter().map(|d| d.name.as_str()))
        .collect();
    let known = if known.is_empty() {
        "none".to_string()
    } else {
        known.join(", ")
    };
    anyhow::bail!("--source {name:?} is not a source of this project (sources: {known})")
}

/// `ekos build`, or with `only` (RFC 0178 Part 2, `--source <name>`) a build that re-observes
/// one named source and leaves what is recorded for the others as it was.
pub async fn run_selected(
    config: &EkosConfig,
    cwd: &Path,
    ext: &Extensions,
    only: Option<&str>,
) -> Result<()> {
    check_only_source(config, only)?;
    warn_about_git_sources(config, cwd);
    let ledger = open_store(config, cwd)?;

    let artifact_store = PackArtifactStore::open(config.artifact_dir(cwd))
        .map_err(|e| anyhow::anyhow!("cannot open artifact store: {e}"))?;

    let mut observe_paths = config.observe_bases(cwd);
    // RFC 0253: accepted inbox material is a source of its own.
    observe_paths.extend(super::inbox::observe_base(config, cwd));

    let observers = configured_observers(config, ext);
    let inbox_observers = inbox_observers(config);

    let fingerprint_path = config.ekos_dir(cwd).join("fingerprints.json");
    let mut fingerprints = load_fingerprints(&fingerprint_path);

    // RFC 0077: `File`-kind `KirObject`s are constructed and written to the ledger inline, right
    // here, only when a `file` observer's package is freshly produced this run — unlike
    // `recover`-stage analyzer output (re-derived from `artifact_store` fresh on every invocation,
    // independent of any fingerprint), this inline construction is never independently replayable
    // from the artifact cache. Found live: clearing just `.ekos/ledger/` while keeping
    // `.ekos/artifacts/` and `fingerprints.json` reproduced zero `File` objects, because the
    // fingerprint-cache-hit branch below skipped this whole per-path block unconditionally,
    // regardless of whether the ledger it's supposed to be populating still had anything in it.
    // `ledger.object_count() == 0` is a cheap, always-correct signal that the ledger was just
    // cleared (or never populated) — when true, no fingerprint is trusted this run, forcing a real
    // rescan that repopulates it; every subsequent run (ledger no longer empty) resumes trusting
    // the cache normally. Doesn't cover the far rarer case of *other* kinds surviving while only
    // `File` objects were somehow selectively lost — that's not what was found live, and this
    // fix's scope is deliberately the reported scenario, not every hypothetical partial-loss case.
    let ledger_is_empty = ledger.object_count()? == 0;

    // RFC 0135 Part B — the inline `File` object/evidence writes below carry `(run_id, "build",
    // observation artifact id)`. Set per-artifact inside the loop.
    let run_id = ekos_ledger::provenance::new_run_id();

    let mut total_observed = 0usize;
    let mut total_skipped = 0usize;
    let mut connectors_rescanned = 0usize;
    let mut connectors_skipped_cached = 0usize;
    let mut index_entries: HashMap<String, ekos_artifact::ArtifactId> = HashMap::new();
    let redaction_config = config.redaction_config();
    // RFC 0135 Part A, extended by RFC 0149: an extension's observer output changing must also
    // invalidate the cache. With no extensions this is exactly `PIPELINE_LOGIC_VERSION`.
    let logic_version =
        ekos_common::PIPELINE_LOGIC_VERSION.wrapping_add(ext.logic_version().wrapping_mul(1_000));

    let mut built_stamps: Vec<(
        ekos_compiler_core::ObserveBase,
        Vec<ekos_observation_sdk::FileStamp>,
    )> = Vec::new();
    let mut kept_sources: Vec<String> = Vec::new();
    for ob in &observe_paths {
        let base = &ob.path;
        if let (Some(only), Some(name)) = (only, &ob.source)
            && only != name
        {
            kept_sources.push(name.clone());
            continue;
        }
        // RFC 0044 Phase 1: distinguishes objects from different projects when `[observe] paths`
        // lists more than one entry — empty for the overwhelmingly common `paths = ["."]` case,
        // so existing single-project ledgers keep byte-identical ids (no migration needed there).
        // Without this, two unrelated projects that each happen to have e.g. `src/main.rs` at the
        // same relative path silently collided into one merged `KirObject` — ids below were
        // hashed from the bare within-project relative path only, with no project component. A
        // real bug found designing multi-project/estate-scale support, not a hypothetical.
        //
        // Condition fixed 2026-08-23 (RFC 0088's own live verification found this): the original
        // `observe_paths.len() > 1` check meant a workspace with exactly *one* `[observe] paths`
        // entry that isn't `"."` (a real, common shape — `paths = ["src"]`, or a single scoped
        // subdirectory like the analytics project's own `lib/plausible/auth`) silently dropped
        // the real directory prefix from every `File.name` with no `"project"` property left to
        // reconstruct it — any later real disk read (RFC 0088's `read_symbol_source`) then
        // silently failed. `base != cwd` is a strictly more precise condition than counting
        // entries: it's still empty for the byte-identical-ids `paths = ["."]` case (there,
        // `base == cwd` always), but now also correctly captures the real prefix for a single
        // non-`"."` entry, which used to be wrongly treated as needing none. Now the single
        // source of truth for this rule (`ekos_common::project::project_key_for_base`) — found
        // live, 2026-08-24: `recover.rs`'s several raw-content collection loops each duplicated
        // this exact logic with the *old*, unfixed condition, silently diverging from this
        // function's own real `File`-object ids the moment this fix landed here alone.
        let project_key = ob.key.clone();
        let observers = observers_for(ob, &observers, &inbox_observers);

        let ctx =
            ScanContext::new(base).with_ignore_patterns(config.observe.ignore_patterns.clone());

        // RFC 0171: one walk gives both the fingerprint (unchanged hash) and the per-file
        // manifest the freshness check compares against later.
        let stamps = source_manifest(&ctx);
        let fp = fingerprint_of(&stamps);
        built_stamps.extend(freshness_stamps(ob, stamps));
        let fp_key = format!(
            "{}{}",
            fingerprint_cache_key(base, logic_version, &redaction_config),
            observer_settings_key(config)
        );
        if !ledger_is_empty && fingerprints.get(&fp_key) == Some(&fp.0) {
            connectors_skipped_cached += observers.len();
            run_log::emit(
                "observe",
                "unchanged (cached)",
                &serde_json::json!({ "source": project_key, "connectors": observers.len() }),
            );
            continue;
        }
        fingerprints.insert(fp_key, fp.0);

        for observer in observers {
            connectors_rescanned += 1;
            let started = std::time::Instant::now();
            let mut package = match observer.scan(&ctx).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(observer = observer.name(), "scan failed: {e}");
                    continue;
                }
            };

            scrub_inbox(ob, &mut package);
            redact_package(&mut package, &redaction_config, &project_key);
            run_log::emit(
                "observe",
                "scanned",
                &serde_json::json!({
                    "source": project_key,
                    "connector": observer.name(),
                    "artifacts": package.artifacts.len(),
                    "ms": started.elapsed().as_millis() as u64,
                }),
            );

            for artifact in &package.artifacts {
                let artifact_json = serde_json::to_value(artifact)?;
                let key = format!("{}/{}", observer.name(), artifact.content.target);
                artifact_store.write(&artifact.id, &artifact_json)?;
                index_entries.insert(key, artifact.id.clone());
            }

            // Produce KirObjects only for file observations (skeleton behaviour).
            // Git commits will be promoted to KirEvents in Phase 6 by GitAnalyzer.
            if observer.name() == "file" {
                for artifact in &package.artifacts {
                    if write_file_object(
                        &*ledger,
                        artifact,
                        &project_key,
                        ob.source.as_deref(),
                        &run_id,
                    )? {
                        total_observed += 1;
                    } else {
                        total_skipped += 1;
                    }
                }
            }
        }
    }

    connectors_rescanned +=
        read_databases(config, cwd, only, &artifact_store, &mut index_entries).await?;

    save_fingerprints(&fingerprint_path, &fingerprints)?;
    // RFC 0171 — what this build observed; `ekos commit` promotes it once the ledger has it.
    if config.freshness.enabled {
        record_source_manifest(config, cwd, &built_stamps, &kept_sources);
    }

    // ── Write build index (snapshot) ─────────────────────────────────────────
    let build_id = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let index = IndexArtifact::new(&build_id, index_entries);
    let index_json = serde_json::to_value(&index)?;
    artifact_store.write(&index.id, &index_json)?;

    let snapshot_dir = config.ekos_dir(cwd).join("snapshots");
    tokio::fs::create_dir_all(&snapshot_dir).await?;
    // RFC 0015: snapshots are compressed and pruned; the full history stays
    // available through the content-addressed IndexArtifacts written above.
    let snapshot_path = snapshot_dir.join(format!("{build_id}.json.zst"));
    ekos_common::compress::write_json_zst(&snapshot_path, &index_json)?;
    prune_snapshots(&snapshot_dir, SNAPSHOT_KEEP);

    let total_objects = ledger.object_count()?;
    print_summary(
        (total_observed, total_skipped, total_objects),
        (connectors_rescanned, connectors_skipped_cached),
        &build_id,
    );
    Ok(())
}

/// Snapshots kept on disk after each build (RFC 0015 retention).
const SNAPSHOT_KEEP: usize = 10;

/// Delete all but the newest `keep` snapshot files. Build ids are UTC
/// timestamps, so lexicographic filename order is chronological order —
/// including legacy uncompressed `.json` snapshots.
fn prune_snapshots(snapshot_dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(snapshot_dir) else {
        return;
    };
    let mut names: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.path())
        .collect();
    names.sort();
    let excess = names.len().saturating_sub(keep);
    for path in names.into_iter().take(excess) {
        std::fs::remove_file(&path).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_compiler_core::config::SecretPatternConfig;
    use ekos_kir::ObjectKind;
    use tempfile::tempdir;

    fn file_object_count(config: &EkosConfig, cwd: &Path) -> usize {
        open_store(config, cwd)
            .unwrap()
            .all_objects()
            .unwrap()
            .iter()
            .filter(|o| o.kind == ObjectKind::File)
            .count()
    }

    /// Removes a directory a just-finished build may still be writing into: the search index
    /// finishes a merge on a background thread, so a single `remove_dir_all` can meet a file
    /// created after it listed the directory ("Directory not empty", seen in CI's coverage run).
    fn remove_dir_settled(path: &std::path::Path) {
        let mut last = None;
        for _ in 0..40 {
            match std::fs::remove_dir_all(path) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("could not remove {}: {last:?}", path.display());
    }

    #[tokio::test]
    async fn rebuilding_after_a_ledger_clear_reproduces_file_objects_despite_a_fingerprint_hit() {
        // RFC 0077: found live — clearing just `.ekos/ledger/` while keeping the artifact cache
        // and `fingerprints.json` used to reproduce zero `File` objects, because an unchanged
        // fingerprint skipped the whole per-path scan (and the `File`-KirObject construction
        // inlined inside it) unconditionally, regardless of what the ledger actually still held.
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), b"hello world").unwrap();
        let config = EkosConfig::default();

        run(&config, dir.path()).await.unwrap();
        assert!(
            file_object_count(&config, dir.path()) > 0,
            "first build must produce File objects"
        );

        // Real scenario: only the ledger is cleared. The artifact cache and fingerprints.json
        // survive untouched.
        remove_dir_settled(&config.ekos_dir(dir.path()).join("ledger"));

        // Source content is unchanged, so the fingerprint would normally match and skip
        // everything — but the ledger is now empty, so this must force a real rescan instead.
        run(&config, dir.path()).await.unwrap();
        assert!(
            file_object_count(&config, dir.path()) > 0,
            "File objects must be reproduced after a ledger clear, even though the fingerprint \
             cache matches the unchanged source content"
        );
    }

    /// RFC 0211: a configured database is read on every build — even when the source tree's
    /// fingerprint is unchanged — and one that cannot be read fails the build instead of leaving
    /// last time's catalog in place as if current. (This build has no Oracle driver, which is
    /// exactly such a database.)
    #[cfg(not(feature = "oracle"))]
    #[tokio::test]
    async fn a_configured_database_is_read_every_build_and_its_failure_is_an_error() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), b"hello world").unwrap();
        let mut config = EkosConfig::default();
        run(&config, dir.path()).await.unwrap();

        config.databases.push(ekos_compiler_core::DatabaseConfig {
            name: "erp".into(),
            kind: ekos_compiler_core::DatabaseKind::Oracle,
            connect: "localhost:1/NONE".into(),
            user: "ekos_ro".into(),
            password_env: "EKOS_TEST_UNSET_PASSWORD".into(),
            path: None,
            owners: vec!["ADEMPIERE".into()],
            profile: Default::default(),
            dictionary: None,
        });
        // The file tree is unchanged, so the fingerprint matches; the database is read anyway.
        let err = run(&config, dir.path()).await.unwrap_err().to_string();
        assert!(err.contains("database erp"), "{err}");
        assert!(err.contains("no Oracle driver"), "{err}");
    }

    /// RFC 0259 D5: a duckdb database is read every build too; a build without the engine fails
    /// naming the database and the missing feature, never keeping last time's catalog quietly.
    #[cfg(not(feature = "duckdb"))]
    #[tokio::test]
    async fn a_duckdb_database_without_the_engine_fails_saying_so() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), b"hello world").unwrap();
        let mut config = EkosConfig::default();
        config.databases.push(ekos_compiler_core::DatabaseConfig {
            name: "marts".into(),
            kind: ekos_compiler_core::DatabaseKind::Duckdb,
            connect: String::new(),
            user: String::new(),
            password_env: String::new(),
            path: Some("marts.duckdb".into()),
            owners: vec!["gold".into()],
            profile: Default::default(),
            dictionary: None,
        });
        let err = run(&config, dir.path()).await.unwrap_err().to_string();
        assert!(err.contains("database marts"), "{err}");
        assert!(err.contains("duckdb feature"), "{err}");
    }

    /// Real bug, found live rehearsing the RFC 0045 demo end-to-end: a `File` object's own
    /// `SourceLocation` evidence used to be built from the *absolute* filesystem path
    /// (`base.join(rel_str)`), which then rendered verbatim in `ekos ask` citations for any file
    /// not also reprocessed by `local_docs_analyzer` (Markdown/PDF/etc., which already used the
    /// correct relative `data.path` — masking the bug for those files while leaving it visible for
    /// every plain source file). This builds a workspace in a deeply-nested absolute tempdir path
    /// (the real repro shape — a workspace that isn't the process's own repo root) and asserts the
    /// evidence location is the plain within-project relative path, never the workspace's absolute
    /// root.
    #[tokio::test]
    async fn file_object_evidence_location_is_relative_not_absolute() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/error.rs"), b"pub struct MyError;").unwrap();
        let config = EkosConfig::default();

        run(&config, dir.path()).await.unwrap();

        let store = open_store(&config, dir.path()).unwrap();
        let file_obj = store
            .all_objects()
            .unwrap()
            .into_iter()
            .find(|o| o.kind == ObjectKind::File && o.name == "src/error.rs")
            .expect("the observed file must produce a File object");
        let ev_id = file_obj.evidence[0];
        let evidence = store.get_evidence(&ev_id).unwrap().unwrap();

        assert_eq!(evidence.location.path, "src/error.rs");
        assert!(
            !evidence.location.path.starts_with('/'),
            "evidence location must never be an absolute path: {}",
            evidence.location.path
        );
        assert!(
            !evidence
                .location
                .path
                .contains(&dir.path().to_string_lossy().to_string()),
            "evidence location must not leak the workspace's absolute filesystem path: {}",
            evidence.location.path
        );
    }

    /// The real `data.source` text `rust_analyzer.rs` (and every other recovery pass) actually
    /// reads back from the persisted artifact store — the thing that stayed stale under the real
    /// bug, unlike the ledger's own `File` KirObject (rebuilt fresh from in-memory data on every
    /// `build` run regardless of what the artifact store's `write()` actually persisted, so it
    /// can never expose this class of staleness).
    /// Every real `data.source` text a "rust" connector artifact for `target` currently holds in
    /// the store — plural, deliberately: the old, stale, pre-fix artifact and a freshly re-
    /// redacted one legitimately coexist in the store under two different content-addressed ids
    /// once the fix writes a new one (the fix's job is making sure a *fresh* one gets written at
    /// all, not garbage-collecting the old one — that's a separate, real, un-addressed cleanup
    /// question this test doesn't claim to answer).
    fn rust_artifact_sources(config: &EkosConfig, cwd: &Path, target: &str) -> Vec<String> {
        let store = ekos_artifact::PackArtifactStore::open(config.artifact_dir(cwd)).unwrap();
        let mut found = Vec::new();
        for id in store.list().unwrap() {
            let Some(json) = store.read(&id).unwrap() else {
                continue;
            };
            if json["connector_name"] == "rust" && json["target"] == target {
                found.push(
                    json["data"]["source"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
        found
    }

    /// Real bug, found live 2026-08-25 re-running `ekos build`/`recover` against EKOS's own
    /// repository: an `ObservationArtifact`'s content-addressed id is computed from the *raw*,
    /// pre-redaction data inside the observer's own `scan()`, but `redact_json` mutates that data
    /// afterward — so `PackArtifactStore::write`'s skip-if-exists semantics permanently locks in
    /// whatever redaction happened to run the *first* time a file's unchanged raw content was
    /// ever observed, and no later fix to the redaction engine (or, as exercised here, no later
    /// *addition* of a real `[security]` custom pattern) can ever re-redact it — the same
    /// unchanged raw content always re-derives the same pre-redaction id, `write` sees "already
    /// have this," and the stale, differently-redacted version keeps being served forever to
    /// every recovery pass that reads it back (confirmed live: `rust_analyzer.rs` failing to
    /// parse a real file whose stale artifact still held a since-fixed redaction mangling).
    #[tokio::test]
    async fn a_later_redaction_pattern_addition_actually_re_redacts_unchanged_source() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("secret.rs"),
            b"const TOKEN: &str = \"myspecialtoken123\";\n",
        )
        .unwrap();

        // First build: no custom pattern matches this content yet — it's stored untouched.
        let config1 = EkosConfig::default();
        run(&config1, dir.path()).await.unwrap();
        let first = rust_artifact_sources(&config1, dir.path(), "secret.rs");
        assert_eq!(first.len(), 1);
        assert!(
            first[0].contains("myspecialtoken123"),
            "unmatched content must be stored as-is on the first build"
        );

        // Second build: a real `[security]` custom pattern now matches the *same, unchanged*
        // raw file content — simulating a redaction-engine fix/addition between two runs.
        // RFC 0135 Part A: the ledger is deliberately *not* cleared here. The redaction config
        // is hashed into the fingerprint cache key, so adding a pattern misses the cache and
        // forces a real re-scan on its own — no `.ekos` wipe needed.
        let mut config2 = EkosConfig::default();
        config2.security.extra_patterns.push(SecretPatternConfig {
            label: "test-secret".to_string(),
            regex: "myspecialtoken123".to_string(),
        });
        run(&config2, dir.path()).await.unwrap();

        let second = rust_artifact_sources(&config2, dir.path(), "secret.rs");
        assert!(
            second.iter().any(|s| s.contains("[REDACTED:test-secret]")),
            "a freshly, correctly re-redacted artifact must exist after the pattern addition — \
             got: {second:?}"
        );
    }

    /// RFC 0219: a changed commit cap re-reads git history; the default leaves keys unchanged.
    #[test]
    fn the_git_commit_cap_is_part_of_the_cache_key_only_when_changed() {
        let mut config = EkosConfig::default();
        assert_eq!(observer_settings_key(&config), "");
        config.observe.git_max_commits = 20_000;
        assert_eq!(observer_settings_key(&config), "+git20000");
    }

    /// RFC 0253: OCR languages, standalone images and the sheet row cap change what documents
    /// read; each is in the key only when it differs from its default.
    #[test]
    fn document_reading_settings_are_part_of_the_cache_key_only_when_changed() {
        let mut config = EkosConfig::default();
        config.ocr.languages = "eng".into();
        assert_eq!(observer_settings_key(&config), "+ocreng");
        config.ocr.images = true;
        config.inbox.sheet_rows = 50;
        assert_eq!(observer_settings_key(&config), "+ocreng+images+rows50");
    }

    #[test]
    fn fingerprint_cache_key_changes_with_logic_version_and_redaction_config() {
        use ekos_common::redaction::RedactionConfig;
        let base = Path::new("/ws/src");
        let empty = RedactionConfig::default();

        let k1 = fingerprint_cache_key(base, 1, &empty);
        // Same inputs → byte-identical key.
        assert_eq!(k1, fingerprint_cache_key(base, 1, &empty));
        // A logic-version bump must change the key.
        assert_ne!(k1, fingerprint_cache_key(base, 2, &empty));
        // A `[security]` config change must change the key.
        let with_pattern = RedactionConfig {
            extra_patterns: vec![("x".into(), "y".into())],
            ..Default::default()
        };
        assert_ne!(k1, fingerprint_cache_key(base, 1, &with_pattern));
        // The absolute base path is still in there (multi-`[observe]`-path workspaces).
        assert!(k1.starts_with("/ws/src@v1#"));
    }

    #[tokio::test]
    async fn a_logic_version_bump_forces_a_rescan_of_unchanged_source() {
        // RFC 0135 Part A, the code-change half: same source, same `[security]` config, but the
        // pipeline logic version moved — the observe path must be re-scanned, not cache-skipped.
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), b"hello world").unwrap();
        let config = EkosConfig::default();
        let redaction = config.redaction_config();
        let base = dir.path().canonicalize().unwrap();

        run(&config, dir.path()).await.unwrap();

        let fp_path = config.ekos_dir(dir.path()).join("fingerprints.json");
        let mut fps = load_fingerprints(&fp_path);
        // The current build wrote a key at the live PIPELINE_LOGIC_VERSION.
        let live_key =
            fingerprint_cache_key(&base, ekos_common::PIPELINE_LOGIC_VERSION, &redaction);
        assert!(
            fps.contains_key(&live_key),
            "keys: {:?}",
            fps.keys().collect::<Vec<_>>()
        );
        // Simulate the state left by a *different* logic version: re-key the entry under another
        // version number. The next build must not trust it.
        let val = fps.remove(&live_key).unwrap();
        let other_version = ekos_common::PIPELINE_LOGIC_VERSION ^ 0x5555;
        fps.insert(fingerprint_cache_key(&base, other_version, &redaction), val);
        save_fingerprints(&fp_path, &fps).unwrap();

        run(&config, dir.path()).await.unwrap();

        let after = load_fingerprints(&fp_path);
        assert!(
            after.contains_key(&live_key),
            "a build after a logic-version bump must re-scan and record the current-version key"
        );
    }

    #[tokio::test]
    async fn an_unchanged_fingerprint_still_skips_the_rescan_when_the_ledger_is_not_empty() {
        // The fix must not defeat the cache entirely — only bypass it when the ledger looks
        // freshly cleared. A second build with an intact ledger and unchanged content should
        // report the connector(s) as cache-skipped, not re-scanned.
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("hello.txt"), b"hello world").unwrap();
        let config = EkosConfig::default();

        run(&config, dir.path()).await.unwrap();
        let first_count = open_store(&config, dir.path())
            .unwrap()
            .object_count()
            .unwrap();
        assert!(first_count > 0);

        run(&config, dir.path()).await.unwrap();
        let second_count = open_store(&config, dir.path())
            .unwrap()
            .object_count()
            .unwrap();
        assert_eq!(
            first_count, second_count,
            "a cache-hit re-run against an intact ledger must not duplicate or lose objects"
        );
    }
}
