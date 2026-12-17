//! RFC 0323 — MySQL and MariaDB as a live database source (`[[databases]] kind = "mysql"`).
//!
//! One `[[databases]]` entry becomes one observer. A scan connects on a read-only session
//! ([`session`]: one `START TRANSACTION READ ONLY`, always rolled back, statement and lock time
//! limits), reads the listed databases' catalog from `information_schema` and each routine's and
//! event's `SHOW CREATE` text ([`catalog`]), reconciles what it read against what the census
//! counted (a short catalog is an error, RFC 0157), profiles it at the configured tier
//! ([`profile`]), reads the user's grants for the write check, and emits RFC 0211's artifact shape
//! (`ekos_observation_sdk::live_catalog`) — the same as the other database plugins — so the shared
//! recover pass compiles `Table` / `View` / `Procedure` / `Trigger` objects with `origin: live`.
//!
//! MariaDB is the same plugin: the session reads the server's version and the few catalog queries
//! that differ take MariaDB's form.

use async_trait::async_trait;
use ekos_common::redaction::RedactionConfig;
use ekos_observation_sdk::live_catalog::{self, OwnerCatalog};
use ekos_observation_sdk::{ObservationPackage, ObserveError, Observer, ScanContext};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

pub mod catalog;
pub mod probe;
pub mod profile;
pub mod reader;
pub mod session;

pub use ekos_observation_sdk::profile::ProfileTier;

/// The observer's name, and the `source_kind` its artifacts carry.
pub const OBSERVER: &str = "mysql";
/// The target scheme: `mysql://<connection name>/<database>/…`.
pub const SCHEME: &str = "mysql";

/// One server's connection: the password stays an environment variable's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MySqlConnection {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password_env: String,
}

impl MySqlConnection {
    /// `host[:port]`; the port defaults to 3306. A trailing `/database` is accepted and ignored:
    /// the databases read are the entry's `owners`.
    pub fn parse(connect: &str, user: &str, password_env: &str) -> Result<Self, String> {
        let address = connect.split('/').next().unwrap_or_default();
        if address.is_empty() {
            return Err(format!("connect is host[:port], not {connect:?}"));
        }
        let (host, port) = match address.rsplit_once(':') {
            Some((h, p)) => (
                h,
                p.parse::<u16>()
                    .map_err(|_| format!("connect {connect:?}: {p:?} is not a port"))?,
            ),
            None => (address, 3306),
        };
        Ok(Self {
            host: host.to_string(),
            port,
            user: user.to_string(),
            password_env: password_env.to_string(),
        })
    }

    pub fn label(&self) -> String {
        format!("mysql:{}@{}:{}", self.user, self.host, self.port)
    }
}

/// What one scan read.
#[derive(Debug, Clone)]
pub struct DatabaseReading {
    pub catalogs: Vec<OwnerCatalog>,
    pub write_check: Option<Value>,
    /// `SELECT VERSION()`.
    pub server_version: String,
    /// What the user's grants keep out of `information_schema` ([`catalog::not_visible`]).
    pub not_visible: Vec<String>,
}

/// Where a reading comes from: the live server, or a fixed reading in tests.
pub trait CatalogReader: Send + Sync {
    fn read(&self) -> Result<DatabaseReading, String>;
}

/// Reads a live server.
pub struct LiveReader {
    pub connection: MySqlConnection,
    pub databases: Vec<String>,
    pub redaction: RedactionConfig,
    /// RFC 0211 §3.4: how much the read measures beyond the row estimates.
    pub profile: ProfileTier,
}

impl CatalogReader for LiveReader {
    fn read(&self) -> Result<DatabaseReading, String> {
        read(
            &self.connection,
            &self.databases,
            &self.redaction,
            self.profile,
        )
    }
}

