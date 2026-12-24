//! The compose file and the Helm values of a Studio set (RFC 0320 §4.7, P7.19). Pure: the files are a function of
//! the set alone — never of the home they are written to — so the copies checked in under `deploy/studio/` are what
//! `ekos studio init` writes, and CI validates those (`docker compose config`, `helm template`).
//!
//! One PostgreSQL holds the stores that can use it, a schema each (`postgres-init.sql`): Superset's metadata and
//! ekos-flow's state. The console's own database stays SQLite in the EKOS home. Secrets are files: compose mounts
//! them from `./secrets/` beside the compose file, Kubernetes from one Secret (or the CSI driver, as RFC 0232), and
//! the console's image reads them through `EKOS_SECRETS_DIR`.

use super::studio::StudioSet;
use anyhow::{Context, Result};

/// The schemas, written once when the data directory is created.
pub const POSTGRES_INIT: &str = include_str!("../../studio/postgres-init.sql");

/// Secrets the compose and Helm targets read, by file name (= variable name).
pub const SERVER_SECRETS: &[&str] = &[
    super::studio::PROXY_SECRET,
    super::studio::SUPERSET_KEY,
    POSTGRES_PASSWORD,
    FLOW_STATE,
];
pub const POSTGRES_PASSWORD: &str = "POSTGRES_PASSWORD";
/// ekos-flow's state store, a URL holding the database password: a secret of its own.
pub const FLOW_STATE: &str = "EKOS_FLOW_STATE";

/// ekos-flow's state in schema `flow` of the one PostgreSQL at `host`.
pub fn flow_state_url(host: &str, password: &str) -> String {
    let pw: String = password
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("postgres://ekos:{pw}@{host}:5432/ekos?options=-csearch_path%3Dflow")
}

fn image(set: &StudioSet, component: &str) -> Result<String> {
    let c = set
        .components
        .get(component)
        .with_context(|| format!("the set has no `{component}` component"))?;
    anyhow::ensure!(
        !c.image.is_empty(),
        "the set's `{component}` names no image"
    );
    Ok(c.pinned_image())
}

/// `compose.yaml` for one server. Only the console is published, on loopback; Superset and PostgreSQL are reachable
/// on the compose network alone (RFC 0320 §4.2).
pub fn compose(set: &StudioSet) -> Result<String> {
    let console = image(set, "ekos")?;
    let superset = image(set, "superset")?;
    let postgres = image(set, "postgres")?;
    let secrets: String = SERVER_SECRETS
        .iter()
        .map(|s| format!("  {s}:\n    file: ./secrets/{s}\n"))
        .collect();
    Ok(format!(
        r#"# EKOS Studio set {set} on one server (RFC 0320 §4.7), written by `ekos studio init --target server` from the
# set. From this directory: `docker compose up -d --wait`. Sign-in settings (EKOS_CONSOLE_OIDC_*, EKOS_CONSOLE_OWNERS)
# go in .env beside this file. Only the console is published, on loopback: put a TLS proxy in front. Superset and
# PostgreSQL are reachable on this compose network only, never published.
name: ekos-studio
services:
  console:
    image: {console}
    restart: unless-stopped
    ports:
      - "127.0.0.1:${{EKOS_PORT:-8000}}:8000"
    env_file:
      - path: .env
        required: false
    environment:
      EKOS_SECRETS_DIR: /run/secrets
      EKOS_CONSOLE_BI_URL: http://superset:8088
    secrets:
      - {proxy}
      - {flow}
    volumes:
      - ekos-home:/var/lib/ekos
      - ${{EKOS_SOURCES:-./sources}}:/sources:ro
    depends_on:
      superset:
        condition: service_healthy
  superset:
    image: {superset}
    restart: unless-stopped
    environment:
      SUPERSET_APP_ROOT: /bi
      SUPERSET_CONFIG_PATH: /app/pythonpath/superset_config.py
      EKOS_STUDIO_POSTGRES: postgres:5432/ekos
    secrets:
      - {key}
      - source: {proxy}
        target: EKOS_BI_PROXY_SECRET
      - {pg}
    volumes:
      - ./superset_config.py:/app/pythonpath/superset_config.py:ro
      - superset-home:/app/superset_home
    # A new metadata database gets its tables and Superset's roles; both steps are idempotent.
    command: ["sh", "-c", "superset db upgrade && superset init && exec /usr/bin/run-server.sh"]
    healthcheck:
      test: ["CMD", "curl", "-fsS", "http://127.0.0.1:8088/bi/health"]
      interval: 10s
      timeout: 5s
      retries: 30
      start_period: 120s
    depends_on:
      postgres:
        condition: service_healthy
  postgres:
    image: {postgres}
    restart: unless-stopped
    environment:
      POSTGRES_USER: ekos
      POSTGRES_DB: ekos
      POSTGRES_PASSWORD_FILE: /run/secrets/{pg}
    secrets:
      - {pg}
    volumes:
      - ./postgres-init.sql:/docker-entrypoint-initdb.d/10-ekos-schemas.sql:ro
      - postgres-data:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U ekos -d ekos"]
      interval: 5s
      timeout: 5s
      retries: 30
secrets:
{secrets}volumes:
  ekos-home: {{}}
  superset-home: {{}}
  postgres-data: {{}}
"#,
        set = set.set,
        proxy = super::studio::PROXY_SECRET,
        flow = FLOW_STATE,
        key = super::studio::SUPERSET_KEY,
        pg = POSTGRES_PASSWORD,
    ))
}

/// The Helm values that turn the chart's Studio part on with the set's images (`deploy/helm/ekos`, `studio.*`).
pub fn helm_values(set: &StudioSet) -> Result<String> {
    let split = |component: &str| -> Result<(String, String)> {
        let c = &set.components[component];
        anyhow::ensure!(
            !c.image.is_empty(),
            "the set's `{component}` names no image"
        );
        let (repo, tag) = c
            .image
            .rsplit_once(':')
            .unwrap_or((c.image.as_str(), "latest"));
        let tag = if c.digest.is_empty() {
            tag.to_string()
        } else {
            format!("{tag}@{}", c.digest)
        };
        Ok((repo.to_string(), tag))
    };
    let (console_repo, console_tag) = split("ekos")?;
    let (superset_repo, superset_tag) = split("superset")?;
    let (pg_repo, pg_tag) = split("postgres")?;
    Ok(format!(
        r#"# EKOS Studio set {set} on Kubernetes (RFC 0320 §4.7), written by `ekos studio init --target kubernetes`:
#   kubectl create secret generic ekos-studio --from-file=secrets/
#   helm install ekos deploy/helm/ekos -f values-studio.yaml
# The release name `ekos` is what EKOS_FLOW_STATE's host (`ekos-postgres`) assumes.
image:
  repository: {console_repo}
  tag: "{console_tag}"
studio:
  enabled: true
  set: "{set}"
  secretName: ekos-studio
  superset:
    image:
      repository: {superset_repo}
      tag: "{superset_tag}"
  postgres:
    image:
      repository: {pg_repo}
      tag: "{pg_tag}"
"#,
        set = set.set,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> StudioSet {
        StudioSet::parse(super::super::studio::BUILT_IN_SET).unwrap()
    }

    /// `deploy/studio/` holds what `init` writes for the built-in set; CI validates those files. Regenerate with
    /// `EKOS_STUDIO_UPDATE=1 cargo test -p ekos --lib studio_deploy`.
    #[test]
    fn the_checked_in_deploy_files_are_what_init_writes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../deploy/studio");
        let files = [
            ("compose.yaml", compose(&set()).unwrap()),
            ("values-studio.yaml", helm_values(&set()).unwrap()),
            ("postgres-init.sql", POSTGRES_INIT.to_string()),
            (
                "superset_config.py",
                super::super::studio::SUPERSET_CONFIG.to_string(),
            ),
        ];
        let chart = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../deploy/helm/ekos/files");
        for (name, text) in &files {
            let mut places = vec![root.join(name)];
            if matches!(*name, "postgres-init.sql" | "superset_config.py") {
                places.push(chart.join(name));
            }
            for path in places {
                if std::env::var("EKOS_STUDIO_UPDATE").is_ok() {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, text).unwrap();
                }
                let on_disk = std::fs::read_to_string(&path)
                    .unwrap_or_else(|_| panic!("{} missing: EKOS_STUDIO_UPDATE=1", path.display()));
                assert_eq!(
                    &on_disk,
                    text,
                    "{} is stale: EKOS_STUDIO_UPDATE=1",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn only_the_console_is_published_and_every_image_comes_from_the_set() {
        let s = set();
        let text = compose(&s).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let services = doc["services"].as_mapping().unwrap();
        for (name, svc) in services {
            let published = svc.get("ports").is_some();
            assert_eq!(published, name.as_str() == Some("console"), "{name:?}");
        }
        assert_eq!(
            doc["services"]["console"]["ports"][0].as_str(),
            Some("127.0.0.1:${EKOS_PORT:-8000}:8000"),
            "loopback only"
        );
        assert_eq!(
            doc["services"]["superset"]["image"].as_str(),
            Some(s.components["superset"].pinned_image().as_str())
        );
        assert_eq!(
            doc["services"]["postgres"]["image"].as_str(),
            Some(s.components["postgres"].pinned_image().as_str())
        );
        // Every secret a service names is declared, as a file beside the compose file.
        let declared = doc["secrets"].as_mapping().unwrap();
        for name in SERVER_SECRETS {
            assert_eq!(
                declared[*name]["file"].as_str(),
                Some(format!("./secrets/{name}").as_str())
            );
        }
        assert!(
            !text.contains("/tmp/") && !text.contains("/home/"),
            "no path of the machine it was written on"
        );
    }

    #[test]
    fn the_flow_state_url_escapes_its_password() {
        // Built from parts, so the source holds no URL with a credential in it (Sonar S6698).
        let url = flow_state_url("postgres", "a b/c");
        let (user_info, rest) = url.split_once('@').unwrap();
        assert_eq!(user_info.rsplit(':').next(), Some("a%20b%2Fc"));
        assert_eq!(rest, "postgres:5432/ekos?options=-csearch_path%3Dflow");
    }
}