/// The `SHOW CREATE` texts of every routine and event the catalog lists, by
/// `(database, PROCEDURE|FUNCTION|EVENT, name)`. `NULL` (no right to read it) is left out.
fn definitions(
    session: &mut session::Session,
    rows: &catalog::CatalogRows,
) -> Result<BTreeMap<(String, String, String), String>, String> {
    let mut wanted: Vec<(String, String, String)> = vec![];
    for r in rows.get("routines").into_iter().flatten() {
        if let (Some(db), Some(name), Some(ty)) = (r[0].clone(), r[1].clone(), r[2].clone()) {
            wanted.push((db, ty, name));
        }
    }
    for r in rows.get("events").into_iter().flatten() {
        if let (Some(db), Some(name)) = (r[0].clone(), r[1].clone()) {
            wanted.push((db, "EVENT".into(), name));
        }
    }
    let mut out = BTreeMap::new();
    for (db, ty, name) in wanted {
        let found = session
            .rows(&catalog::show_create(&ty, &db, &name))
            .map_err(|e| format!("reading the definition of {db}.{name}: {e}"))?;
        // `Create Procedure` / `Create Function` / `Create Event` is the third column.
        if let Some(text) = found.first().and_then(|r| r.get(2).cloned().flatten()) {
            out.insert((db, ty, name), text);
        }
    }
    Ok(out)
}

/// Connect, read and reconcile the databases' catalog, profile it at `tier`, and check whether
/// the user could write. Blocking: call it off any async runtime.
pub fn read(
    connection: &MySqlConnection,
    databases: &[String],
    redaction: &RedactionConfig,
    tier: ProfileTier,
) -> Result<DatabaseReading, String> {
    let mut session = session::Session::connect(connection)?;
    let mut rows = catalog::CatalogRows::new();
    for (name, sql) in catalog::queries(databases, session.server.mariadb) {
        let r = session
            .rows(&sql)
            .map_err(|e| format!("reading the catalog ({name}): {e}"))?;
        rows.insert(name.to_string(), r);
    }
    let texts = definitions(&mut session, &rows)?;
    let mut catalogs = catalog::normalize(databases, &rows, &texts, redaction);
    catalog::reconcile(&catalogs)?;
    profile::estimates(&mut catalogs, databases, &mut |sql: &str| session.rows(sql))
        .map_err(|e| format!("reading row estimates: {e}"))?;
    if tier != ProfileTier::P0 {
        for c in &mut catalogs {
            let started = std::time::Instant::now();
            let stats = profile::scan(c, tier, redaction, &mut |sql: &str| session.rows(sql));
            let mut line = json!({ "owner": c.owner, "tier": tier.as_str() });
            line["counts"] = serde_json::to_value(&stats).unwrap_or_default();
            line["ms"] = (started.elapsed().as_millis() as u64).into();
            ekos_common::run_log::emit("mysql.profile", "profiled", &line);
            c.profile = Some(stats);
            if session.is_lost() {
                session = session::Session::connect(connection)?;
            }
        }
    }
    let grants: Vec<String> = session
        .rows("SHOW GRANTS")
        .map_err(|e| format!("reading the user's grants: {e}"))?
        .into_iter()
        .filter_map(|r| r.into_iter().next().flatten())
        .collect();
    Ok(DatabaseReading {
        catalogs,
        write_check: Some(catalog::write_check_result(&grants)),
        server_version: session.server.version.clone(),
        not_visible: catalog::not_visible(&grants),
    })
}

/// RFC 0223 / 0235: what `ekos database test` reports — the same JSON for every kind.
pub fn test_connection(
    connection: &MySqlConnection,
    databases: &[String],
    redaction: &RedactionConfig,
) -> Result<Value, String> {
    let reading = read(connection, databases, redaction, ProfileTier::P0)?;
    Ok(test_report(&connection.label(), &reading))
}

/// The test report of one reading. Pure.
pub fn test_report(label: &str, reading: &DatabaseReading) -> Value {
    json!({
        "label": label,
        "family": catalog::FAMILY,
        "server": reading.server_version,
        "owners": reading.catalogs.iter().map(|c| json!({
            "owner": c.owner,
            "census": c.census,
            "listed": c.listed(),
            "columns": c.columns,
        })).collect::<Vec<_>>(),
        "write_check": reading.write_check,
        "any_privileges": [],
        "not_visible": reading.not_visible,
    })
}

/// One `[[databases]]` entry of kind `mysql`.
pub struct MySqlObserver {
    database: String,
    reader: Arc<dyn CatalogReader>,
}

impl MySqlObserver {
    /// `database` is the entry's name (the artifacts' target host part).
    pub fn new(database: impl Into<String>, reader: Arc<dyn CatalogReader>) -> Self {
        Self {
            database: database.into(),
            reader,
        }
    }
}

#[async_trait]
impl Observer for MySqlObserver {
    fn name(&self) -> &str {
        OBSERVER
    }

    async fn scan(&self, _ctx: &ScanContext) -> Result<ObservationPackage, ObserveError> {
        let reader = Arc::clone(&self.reader);
        let reading = tokio::task::spawn_blocking(move || reader.read())
            .await
            .map_err(|e| ObserveError::connector(format!("mysql reader stopped: {e}")))?
            .map_err(|e| {
                ObserveError::connector(format!("mysql database {}: {e}", self.database))
            })?;
        let mut pkg = ObservationPackage::new(OBSERVER, "database");
        for a in live_catalog::artifacts(
            OBSERVER,
            "ekos-plugin-mysql",
            SCHEME,
            &self.database,
            &reading.catalogs,
            reading.write_check.as_ref(),
        ) {
            pkg.push(a);
        }
        let objects: usize = reading.catalogs.iter().map(|c| c.objects.len()).sum();
        tracing::info!(database = %self.database, databases = reading.catalogs.len(), objects, "mysql catalog read");
        Ok(pkg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_is_host_and_port() {
        let c = MySqlConnection::parse("db.local:3307", "ro", "PW").unwrap();
        assert_eq!((c.host.as_str(), c.port), ("db.local", 3307));
        assert_eq!(c.label(), "mysql:ro@db.local:3307");
        assert_eq!(
            MySqlConnection::parse("db.local/shop", "ro", "PW")
                .unwrap()
                .port,
            3306
        );
        assert!(MySqlConnection::parse("db.local:x", "ro", "PW").is_err());
        assert!(MySqlConnection::parse("", "ro", "PW").is_err());
    }

    struct Fixed(DatabaseReading);
    impl CatalogReader for Fixed {
        fn read(&self) -> Result<DatabaseReading, String> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn a_scan_emits_the_live_catalog_shape() {
        let reading = DatabaseReading {
            catalogs: vec![OwnerCatalog {
                owner: "shop".into(),
                family: catalog::FAMILY.into(),
                objects: vec![ekos_observation_sdk::live_catalog::LiveObject {
                    kind: "table".into(),
                    owner: "shop".into(),
                    name: "film".into(),
                    status: None,
                    detail: json!({"columns": []}),
                }],
                ..Default::default()
            }],
            write_check: Some(catalog::write_check_result(&[
                "GRANT SELECT ON *.* TO `r`@`%`".into(),
            ])),
            server_version: "8.4.13".into(),
            not_visible: vec![],
        };
        let pkg = MySqlObserver::new("erp", Arc::new(Fixed(reading.clone())))
            .scan(&ScanContext::new("."))
            .await
            .unwrap();
        assert_eq!(pkg.artifacts[0].content.target, "mysql://erp/shop");
        assert_eq!(
            pkg.artifacts[1].content.target,
            "mysql://erp/shop/table/film"
        );
        let report = test_report("mysql:r@h:3306", &reading);
        assert_eq!(report["server"], "8.4.13");
        assert_eq!(report["write_check"]["result"], "refused_by_server");
    }
}
