//! `ekos studio init | up | status | doctor` — RFC 0320 §4.4–4.5 (P7.18).
//!
//! A **set** (`studio-set.toml`) pins the version of every component; an **install** (`<home>/control/studio/
//! studio.toml`) follows one set with the modules, engine profile and target it chose. As with RFC 0185's `setup`,
//! each command is a pure part — the set's check, `init`'s plan, the module rows, the doctor's report, all tested
//! without a machine — and a thin part that reads facts and has effects through [`StudioEffects`], which tests
//! replace, so a test starts no service and no container.
//!
//! Secrets live in `<home>/control/studio/secrets/`, one file per variable (directory 0700, files 0600), as RFC
//! 0232's `EKOS_SECRETS_DIR`: the console's launcher reads the `EKOS_CONSOLE_*` ones into the console's
//! environment ([`console_secrets`]), and `up` gives Superset its own through `docker run -e NAME` (the value in the
//! child's environment, never on a command line). Nothing goes to the keychain.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The set this binary was built with: what `init` follows unless given another.
pub const BUILT_IN_SET: &str = include_str!("../../studio/studio-set.toml");
/// Superset's configuration for a Studio install (§4.2–4.3).
pub const SUPERSET_CONFIG: &str = include_str!("../../studio/superset_config.py");

/// The stores an upgrade migrates, in the only order allowed (§4.6).
pub const MIGRATION_ORDER: &[&str] = &["console", "flow", "catalog", "superset"];
pub const PROFILES: &[&str] = &["native", "trino"];
pub const TARGETS: &[&str] = &["laptop", "server", "kubernetes", "azure"];
/// What `init` builds today: one machine, the console as a process and Superset as a loopback container. The
/// compose file and the Helm chart (`server` on compose, `kubernetes`) are P7.19, the Azure offer P7.22.
pub const TARGETS_BUILT: &[&str] = &["laptop", "server", "kubernetes"];
/// Modules a server or cluster serves from the set's images: the console image is EKOS alone, so the lakehouse's
/// pages (lakehouse, flow, capture) come only with a lakehouse image, which no set publishes yet.
pub const IMAGE_MODULES: &[&str] = &["sources", "govern", "bi"];

/// The secret the console's proxy and Superset's `EkosProxyUser` share (§4.3).
pub const PROXY_SECRET: &str = "EKOS_CONSOLE_BI_PROXY_SECRET";
pub const SUPERSET_KEY: &str = "SUPERSET_SECRET_KEY";
/// Superset's own memory limit in the container, and what `doctor` wants free besides.
const SUPERSET_MEMORY: &str = "2g";

// ── the set ──────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioSet {
    pub set: String,
    #[serde(default)]
    pub published: bool,
    #[serde(default)]
    pub migrations: Vec<String>,
    #[serde(default)]
    pub upgrade_from: Vec<String>,
    pub components: BTreeMap<String, Component>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Component {
    pub version: String,
    /// The console modules this component provides (`extension::MODULES`).
    pub modules: Vec<String>,
    /// A binary, pinned by `sha256` (one build) or by `sha256_targets` (a checksum per target triple, of the
    /// program itself and not of its archive). A component may also be an image.
    pub binary: bool,
    pub sha256: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sha256_targets: BTreeMap<String, String>,
    /// An image (`registry/name:tag`), pinned by `digest`.
    pub image: String,
    pub digest: String,
}

impl Component {
    /// The image with its digest, as compose and Helm run it: `name:tag@sha256:…`, or the tag alone when unpinned.
    pub fn pinned_image(&self) -> String {
        if self.digest.is_empty() {
            self.image.clone()
        } else {
            format!("{}@{}", self.image, self.digest)
        }
    }

    /// The checksum the set pins for a build of this component for `target`: its target's entry, else the one
    /// `sha256`; empty when the set pins none for it.
    pub fn checksum_for(&self, target: &str) -> &str {
        self.sha256_targets
            .get(target)
            .map_or(self.sha256.as_str(), String::as_str)
    }

    /// Whether the binary is pinned: one checksum, or one per target for at least one target, all well formed.
    fn binary_pinned(&self) -> bool {
        if self.sha256_targets.is_empty() {
            is_hex64(&self.sha256)
        } else {
            self.sha256_targets.values().all(|v| is_hex64(v))
                && (self.sha256.is_empty() || is_hex64(&self.sha256))
        }
    }
}

/// The targets a release is built for (`.github/workflows/release.yml`): the names `sha256_targets` may use.
pub const RELEASE_TARGETS: [&str; 6] = [
    "x86_64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

/// The release target this program was built for; empty for any other build.
pub fn host_target() -> &'static str {
    use std::env::consts::{ARCH, OS};
    let musl = cfg!(target_env = "musl");
    match (ARCH, OS, musl) {
        ("x86_64", "linux", false) => "x86_64-unknown-linux-gnu",
        ("x86_64", "linux", true) => "x86_64-unknown-linux-musl",
        ("aarch64", "linux", false) => "aarch64-unknown-linux-gnu",
        ("x86_64", "macos", _) => "x86_64-apple-darwin",
        ("aarch64", "macos", _) => "aarch64-apple-darwin",
        ("x86_64", "windows", _) => "x86_64-pc-windows-msvc",
        _ => "",
    }
}

impl StudioSet {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).context("reading the Studio set")
    }

    /// Every module the set provides, with the component that does.
    pub fn modules(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (name, c) in &self.components {
            for m in &c.modules {
                out.entry(m.clone()).or_insert_with(|| name.clone());
            }
        }
        out
    }

    /// Components not pinned yet: a set with any of them cannot be published.
    pub fn unpinned(&self) -> Vec<String> {
        self.components
            .iter()
            .filter(|(_, c)| {
                (c.binary && !c.binary_pinned())
                    || (!c.image.is_empty()
                        && !c.digest.strip_prefix("sha256:").is_some_and(is_hex64))
            })
            .map(|(n, _)| n.clone())
            .collect()
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.as_bytes().iter().all(u8::is_ascii_hexdigit)
}

/// What is wrong with how a component is pinned.
fn check_pins(name: &str, c: &Component, out: &mut Vec<String>) {
    if !c.binary && !c.sha256.is_empty() {
        out.push(format!(
            "{name}: `sha256` pins a binary; set `binary = true` or pin the image by `digest`"
        ));
    }
    if !c.binary && !c.sha256_targets.is_empty() {
        out.push(format!(
            "{name}: `sha256_targets` pins a binary; set `binary = true`"
        ));
    }
    for (target, sum) in &c.sha256_targets {
        if !RELEASE_TARGETS.contains(&target.as_str()) {
            out.push(format!(
                "{name}: `{target}` is not a release target (one of {})",
                RELEASE_TARGETS.join(", ")
            ));
        }
        if !is_hex64(sum) {
            out.push(format!(
                "{name}: the checksum for {target} is not 64 hex digits"
            ));
        }
    }
    if !c.binary && c.image.is_empty() {
        out.push(format!("{name}: neither a binary nor an image"));
    }
}

/// What is wrong with a set, in words; empty when it is well formed.
pub fn check_set(s: &StudioSet) -> Vec<String> {
    let mut out = vec![];
    let named = |n: &str| {
        !n.is_empty()
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    if !named(&s.set) {
        out.push(format!(
            "set name {:?}: letters, digits, `.`, `_`, `-` only",
            s.set
        ));
    }
    if !s.components.contains_key("ekos") {
        out.push("no `ekos` component: every set has the console".into());
    }
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, c) in &s.components {
        if c.version.trim().is_empty() {
            out.push(format!("{name}: no version"));
        }
        for m in &c.modules {
            if !crate::extension::MODULES.contains(&m.as_str()) {
                out.push(format!("{name}: unknown module `{m}`"));
            } else if let Some(other) = seen.insert(m, name) {
                out.push(format!(
                    "module `{m}` is provided by both {other} and {name}"
                ));
            }
        }
        check_pins(name, c, &mut out);
    }
    let mut last = None;
    for m in &s.migrations {
        match MIGRATION_ORDER.iter().position(|x| x == m) {
            None => out.push(format!(
                "migration `{m}`: one of {}",
                MIGRATION_ORDER.join(", ")
            )),
            Some(i) if last.is_some_and(|l| i <= l) => {
                out.push(format!(
                    "migration `{m}` is out of order (always {})",
                    MIGRATION_ORDER.join(" → ")
                ));
            }
            Some(i) => last = Some(i),
        }
    }
    if s.upgrade_from.len() > 2 {
        out.push("upgrade_from: at most the two earlier sets".into());
    }
    if s.upgrade_from.contains(&s.set) {
        out.push("upgrade_from names the set itself".into());
    }
    if s.published {
        let open = s.unpinned();
        if !open.is_empty() {
            out.push(format!("published, but not pinned: {}", open.join(", ")));
        }
    }
    out
}

// ── the install ──────────────────────────────────────────────────────────────────────────────────

/// `<home>/control/studio/studio.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioToml {
    /// The set followed (a copy is kept beside this file as `studio-set.toml`).
    pub set: String,
    pub modules: Vec<String>,
    pub profile: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bi: Option<BiInstall>,
}

/// Superset as this install runs it: one container on loopback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiInstall {
    pub image: String,
    pub port: u16,
    /// Named per home, so two homes on one machine never share a container.
    pub container: String,
    pub volume: String,
}

impl BiInstall {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

pub fn studio_dir(home: &Path) -> PathBuf {
    home.join("control").join("studio")
}
pub fn secrets_dir(home: &Path) -> PathBuf {
    studio_dir(home).join("secrets")
}

pub fn read_install(home: &Path) -> Result<(StudioToml, StudioSet)> {
    let dir = studio_dir(home);
    let studio: StudioToml = toml::from_str(
        &std::fs::read_to_string(dir.join("studio.toml")).with_context(|| {
            format!(
                "no Studio install in {} — run `ekos studio init`",
                home.display()
            )
        })?,
    )
    .context("reading studio.toml")?;
    let set = StudioSet::parse(
        &std::fs::read_to_string(dir.join("studio-set.toml")).context("reading studio-set.toml")?,
    )?;
    Ok((studio, set))
}

/// A short, stable name part for this home.
fn home_tag(home: &Path) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(home.to_string_lossy().as_bytes());
    h.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// The console's secrets for its environment: each `EKOS_CONSOLE_*` file in the secrets directory, unless the
/// environment already has the variable (the platform's value wins, as RFC 0232's entrypoint).
pub fn console_secrets(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    read_secrets(home)
        .into_iter()
        .filter(|(k, _)| k.starts_with("EKOS_CONSOLE_") && env(k).is_none())
        .collect()
}

fn read_secrets(home: &Path) -> Vec<(String, String)> {
    let Ok(rd) = std::fs::read_dir(secrets_dir(home)) else {
        return vec![];
    };
    let mut out: Vec<(String, String)> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            valid_name(&name).then_some(name)
        })
        .filter_map(|name| {
            let v = std::fs::read_to_string(secrets_dir(home).join(&name)).ok()?;
            Some((name, v.trim().to_string()))
        })
        .collect();
    out.sort();
    out
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with(|c: char| c.is_ascii_digit())
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// ── init: answers → plan ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StudioAnswers {
    /// Modules to install; empty: every module the set provides.
    pub modules: Vec<String>,
    pub profile: String,
    pub target: String,
    pub bi_port: u16,
    /// The console's mode when `console.toml` names none: `local` on a laptop. A server signs people in through
    /// a provider, which `ekos setup` configures first.
    pub console_mode: String,
    /// Write Superset's configuration again even when the file exists (it is the person's to edit).
    pub rewrite_superset_config: bool,
}

impl Default for StudioAnswers {
    fn default() -> Self {
        Self {
            modules: vec![],
            profile: "native".into(),
            target: "laptop".into(),
            bi_port: 58088,
            console_mode: String::new(),
            rewrite_superset_config: false,
        }
    }
}

/// What `init` finds already there.
#[derive(Debug, Clone, Default)]
pub struct Existing {
    pub secrets: BTreeSet<String>,
    pub console_mode: Option<String>,
    pub superset_config: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InitAction {
    WriteFile {
        path: PathBuf,
        text: String,
    },
    /// A new random secret, only when the file is missing (an existing one is kept).
    CreateSecret {
        path: PathBuf,
    },
    /// ekos-flow's state URL, holding the database password read from `password` (created just before).
    CreateFlowState {
        path: PathBuf,
        password: PathBuf,
        host: String,
    },
    WriteConsoleConfig {
        path: PathBuf,
        values: BTreeMap<String, toml::Value>,
    },
}

impl InitAction {
    pub fn describe(&self) -> String {
        match self {
            Self::WriteFile { path, .. } => format!("write {}", path.display()),
            Self::CreateSecret { path } => format!("create the secret {}", path.display()),
            Self::CreateFlowState { path, .. } => {
                format!(
                    "create the secret {} (ekos-flow's state URL)",
                    path.display()
                )
            }
            Self::WriteConsoleConfig { path, values } => format!(
                "set {} in {}",
                values.keys().cloned().collect::<Vec<_>>().join(", "),
                path.display()
            ),
        }
    }
}

/// The answers' target and profile, refused with the choices.
fn check_answers(a: &StudioAnswers) -> Result<()> {
    if !TARGETS.contains(&a.target.as_str()) {
        bail!("target {:?}: one of {}", a.target, TARGETS.join(", "));
    }
    if !TARGETS_BUILT.contains(&a.target.as_str()) {
        bail!(
            "target `{}` is not built yet (RFC 0320 P7.22, the Azure offer)",
            a.target
        );
    }
    if !PROFILES.contains(&a.profile.as_str()) {
        bail!("profile {:?}: one of {}", a.profile, PROFILES.join(", "));
    }
    Ok(())
}

/// The modules to install: the answers', each in the set (and served by an image off a laptop), else all of them.
fn choose_modules(
    a: &StudioAnswers,
    set: &StudioSet,
    offered: &BTreeMap<String, String>,
    remote: bool,
) -> Result<Vec<String>> {
    if a.modules.is_empty() {
        return Ok(offered
            .keys()
            .filter(|m| !remote || IMAGE_MODULES.contains(&m.as_str()))
            .cloned()
            .collect());
    }
    let mut m = a.modules.clone();
    m.sort();
    m.dedup();
    for x in &m {
        let Some(component) = offered.get(x) else {
            bail!(
                "module `{x}` is not in the set {} (it has {})",
                set.set,
                offered.keys().cloned().collect::<Vec<_>>().join(", ")
            );
        };
        if remote && !IMAGE_MODULES.contains(&x.as_str()) {
            bail!(
                "module `{x}` needs the {component} build, and the set has no image of it yet: on a {} the modules \
                 are {}",
                a.target,
                IMAGE_MODULES.join(", ")
            );
        }
    }
    Ok(m)
}

/// `init`'s plan: pure. `set_text` is the set followed, as written.
pub fn init_plan(
    a: &StudioAnswers,
    set_text: &str,
    home: &Path,
    console_toml: &Path,
    existing: &Existing,
) -> Result<Vec<InitAction>> {
    let set = StudioSet::parse(set_text)?;
    let problems = check_set(&set);
    if !problems.is_empty() {
        bail!(
            "the set {} is not valid:\n  {}",
            set.set,
            problems.join("\n  ")
        );
    }
    check_answers(a)?;
    let offered = set.modules();
    let remote = a.target != "laptop";
    let modules = choose_modules(a, &set, &offered, remote)?;
    if remote {
        return remote_plan(a, set_text, &set, modules, home, existing);
    }
    let with_bi = modules.iter().any(|m| m == "bi");
    let bi = if with_bi {
        let c = &set.components[&offered["bi"]];
        if c.image.is_empty() {
            bail!("the set's `bi` component names no image");
        }
        let tag = home_tag(home);
        Some(BiInstall {
            image: c.image.clone(),
            port: a.bi_port,
            container: format!("ekos-studio-{tag}-superset"),
            volume: format!("ekos-studio-{tag}-superset-home"),
        })
    } else {
        None
    };
    let mode = if !a.console_mode.is_empty() {
        Some(a.console_mode.clone())
    } else if existing.console_mode.is_some() {
        existing.console_mode.clone()
    } else if a.target == "laptop" {
        Some("local".to_string())
    } else {
        None
    };
    let Some(mode) = mode else {
        bail!(
            "a server signs people in through a provider: run `ekos setup` for the console first, or answer \
             console_mode"
        );
    };
    let studio = StudioToml {
        set: set.set.clone(),
        modules,
        profile: a.profile.clone(),
        target: a.target.clone(),
        bi: bi.clone(),
    };
    let dir = studio_dir(home);
    let mut plan = vec![
        InitAction::WriteFile {
            path: dir.join("studio-set.toml"),
            text: set_text.to_string(),
        },
        InitAction::WriteFile {
            path: dir.join("studio.toml"),
            text: format!(
                "# EKOS Studio install (RFC 0320 §4.4), written by `ekos studio init`.\n{}",
                toml::to_string(&studio)?
            ),
        },
    ];
    let mut values = BTreeMap::new();
    if existing.console_mode.as_deref() != Some(mode.as_str()) {
        values.insert("mode".to_string(), toml::Value::String(mode));
    }
    if let Some(b) = &bi {
        for name in [PROXY_SECRET, SUPERSET_KEY] {
            if !existing.secrets.contains(name) {
                plan.push(InitAction::CreateSecret {
                    path: secrets_dir(home).join(name),
                });
            }
        }
        if !existing.superset_config || a.rewrite_superset_config {
            plan.push(InitAction::WriteFile {
                path: dir.join("superset_config.py"),
                text: SUPERSET_CONFIG.to_string(),
            });
        }
        values.insert("bi_url".to_string(), toml::Value::String(b.url()));
    }
    if !values.is_empty() {
        plan.push(InitAction::WriteConsoleConfig {
            path: console_toml.to_path_buf(),
            values,
        });
    }
    Ok(plan)
}

/// `init` for a server (the compose file) or a cluster (the Helm values): everything runs in images, so nothing of
/// this machine's console changes. The secrets are files for compose to mount, or for one Kubernetes Secret.
fn remote_plan(
    a: &StudioAnswers,
    set_text: &str,
    set: &StudioSet,
    modules: Vec<String>,
    home: &Path,
    existing: &Existing,
) -> Result<Vec<InitAction>> {
    use super::studio_deploy as deploy;
    let studio = StudioToml {
        set: set.set.clone(),
        modules,
        profile: a.profile.clone(),
        target: a.target.clone(),
        bi: None,
    };
    let dir = studio_dir(home);
    let (file, text, postgres_host) = if a.target == "server" {
        ("compose.yaml", deploy::compose(set)?, "postgres")
    } else {
        (
            "values-studio.yaml",
            deploy::helm_values(set)?,
            "ekos-postgres",
        )
    };
    let mut plan = vec![
        InitAction::WriteFile {
            path: dir.join("studio-set.toml"),
            text: set_text.to_string(),
        },
        InitAction::WriteFile {
            path: dir.join("studio.toml"),
            text: format!(
                "# EKOS Studio install (RFC 0320 §4.4), written by `ekos studio init`.\n{}",
                toml::to_string(&studio)?
            ),
        },
        InitAction::WriteFile {
            path: dir.join(file),
            text,
        },
        InitAction::WriteFile {
            path: dir.join("postgres-init.sql"),
            text: deploy::POSTGRES_INIT.to_string(),
        },
    ];
    if !existing.superset_config || a.rewrite_superset_config {
        plan.push(InitAction::WriteFile {
            path: dir.join("superset_config.py"),
            text: SUPERSET_CONFIG.to_string(),
        });
    }
    for name in [PROXY_SECRET, SUPERSET_KEY, deploy::POSTGRES_PASSWORD] {
        if !existing.secrets.contains(name) {
            plan.push(InitAction::CreateSecret {
                path: secrets_dir(home).join(name),
            });
        }
    }
    if !existing.secrets.contains(deploy::FLOW_STATE) {
        plan.push(InitAction::CreateFlowState {
            path: secrets_dir(home).join(deploy::FLOW_STATE),
            password: secrets_dir(home).join(deploy::POSTGRES_PASSWORD),
            host: postgres_host.to_string(),
        });
    }
    Ok(plan)
}

pub fn apply_init(plan: &[InitAction]) -> Result<Vec<super::setup::Step>> {
    let mut steps = vec![];
    for a in plan {
        let r = apply_one(a);
        let ok = r.is_ok();
        steps.push(super::setup::Step {
            action: a.describe(),
            ok,
            message: r.err().map(|e| format!("{e:#}")).unwrap_or_default(),
        });
        if !ok {
            break;
        }
    }
    Ok(steps)
}

fn apply_one(a: &InitAction) -> Result<()> {
    match a {
        InitAction::WriteFile { path, text } => {
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
            std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
        }
        InitAction::CreateFlowState {
            path,
            password,
            host,
        } => {
            if path.exists() {
                return Ok(());
            }
            let pw = std::fs::read_to_string(password)
                .with_context(|| format!("reading {}", password.display()))?;
            write_private(path, &super::studio_deploy::flow_state_url(host, pw.trim()))
        }
        InitAction::CreateSecret { path } => {
            if path.exists() {
                return Ok(());
            }
            let dir = path.parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(dir)?;
            restrict(dir, 0o700)?;
            use rand::RngCore;
            let mut bytes = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut bytes);
            let value: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            write_private(path, &value)
        }
        InitAction::WriteConsoleConfig { path, values } => {
            super::setup::write_console_toml(path, values)
        }
    }
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}
#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, value: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(value.as_bytes())?;
    Ok(())
}
#[cfg(not(unix))]
fn write_private(path: &Path, value: &str) -> Result<()> {
    std::fs::write(path, value)?;
    Ok(())
}

// ── status ───────────────────────────────────────────────────────────────────────────────────────

/// What `status` and `up` read from the machine.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub console_up: bool,
    /// The modules the running binary's pages serve, plus the core's own (`sources`, `govern`).
    pub served: BTreeSet<String>,
    /// Superset's `/bi/health` answered 200; None without a BI module.
    pub bi_up: Option<bool>,
    /// The console's `bi_url` is the install's Superset.
    pub bi_wired: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModuleRow {
    pub module: String,
    pub component: String,
    pub version: String,
    pub healthy: bool,
    pub reason: String,
}

/// Per module of the install: its component and version from the set, and whether it runs. Pure.
pub fn module_rows(studio: &StudioToml, set: &StudioSet, f: &Facts) -> Vec<ModuleRow> {
    let by = set.modules();
    studio
        .modules
        .iter()
        .map(|m| {
            let component = by.get(m).cloned().unwrap_or_default();
            let version = set
                .components
                .get(&component)
                .map(|c| c.version.clone())
                .unwrap_or_default();
            let reason = if !f.console_up {
                "the console is not running".to_string()
            } else if m == "bi" {
                match f.bi_up {
                    Some(true) if f.bi_wired => String::new(),
                    Some(true) => {
                        "Superset runs, but the console's bi_url is not this install's".into()
                    }
                    _ => "Superset does not answer /bi/health".into(),
                }
            } else if f.served.contains(m) {
                String::new()
            } else {
                format!("the running binary has no {m} pages: install the {component} build")
            };
            ModuleRow {
                module: m.clone(),
                component,
                version,
                healthy: reason.is_empty(),
                reason,
            }
        })
        .collect()
}

// ── doctor ───────────────────────────────────────────────────────────────────────────────────────

/// What `doctor` reads from the machine. `None`: could not be measured (said so, never a pass).
#[derive(Debug, Clone, Default)]
pub struct DoctorFacts {
    /// `laptop`, `server` or `kubernetes`.
    pub target: String,
    /// Server: each compose service's published ports, from the compose file; None when it is missing.
    pub compose_ports: Option<BTreeMap<String, Vec<String>>>,
    pub compose_available: bool,
    /// The compose file or Helm values are where `init` wrote them.
    pub deploy_file: bool,
    pub set_problems: Vec<String>,
    pub published: bool,
    pub unpinned: Vec<String>,
    pub ekos_pin: String,
    pub binary_sha256: Option<String>,
    pub with_bi: bool,
    /// The image's repo digests (`docker image inspect`); None when docker is missing or the image is not pulled.
    pub image_digests: Option<Vec<String>>,
    pub image_digest_pin: String,
    pub docker: bool,
    pub console_port: u16,
    /// The port answers, and whether it is the console that does.
    pub console_port_bound: bool,
    pub console_answers: bool,
    pub bi_port: u16,
    pub bi_port_bound: bool,
    pub bi_answers: bool,
    pub memory_available_mib: Option<u64>,
    pub disk_free_mib: Option<u64>,
    /// Secret name → its file is private (0600 under a 0700 directory) or not.
    pub secrets: BTreeMap<String, bool>,
    pub console_bi_url: Option<String>,
    pub bi_url: String,
    /// Superset's port reached on a non-loopback address of this machine; None when there is none to try.
    pub superset_exposed: Option<bool>,
    pub superset_config: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub check: String,
    /// `ok`, `warn` or `fail`.
    pub level: String,
    pub detail: String,
}

fn check(name: &str, level: &str, detail: impl Into<String>) -> Check {
    Check {
        check: name.into(),
        level: level.into(),
        detail: detail.into(),
    }
}

/// The doctor's report. Pure: each check from the facts, a missing measurement a warning that says so.
pub fn doctor_checks(f: &DoctorFacts) -> Vec<Check> {
    let mut out = vec![];
    out.push(if f.set_problems.is_empty() {
        check("set", "ok", "well formed")
    } else {
        check("set", "fail", f.set_problems.join("; "))
    });
    out.push(match (f.published, f.unpinned.is_empty()) {
        (true, _) => check("set published", "ok", "the set passed its end-to-end run"),
        (false, true) => check(
            "set published",
            "warn",
            "a candidate set: every component pinned, not yet published",
        ),
        (false, false) => check(
            "set published",
            "warn",
            format!("a candidate set; not pinned yet: {}", f.unpinned.join(", ")),
        ),
    });
    out.push(match (&f.binary_sha256, is_hex64(&f.ekos_pin)) {
        (_, false) => check(
            "binary",
            "warn",
            "the set pins no checksum for this binary yet",
        ),
        (Some(s), true) if s.eq_ignore_ascii_case(&f.ekos_pin) => {
            check("binary", "ok", "matches the set's checksum")
        }
        (Some(s), true) => check(
            "binary",
            "fail",
            format!("checksum {s} is not the set's {}", f.ekos_pin),
        ),
        (None, true) => check("binary", "warn", "could not read the running binary"),
    });
    out.push(port_check(
        "console port",
        f.console_port,
        f.console_port_bound,
        f.console_answers,
        "the console",
    ));
    if let Some(m) = f.memory_available_mib {
        let want = if f.with_bi { 4096 } else { 1024 };
        out.push(if m >= want {
            check("memory", "ok", format!("{m} MiB available"))
        } else {
            check(
                "memory",
                "warn",
                format!("{m} MiB available; {want} MiB recommended"),
            )
        });
    } else {
        out.push(check("memory", "warn", "not measured on this system"));
    }
    if let Some(d) = f.disk_free_mib {
        out.push(if d >= 5120 {
            check("disk", "ok", format!("{d} MiB free in the home"))
        } else {
            check(
                "disk",
                "warn",
                format!("{d} MiB free in the home; 5120 MiB recommended"),
            )
        });
    } else {
        out.push(check("disk", "warn", "not measured on this system"));
    }
    if f.target == "laptop" || f.target.is_empty() {
        if f.with_bi {
            bi_checks(f, &mut out);
        }
    } else {
        remote_checks(f, &mut out);
    }
    out
}

/// A server or a cluster: the secrets the images read, the deployment file, and — for compose — that only the
/// console is published, on loopback (§4.2: Superset and PostgreSQL stay on the compose network).
fn remote_checks(f: &DoctorFacts, out: &mut Vec<Check>) {
    for name in super::studio_deploy::SERVER_SECRETS {
        out.push(secret_check(f, name));
    }
    let file = if f.target == "server" {
        "compose.yaml"
    } else {
        "values-studio.yaml"
    };
    out.push(if f.deploy_file {
        check("deploy file", "ok", format!("{file} is in place"))
    } else {
        check(
            "deploy file",
            "fail",
            format!("no {file}: run `ekos studio init --target {}`", f.target),
        )
    });
    if f.target != "server" {
        return;
    }
    out.push(if f.compose_available {
        check("docker compose", "ok", "available")
    } else {
        check(
            "docker compose",
            "fail",
            "install Docker with the compose plugin",
        )
    });
    let Some(ports) = &f.compose_ports else {
        return;
    };
    let wrong: Vec<String> = ports
        .iter()
        .flat_map(|(svc, ports)| {
            ports
                .iter()
                .filter(move |p| svc != "console" || !p.starts_with("127.0.0.1:"))
                .map(move |p| format!("{svc} {p}"))
        })
        .collect();
    out.push(if wrong.is_empty() {
        check(
            "superset not exposed",
            "ok",
            "only the console is published, on loopback",
        )
    } else {
        check(
            "superset not exposed",
            "fail",
            format!(
                "published beyond the console's loopback port: {}",
                wrong.join(", ")
            ),
        )
    });
}

fn secret_check(f: &DoctorFacts, name: &str) -> Check {
    match f.secrets.get(name) {
        Some(true) => check(
            &format!("secret {name}"),
            "ok",
            "present, readable by this user only",
        ),
        Some(false) => check(
            &format!("secret {name}"),
            "fail",
            "readable by others: chmod 600 (directory 700)",
        ),
        None => check(
            &format!("secret {name}"),
            "fail",
            "missing: run `ekos studio init`",
        ),
    }
}

fn port_check(name: &str, port: u16, bound: bool, answers: bool, what: &str) -> Check {
    match (bound, answers) {
        (_, true) => check(name, "ok", format!("{port}: {what} answers")),
        (false, false) => check(name, "ok", format!("{port}: free")),
        (true, false) => check(
            name,
            "fail",
            format!("{port}: taken by something that is not {what}"),
        ),
    }
}

fn bi_checks(f: &DoctorFacts, out: &mut Vec<Check>) {
    out.push(if f.docker {
        check("docker", "ok", "available")
    } else {
        check(
            "docker",
            "fail",
            "Superset runs as a container: install Docker, or init without the bi module",
        )
    });
    out.push(match (&f.image_digests, f.image_digest_pin.as_str()) {
        (None, _) => check(
            "superset image",
            "warn",
            "not pulled yet (`ekos studio up` pulls it)",
        ),
        (Some(_), "") => check("superset image", "warn", "the set pins no digest"),
        (Some(d), pin) if d.iter().any(|x| x.ends_with(&format!("@{pin}"))) => {
            check("superset image", "ok", "matches the set's digest")
        }
        (Some(d), pin) => check(
            "superset image",
            "fail",
            format!("{} is not the set's {pin}", d.join(", ")),
        ),
    });
    out.push(port_check(
        "superset port",
        f.bi_port,
        f.bi_port_bound,
        f.bi_answers,
        "Superset",
    ));
    for name in [PROXY_SECRET, SUPERSET_KEY] {
        out.push(secret_check(f, name));
    }
    out.push(match &f.console_bi_url {
        Some(u) if u == &f.bi_url => {
            check("identity", "ok", format!("the console proxies /bi/ to {u}"))
        }
        Some(u) => check(
            "identity",
            "fail",
            format!("the console's bi_url is {u}, not {}", f.bi_url),
        ),
        None => check(
            "identity",
            "fail",
            "the console has no bi_url: run `ekos studio init`",
        ),
    });
    // §4.2: the trust in X-EKOS-User holds only while Superset is unreachable except through the console.
    out.push(match f.superset_exposed {
        Some(false) => check(
            "superset not exposed",
            "ok",
            "not reachable on this machine's other addresses",
        ),
        Some(true) => check(
            "superset not exposed",
            "fail",
            "reachable from outside loopback: bind it to 127.0.0.1",
        ),
        None => check(
            "superset not exposed",
            "warn",
            "not checked: Superset is not running, or this machine has no other address",
        ),
    });
    out.push(match &f.superset_config {
        None => check(
            "cookies",
            "fail",
            "no superset_config.py: run `ekos studio init`",
        ),
        Some(text) => {
            let has = |k: &str, v: &str| {
                text.lines().any(|l| {
                    let l = l.split('#').next().unwrap_or("").replace(' ', "");
                    l == format!("{k}=\"{v}\"") || l == format!("{k}='{v}'")
                })
            };
            if has("SESSION_COOKIE_NAME", "ekos_bi_session") && has("SESSION_COOKIE_PATH", "/bi") {
                check(
                    "cookies",
                    "ok",
                    "Superset's cookie is ekos_bi_session on /bi",
                )
            } else {
                check(
                    "cookies",
                    "fail",
                    "SESSION_COOKIE_NAME / SESSION_COOKIE_PATH would meet the console's session",
                )
            }
        }
    });
}

// ── effects ──────────────────────────────────────────────────────────────────────────────────────

/// What `up`, `status` and `doctor` do outside their files. Tests replace it.
pub trait StudioEffects {
    /// Run `docker` with `args`; `env` holds the variables its child is given (secrets go here, never in `args`).
    fn docker(&self, args: &[String], env: &[(String, String)]) -> Result<String>;
    fn start_console(&self, home: &Path) -> Result<()>;
    /// Stop the console once its runs in progress have finished (a known position, RFC 0320 §4.6 step 3).
    fn stop_console(&self, home: &Path) -> Result<()>;
    /// Stop the console only when no run is in progress (RFC 0261 §2.3); whether it stopped.
    fn stop_console_if_idle(&self, home: &Path) -> Result<bool>;
    fn http_ok(&self, host: &str, port: u16, path: &str) -> bool;
    fn sleep(&self, d: Duration);
}

pub struct RealStudio;

impl StudioEffects for RealStudio {
    fn docker(&self, args: &[String], env: &[(String, String)]) -> Result<String> {
        let out = std::process::Command::new("docker")
            .args(args)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .output()
            .context("running docker")?;
        if !out.status.success() {
            bail!(
                "docker {}: {}",
                args.first().map(String::as_str).unwrap_or(""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
    fn start_console(&self, home: &Path) -> Result<()> {
        super::console::start_reporting(home, &|m| eprintln!("{m}"))
    }
    fn stop_console(&self, home: &Path) -> Result<()> {
        super::console::stop_console(home, super::console::StopMode::Wait).map(|_| ())
    }
    fn stop_console_if_idle(&self, home: &Path) -> Result<bool> {
        super::console::stop_console(home, super::console::StopMode::Ask).map(|o| o.stopped)
    }
    fn http_ok(&self, host: &str, port: u16, path: &str) -> bool {
        super::console::http_ok(host, port, path)
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// The `docker run` arguments for the install's Superset: loopback only, its configuration read-only, its
/// secrets named (the values come from the child's environment).
pub fn docker_run_args(bi: &BiInstall, config: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "run",
        "-d",
        "--name",
        &bi.container,
        "--network",
        "host",
        "--memory",
        SUPERSET_MEMORY,
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    for e in [
        "SUPERSET_BIND_ADDRESS=127.0.0.1".to_string(),
        format!("SUPERSET_PORT={}", bi.port),
        "SUPERSET_APP_ROOT=/bi".to_string(),
        "SUPERSET_CONFIG_PATH=/app/pythonpath/superset_config.py".to_string(),
        SUPERSET_KEY.to_string(),
        "EKOS_BI_PROXY_SECRET".to_string(),
    ] {
        a.push("-e".into());
        a.push(e);
    }
    a.push("-v".into());
    a.push(format!(
        "{}:/app/pythonpath/superset_config.py:ro",
        config.display()
    ));
    a.push("-v".into());
    a.push(format!("{}:/app/superset_home", bi.volume));
    a.push(bi.image.clone());
    a
}

/// `up`: start what is not running, initialise a new Superset, then wait for every module. Returns the rows.
pub fn up(
    home: &Path,
    served: &BTreeSet<String>,
    fx: &dyn StudioEffects,
    wait: Duration,
) -> Result<(String, Vec<ModuleRow>)> {
    let (studio, set) = read_install(home)?;
    let conf = console_conf(home, &studio)?;
    match studio.target.as_str() {
        "kubernetes" => bail!(
            "a cluster is installed by Helm, not by `up`:\n  kubectl create secret generic ekos-studio --from-file={}\n  \
             helm install ekos deploy/helm/ekos -f {}",
            secrets_dir(home).display(),
            studio_dir(home).join("values-studio.yaml").display()
        ),
        "server" => {
            fx.docker(&compose_args(home, &["up", "-d", "--wait"]), &[])
                .context("docker compose up")?;
        }
        _ => {
            // RFC 0320 §4.7: a laptop without a container runtime gets Studio without BI, a valid install. The
            // module rows then say Superset does not answer; the console still starts.
            if let Some(bi) = &studio.bi
                && let Err(e) = start_superset(home, bi, fx)
            {
                eprintln!("Superset did not start ({e:#}); Studio runs without BI");
            }
            if !fx.http_ok(&conf.host, conf.port, "/api/health") {
                fx.start_console(home)?;
            }
        }
    }
    let deadline = Instant::now() + wait;
    loop {
        let facts = facts(home, &studio, &conf, served, fx);
        let rows = module_rows(&studio, &set, &facts);
        if rows.iter().all(|r| r.healthy) || Instant::now() >= deadline {
            return Ok((super::console::url(&conf), rows));
        }
        fx.sleep(Duration::from_secs(3));
    }
}

pub(crate) fn start_superset(home: &Path, bi: &BiInstall, fx: &dyn StudioEffects) -> Result<()> {
    let state = fx
        .docker(
            &[
                "container".into(),
                "inspect".into(),
                "-f".into(),
                "{{.State.Running}}".into(),
                bi.container.clone(),
            ],
            &[],
        )
        .ok()
        .map(|s| s.trim().to_string());
    match state.as_deref() {
        Some("true") => Ok(()),
        Some(_) => fx
            .docker(&["start".into(), bi.container.clone()], &[])
            .map(|_| ()),
        None => {
            let secrets: BTreeMap<String, String> = read_secrets(home).into_iter().collect();
            let get = |n: &str| {
                secrets
                    .get(n)
                    .cloned()
                    .with_context(|| format!("the secret {n} is missing: run `ekos studio init`"))
            };
            let env = vec![
                (SUPERSET_KEY.to_string(), get(SUPERSET_KEY)?),
                ("EKOS_BI_PROXY_SECRET".to_string(), get(PROXY_SECRET)?),
            ];
            fx.docker(
                &docker_run_args(bi, &studio_dir(home).join("superset_config.py")),
                &env,
            )?;
            // A new metadata database: create its tables and Superset's roles. Both are idempotent.
            for cmd in [["superset", "db", "upgrade"], ["superset", "init", ""]] {
                let mut a = vec!["exec".to_string(), bi.container.clone()];
                a.extend(
                    cmd.iter()
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string),
                );
                fx.docker(&a, &[])
                    .with_context(|| format!("initialising Superset ({})", cmd.join(" ").trim()))?;
            }
            Ok(())
        }
    }
}

/// Where the install's console answers: this home's console on a laptop; the compose file's published port on a
/// server (`EKOS_PORT`, default 8000).
pub fn console_conf(home: &Path, studio: &StudioToml) -> Result<super::console::ServerConf> {
    if studio.target == "server" {
        let port = env_of("EKOS_PORT")
            .and_then(|p| p.parse().ok())
            .unwrap_or(8000);
        return Ok(super::console::ServerConf {
            mode: "team".into(),
            host: "127.0.0.1".into(),
            port,
        });
    }
    super::console::server_conf(home, &env_of)
}

/// `down`: stop the console when no run is in progress, then Superset (a laptop's container, or the compose
/// services). Returns whether everything stopped; with a run in progress nothing is stopped.
pub fn down(home: &Path, fx: &dyn StudioEffects) -> Result<bool> {
    let (studio, _) = read_install(home)?;
    if studio.target == "server" {
        fx.docker(&compose_args(home, &["stop"]), &[])?;
        return Ok(true);
    }
    if !fx.stop_console_if_idle(home)? {
        return Ok(false);
    }
    if let Some(bi) = &studio.bi {
        let _ = fx.docker(&["stop".to_string(), bi.container.clone()], &[]);
    }
    Ok(true)
}

/// `docker compose -f <studio>/compose.yaml …`.
pub fn compose_args(home: &Path, rest: &[&str]) -> Vec<String> {
    let mut a = vec![
        "compose".to_string(),
        "-f".to_string(),
        studio_dir(home).join("compose.yaml").display().to_string(),
    ];
    a.extend(rest.iter().map(ToString::to_string));
    a
}

/// The health of one compose service from `docker compose ps --format json` (one object per line, or an array on
/// older releases): `Some(true)` when it is `healthy`.
pub fn compose_healthy(ps: &str, service: &str) -> Option<bool> {
    let rows: Vec<serde_json::Value> = match serde_json::from_str::<serde_json::Value>(ps.trim()) {
        Ok(serde_json::Value::Array(a)) => a,
        Ok(v) => vec![v],
        Err(_) => ps
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect(),
    };
    rows.iter()
        .find(|r| r.get("Service").and_then(serde_json::Value::as_str) == Some(service))
        .map(|r| r.get("Health").and_then(serde_json::Value::as_str) == Some("healthy"))
}

pub fn facts(
    home: &Path,
    studio: &StudioToml,
    conf: &super::console::ServerConf,
    served: &BTreeSet<String>,
    fx: &dyn StudioEffects,
) -> Facts {
    if studio.target == "server" {
        // The images serve the core's modules; the compose file wires the console to Superset itself.
        let ps = fx
            .docker(&compose_args(home, &["ps", "--format", "json"]), &[])
            .unwrap_or_default();
        return Facts {
            console_up: fx.http_ok(&conf.host, conf.port, "/api/health"),
            served: ["sources", "govern"]
                .iter()
                .map(ToString::to_string)
                .collect(),
            bi_up: Some(compose_healthy(&ps, "superset") == Some(true)),
            bi_wired: true,
        };
    }
    let bi_url = console_bi_url(home);
    Facts {
        console_up: fx.http_ok(&conf.host, conf.port, "/api/health"),
        served: served.clone(),
        bi_up: studio
            .bi
            .as_ref()
            .map(|b| fx.http_ok("127.0.0.1", b.port, "/bi/health")),
        bi_wired: studio
            .bi
            .as_ref()
            .is_some_and(|b| bi_url.as_deref() == Some(b.url().as_str())),
    }
}

/// The console's `bi_url`: its environment, else `console.toml`.
pub fn console_bi_url(home: &Path) -> Option<String> {
    if let Ok(v) = std::env::var("EKOS_CONSOLE_BI_URL")
        && !v.is_empty()
    {
        return Some(v);
    }
    let path = super::console::config_file(home, &|k| std::env::var(k).ok());
    let t: toml::Value = toml::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    t.get("bi_url")
        .and_then(toml::Value::as_str)
        .map(str::to_string)
}

/// The modules a binary serves: the core's own and those its extensions' pages sit in.
pub fn served_modules(ext: &crate::extension::Extensions) -> BTreeSet<String> {
    let mut s: BTreeSet<String> = ["sources", "govern"]
        .iter()
        .map(ToString::to_string)
        .collect();
    for e in ext.iter() {
        for p in e.console_pages() {
            if !p.module.is_empty() {
                s.insert(p.module.to_string());
            }
        }
    }
    s
}

// ── the commands ─────────────────────────────────────────────────────────────────────────────────

fn env_of(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

/// `ekos studio init`.
pub fn run_init(
    home: &Path,
    answers: &StudioAnswers,
    set_file: Option<&Path>,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    let set_text = match set_file {
        Some(p) => {
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?
        }
        None => BUILT_IN_SET.to_string(),
    };
    let console_toml = super::console::config_file(home, &env_of);
    let console_mode = std::fs::read_to_string(&console_toml)
        .ok()
        .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
        .and_then(|v| {
            v.get("mode")
                .and_then(toml::Value::as_str)
                .map(str::to_string)
        });
    let existing = Existing {
        secrets: read_secrets(home).into_iter().map(|(k, _)| k).collect(),
        console_mode,
        superset_config: studio_dir(home).join("superset_config.py").exists(),
    };
    let plan = init_plan(answers, &set_text, home, &console_toml, &existing)?;
    if dry_run {
        if json {
            println!(
                "{}",
                serde_json::json!({ "plan": plan.iter().map(InitAction::describe).collect::<Vec<_>>() })
            );
        } else {
            for a in &plan {
                println!("would {}", a.describe());
            }
        }
        return Ok(());
    }
    let steps = apply_init(&plan)?;
    let ok = steps.iter().all(|s| s.ok);
    if json {
        println!("{}", serde_json::json!({ "ok": ok, "steps": steps }));
    } else {
        for s in &steps {
            println!(
                "{} {}{}",
                if s.ok { "✓" } else { "✗" },
                s.action,
                if s.message.is_empty() {
                    String::new()
                } else {
                    format!(": {}", s.message)
                }
            );
        }
        if ok {
            println!("Next: `ekos studio doctor`, then `ekos studio up`.");
        }
    }
    if !ok {
        bail!("ekos studio init stopped at the first failure");
    }
    Ok(())
}

fn print_rows(address: &str, rows: &[ModuleRow]) {
    println!("{address}");
    for r in rows {
        println!(
            "  {} {:<10} {:<15} {:<14} {}",
            if r.healthy { "✓" } else { "✗" },
            r.module,
            r.component,
            r.version,
            r.reason
        );
    }
}

/// `ekos studio up`.
pub fn run_up(home: &Path, served: &BTreeSet<String>, wait_secs: u64, json: bool) -> Result<()> {
    let (address, rows) = up(home, served, &RealStudio, Duration::from_secs(wait_secs))?;
    let healthy = rows.iter().all(|r| r.healthy);
    if json {
        println!(
            "{}",
            serde_json::json!({ "address": address, "healthy": healthy, "modules": rows })
        );
    } else {
        print_rows(&address, &rows);
    }
    if !healthy {
        bail!("not every module is healthy after {wait_secs} s (see `ekos studio doctor`)");
    }
    Ok(())
}

/// `ekos studio down`.
pub fn run_down(home: &Path, json: bool) -> Result<()> {
    let stopped = down(home, &RealStudio)?;
    if json {
        println!("{}", serde_json::json!({ "stopped": stopped }));
    } else if stopped {
        println!("Studio stopped.");
    } else {
        println!(
            "A run is in progress: the console and Superset keep running (`ekos console stop --wait`)."
        );
    }
    Ok(())
}

/// `ekos studio status`.
pub fn run_status(home: &Path, served: &BTreeSet<String>, json: bool) -> Result<()> {
    let (studio, set) = read_install(home)?;
    if studio.target == "kubernetes" {
        bail!(
            "a cluster's modules are its pods: `kubectl get pods -l app.kubernetes.io/instance=ekos`, `helm status ekos`"
        );
    }
    let conf = console_conf(home, &studio)?;
    let rows = module_rows(
        &studio,
        &set,
        &facts(home, &studio, &conf, served, &RealStudio),
    );
    let address = super::console::url(&conf);
    if json {
        println!(
            "{}",
            serde_json::json!({
                "set": set.set, "published": set.published, "target": studio.target, "profile": studio.profile,
                "address": address, "healthy": rows.iter().all(|r| r.healthy), "modules": rows,
                "last_run": last_run(home),
            })
        );
    } else {
        println!(
            "Studio set {}{} · {} · {} profile",
            set.set,
            if set.published { "" } else { " (candidate)" },
            studio.target,
            studio.profile
        );
        print_rows(&address, &rows);
        if let Some(r) = last_run(home) {
            println!("last run: {r}");
        }
    }
    Ok(())
}

/// The newest run log of any project in the home (RFC 0220), as `<project>: <file>`.
fn last_run(home: &Path) -> Option<String> {
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for tenant in std::fs::read_dir(home.join("data")).ok()?.flatten() {
        for project in std::fs::read_dir(tenant.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            for f in std::fs::read_dir(project.path().join("state").join("runs"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let Some(m) = f
                    .metadata()
                    .ok()
                    .as_ref()
                    .map(std::fs::Metadata::modified)
                    .and_then(Result::ok)
                else {
                    continue;
                };
                if best.as_ref().is_none_or(|(t, _)| m > *t) {
                    best = Some((
                        m,
                        format!(
                            "{}: {}",
                            project.file_name().to_string_lossy(),
                            f.file_name().to_string_lossy()
                        ),
                    ));
                }
            }
        }
    }
    best.map(|(_, s)| s)
}

/// `ekos studio doctor`: fails when any check fails.
pub fn run_doctor(home: &Path, json: bool) -> Result<()> {
    let checks = doctor_checks(&doctor_facts(home, &RealStudio)?);
    let failed = checks.iter().filter(|c| c.level == "fail").count();
    if json {
        println!(
            "{}",
            serde_json::json!({ "ok": failed == 0, "checks": checks })
        );
    } else {
        for c in &checks {
            let mark = match c.level.as_str() {
                "ok" => "✓",
                "warn" => "!",
                _ => "✗",
            };
            println!("{mark} {:<24} {}", c.check, c.detail);
        }
    }
    if failed > 0 {
        bail!("{failed} check(s) failed");
    }
    Ok(())
}

/// Each compose service's `ports`, as written.
pub fn compose_ports(text: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let doc: serde_yaml::Value = serde_yaml::from_str(text).ok()?;
    let mut out = BTreeMap::new();
    for (name, svc) in doc.get("services")?.as_mapping()? {
        let ports: Vec<String> = svc
            .get("ports")
            .and_then(serde_yaml::Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(str::to_string))
            .collect();
        out.insert(name.as_str()?.to_string(), ports);
    }
    Some(out)
}

fn port_bound(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(500),
    )
    .is_ok()
}

/// This machine's address on its default route, if it has one other than loopback.
fn outward_address() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // A UDP connect sends nothing: it only picks the route (192.0.2.1 is TEST-NET-1, never routed anywhere).
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

fn memory_available_mib() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib: u64 = text
        .lines()
        .find(|l| l.starts_with("MemAvailable:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kib / 1024)
}

fn disk_free_mib(path: &Path) -> Option<u64> {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kib: u64 = text
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(kib / 1024)
}

fn file_sha256(path: &Path) -> Option<String> {
    use sha2::Digest;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = sha2::Sha256::new();
    std::io::copy(&mut f, &mut h).ok()?;
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(unix)]
fn private(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| {
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o077)
            .unwrap_or(1)
    };
    mode(path) == 0 && path.parent().is_some_and(|d| mode(d) == 0)
}
#[cfg(not(unix))]
fn private(_: &Path) -> bool {
    true
}

pub fn doctor_facts(home: &Path, fx: &dyn StudioEffects) -> Result<DoctorFacts> {
    let (studio, set) = read_install(home)?;
    let conf = console_conf(home, &studio)?;
    let by = set.modules();
    let ekos = set.components.get("ekos").cloned().unwrap_or_default();
    let bi_component = by
        .get("bi")
        .and_then(|c| set.components.get(c))
        .cloned()
        .unwrap_or_default();
    let exe = super::console::program_exe().ok();
    let mut f = DoctorFacts {
        set_problems: check_set(&set),
        published: set.published,
        unpinned: set.unpinned(),
        ekos_pin: ekos.checksum_for(host_target()).to_string(),
        binary_sha256: exe.as_deref().and_then(file_sha256),
        with_bi: studio.bi.is_some(),
        console_port: conf.port,
        console_port_bound: port_bound(conf.port),
        console_answers: fx.http_ok(&conf.host, conf.port, "/api/health"),
        memory_available_mib: memory_available_mib(),
        disk_free_mib: disk_free_mib(home),
        console_bi_url: console_bi_url(home),
        image_digest_pin: bi_component.digest,
        target: studio.target.clone(),
        ..Default::default()
    };
    if studio.target != "laptop" {
        for name in super::studio_deploy::SERVER_SECRETS {
            let p = secrets_dir(home).join(name);
            if p.is_file() {
                f.secrets.insert((*name).to_string(), private(&p));
            }
        }
        let file = studio_dir(home).join(if studio.target == "server" {
            "compose.yaml"
        } else {
            "values-studio.yaml"
        });
        f.deploy_file = file.is_file();
        if studio.target == "server" {
            f.compose_available = fx
                .docker(&["compose".into(), "version".into()], &[])
                .is_ok();
            f.compose_ports = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| compose_ports(&t));
        }
        return Ok(f);
    }
    if let Some(bi) = &studio.bi {
        f.docker = fx
            .docker(
                &[
                    "version".into(),
                    "--format".into(),
                    "{{.Server.Version}}".into(),
                ],
                &[],
            )
            .is_ok();
        f.image_digests = fx
            .docker(
                &[
                    "image".into(),
                    "inspect".into(),
                    "--format".into(),
                    "{{json .RepoDigests}}".into(),
                    bi.image.clone(),
                ],
                &[],
            )
            .ok()
            .and_then(|t| serde_json::from_str(t.trim()).ok());
        f.bi_port = bi.port;
        f.bi_port_bound = port_bound(bi.port);
        f.bi_answers = fx.http_ok("127.0.0.1", bi.port, "/bi/health");
        f.bi_url = bi.url();
        for name in [PROXY_SECRET, SUPERSET_KEY] {
            let p = secrets_dir(home).join(name);
            if p.is_file() {
                f.secrets.insert(name.to_string(), private(&p));
            }
        }
        f.superset_exposed = match outward_address() {
            Some(ip) if f.bi_answers => Some(
                std::net::TcpStream::connect_timeout(
                    &std::net::SocketAddr::new(ip, bi.port),
                    Duration::from_secs(1),
                )
                .is_ok(),
            ),
            _ => None,
        };
        f.superset_config =
            std::fs::read_to_string(studio_dir(home).join("superset_config.py")).ok();
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A doctor case: the check's name and the change to the facts that must fail it.
    type Case = (String, Box<dyn Fn(&mut DoctorFacts)>);
    /// A recorded `docker` call: its arguments and the environment its child got.
    type Call = (Vec<String>, Vec<(String, String)>);

    fn set() -> StudioSet {
        StudioSet::parse(BUILT_IN_SET).unwrap()
    }

    #[test]
    fn the_built_in_set_is_well_formed_and_says_what_is_not_pinned() {
        let s = set();
        assert!(check_set(&s).is_empty(), "{:?}", check_set(&s));
        assert!(!s.published);
        assert_eq!(s.modules().get("bi").map(String::as_str), Some("superset"));
        assert_eq!(
            s.modules().len(),
            crate::extension::MODULES.len(),
            "every module has a component"
        );
        let open = s.unpinned();
        assert!(
            !open.contains(&"superset".to_string()),
            "the image is pinned by digest"
        );
        assert!(
            open.contains(&"ekos".to_string()),
            "its binary's checksum comes with the release"
        );
        assert!(!open.contains(&"postgres".to_string()));
        let sup = &s.components["superset"];
        assert_eq!(sup.pinned_image(), format!("{}@{}", sup.image, sup.digest));
    }

    #[test]
    fn a_binary_is_pinned_by_one_checksum_or_by_one_per_target() {
        let sum = "ab".repeat(32);
        let mut s = set();
        let ekos = s.components.get_mut("ekos").unwrap();
        ekos.digest = format!("sha256:{sum}");
        assert!(s.unpinned().contains(&"ekos".to_string()));

        let ekos = s.components.get_mut("ekos").unwrap();
        ekos.sha256_targets
            .insert("x86_64-unknown-linux-gnu".into(), sum.clone());
        ekos.sha256_targets
            .insert("aarch64-apple-darwin".into(), "cd".repeat(32));
        assert!(check_set(&s).is_empty(), "{:?}", check_set(&s));
        assert!(!s.unpinned().contains(&"ekos".to_string()));
        let ekos = &s.components["ekos"];
        assert_eq!(ekos.checksum_for("x86_64-unknown-linux-gnu"), sum);
        assert_eq!(ekos.checksum_for("aarch64-apple-darwin"), "cd".repeat(32));
        assert_eq!(
            ekos.checksum_for("x86_64-pc-windows-msvc"),
            "",
            "a target the set does not list is not pinned"
        );

        // The text form, and that a set without the table reads and writes as before.
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("[components.ekos.sha256_targets]"), "{text}");
        assert_eq!(StudioSet::parse(&text).unwrap(), s);
        assert!(!toml::to_string(&set()).unwrap().contains("sha256_targets"));

        let ekos = s.components.get_mut("ekos").unwrap();
        ekos.sha256_targets
            .insert("riscv64-linux".into(), "x".into());
        s.components
            .get_mut("superset")
            .unwrap()
            .sha256_targets
            .insert("x86_64-unknown-linux-gnu".into(), sum);
        let p = check_set(&s).join("\n");
        for want in [
            "`riscv64-linux` is not a release target",
            "the checksum for riscv64-linux is not 64 hex digits",
            "superset: `sha256_targets` pins a binary",
        ] {
            assert!(p.contains(want), "{want} missing in:\n{p}");
        }
        assert!(s.unpinned().contains(&"ekos".to_string()));
    }

    #[test]
    fn this_build_is_a_release_target_or_names_none() {
        let t = host_target();
        assert!(t.is_empty() || RELEASE_TARGETS.contains(&t), "{t}");
        #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
        assert_eq!(t, "x86_64-unknown-linux-gnu");
    }

    #[test]
    fn a_bad_set_is_refused_with_every_reason() {
        let mut s = set();
        s.set = "bad name".into();
        s.published = true;
        s.migrations = vec!["catalog".into(), "console".into(), "nope".into()];
        s.upgrade_from = vec!["a".into(), "b".into(), "c".into()];
        s.components
            .get_mut("ekos-cdc")
            .unwrap()
            .modules
            .push("bi".into());
        s.components.get_mut("superset").unwrap().sha256 = "x".into();
        let p = check_set(&s).join("\n");
        for want in [
            "set name",
            "out of order",
            "migration `nope`",
            "at most the two",
            "provided by both",
            "`sha256` pins a binary",
            "published, but not pinned",
        ] {
            assert!(p.contains(want), "{want} missing in:\n{p}");
        }
    }

    #[test]
    fn init_plans_the_install_files_secrets_and_the_consoles_bi_url() {
        let home = Path::new("/h");
        let plan = init_plan(
            &StudioAnswers::default(),
            BUILT_IN_SET,
            home,
            &home.join("control/console.toml"),
            &Existing::default(),
        )
        .unwrap();
        let kinds: Vec<String> = plan.iter().map(InitAction::describe).collect();
        assert_eq!(kinds.len(), 6, "{kinds:#?}");
        let InitAction::WriteFile { text, .. } = &plan[1] else {
            panic!()
        };
        let st: StudioToml = toml::from_str(text).unwrap();
        assert_eq!(st.modules.len(), 6, "every module of the set by default");
        let bi = st.bi.unwrap();
        assert!(bi.container.starts_with("ekos-studio-") && bi.container.ends_with("-superset"));
        let InitAction::WriteConsoleConfig { values, .. } = plan.last().unwrap() else {
            panic!()
        };
        assert_eq!(values["bi_url"].as_str(), Some("http://127.0.0.1:58088"));
        assert_eq!(
            values["mode"].as_str(),
            Some("local"),
            "a laptop's console signs in locally"
        );

        // Again, with everything there: secrets and the edited Superset config are kept, the mode left alone.
        let existing = Existing {
            secrets: [PROXY_SECRET, SUPERSET_KEY]
                .iter()
                .map(ToString::to_string)
                .collect(),
            console_mode: Some("team".into()),
            superset_config: true,
        };
        let again = init_plan(
            &StudioAnswers::default(),
            BUILT_IN_SET,
            home,
            &home.join("c.toml"),
            &existing,
        )
        .unwrap();
        assert!(
            !again
                .iter()
                .any(|a| matches!(a, InitAction::CreateSecret { .. }))
        );
        assert!(
            !again
                .iter()
                .any(|a| a.describe().contains("superset_config.py"))
        );
        let InitAction::WriteConsoleConfig { values, .. } = again.last().unwrap() else {
            panic!()
        };
        assert!(!values.contains_key("mode"));
    }

    #[test]
    fn init_refuses_what_it_cannot_build_and_modules_the_set_lacks() {
        let home = Path::new("/h");
        let c = home.join("c.toml");
        let with = |f: &dyn Fn(&mut StudioAnswers)| {
            let mut a = StudioAnswers::default();
            f(&mut a);
            init_plan(&a, BUILT_IN_SET, home, &c, &Existing::default())
                .unwrap_err()
                .to_string()
        };
        assert!(with(&|a| a.target = "azure".into()).contains("not built yet"));
        assert!(with(&|a| a.target = "moon".into()).contains("one of"));
        assert!(with(&|a| a.profile = "spark".into()).contains("profile"));
        assert!(with(&|a| a.modules = vec!["reports".into()]).contains("not in the set"));
        assert!(
            with(&|a| {
                a.target = "server".into();
                a.modules = vec!["lakehouse".into()];
            })
            .contains("no image of it yet"),
            "a server serves only what the set's images serve"
        );
        // Without BI: no secrets, no Superset config, no bi_url.
        let a = StudioAnswers {
            modules: vec!["sources".into(), "govern".into()],
            ..Default::default()
        };
        let plan = init_plan(&a, BUILT_IN_SET, home, &c, &Existing::default()).unwrap();
        assert!(
            plan.iter()
                .all(|x| !matches!(x, InitAction::CreateSecret { .. }))
        );
        assert!(!plan.iter().any(|x| x.describe().contains("bi_url")));
    }

    #[test]
    fn a_module_is_healthy_only_when_it_runs_and_says_why_not() {
        let s = set();
        let st = StudioToml {
            set: s.set.clone(),
            modules: vec!["bi".into(), "capture".into(), "sources".into()],
            profile: "native".into(),
            target: "laptop".into(),
            bi: None,
        };
        let served: BTreeSet<String> = ["sources", "govern"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let down = module_rows(
            &st,
            &s,
            &Facts {
                served: served.clone(),
                ..Default::default()
            },
        );
        assert!(
            down.iter()
                .all(|r| r.reason == "the console is not running")
        );
        let f = Facts {
            console_up: true,
            served,
            bi_up: Some(true),
            bi_wired: false,
        };
        let rows = module_rows(&st, &s, &f);
        assert!(rows[0].reason.contains("bi_url"), "{:?}", rows[0]);
        assert!(
            rows[1].reason.contains("ekos-lakehouse build")
                || rows[1].reason.contains("ekos-cdc build")
        );
        assert!(rows[2].healthy);
        assert_eq!(rows[2].version, "1.10.0");
        let ok = module_rows(
            &st,
            &s,
            &Facts {
                bi_wired: true,
                ..f
            },
        );
        assert!(ok[0].healthy);
    }

    fn good_facts() -> DoctorFacts {
        DoctorFacts {
            with_bi: true,
            docker: true,
            image_digests: Some(vec!["ghcr.io/x@sha256:aa".into()]),
            image_digest_pin: "sha256:aa".into(),
            console_port: 8000,
            bi_port: 58088,
            memory_available_mib: Some(8000),
            disk_free_mib: Some(90000),
            secrets: [
                (PROXY_SECRET.to_string(), true),
                (SUPERSET_KEY.to_string(), true),
            ]
            .into(),
            console_bi_url: Some("http://127.0.0.1:58088".into()),
            bi_url: "http://127.0.0.1:58088".into(),
            superset_exposed: Some(false),
            superset_config: Some(SUPERSET_CONFIG.into()),
            ..Default::default()
        }
    }

    #[test]
    fn doctor_passes_a_sound_install_and_fails_each_unsafe_one() {
        let level = |f: &DoctorFacts, name: &str| {
            doctor_checks(f)
                .into_iter()
                .find(|c| c.check == name)
                .map(|c| c.level)
                .unwrap_or_default()
        };
        let g = good_facts();
        for c in doctor_checks(&g) {
            assert!(c.level != "fail", "{c:?}");
        }
        assert_eq!(level(&g, "superset not exposed"), "ok");
        assert_eq!(
            level(&g, "cookies"),
            "ok",
            "the shipped config passes its own check"
        );
        let cases: Vec<Case> = vec![
            (
                "superset not exposed".to_string(),
                Box::new(|f| f.superset_exposed = Some(true)),
            ),
            (
                "cookies".to_string(),
                Box::new(|f| f.superset_config = Some("SESSION_COOKIE_NAME = \"session\"".into())),
            ),
            (
                "identity".to_string(),
                Box::new(|f| f.console_bi_url = Some("http://elsewhere:1".into())),
            ),
            (
                "superset image".to_string(),
                Box::new(|f| f.image_digests = Some(vec!["x@sha256:bb".into()])),
            ),
            (
                "superset port".to_string(),
                Box::new(|f| f.bi_port_bound = true),
            ),
            ("docker".to_string(), Box::new(|f| f.docker = false)),
            (
                format!("secret {PROXY_SECRET}"),
                Box::new(|f| {
                    f.secrets.insert(PROXY_SECRET.into(), false);
                }),
            ),
        ];
        for (name, change) in cases {
            let mut f = good_facts();
            change(&mut f);
            assert_eq!(level(&f, &name), "fail", "{name}");
        }
        let mut f = good_facts();
        f.superset_exposed = None;
        f.memory_available_mib = None;
        assert_eq!(
            level(&f, "superset not exposed"),
            "warn",
            "not measured is never a pass"
        );
        assert_eq!(level(&f, "memory"), "warn");
        f.with_bi = false;
        assert!(
            !doctor_checks(&f).iter().any(|c| c.check == "cookies"),
            "no BI, no BI checks"
        );
    }

    struct Fake {
        calls: RefCell<Vec<Call>>,
        container: RefCell<Option<bool>>,
        console: RefCell<bool>,
    }
    impl StudioEffects for Fake {
        fn docker(&self, args: &[String], env: &[(String, String)]) -> Result<String> {
            self.calls.borrow_mut().push((args.to_vec(), env.to_vec()));
            match args[0].as_str() {
                "container" => match *self.container.borrow() {
                    None => bail!("no such container"),
                    Some(r) => Ok(format!("{r}\n")),
                },
                "run" | "start" => {
                    *self.container.borrow_mut() = Some(true);
                    Ok(String::new())
                }
                _ => Ok(String::new()),
            }
        }
        fn start_console(&self, _: &Path) -> Result<()> {
            *self.console.borrow_mut() = true;
            Ok(())
        }
        fn stop_console(&self, _: &Path) -> Result<()> {
            *self.console.borrow_mut() = false;
            Ok(())
        }
        fn stop_console_if_idle(&self, _: &Path) -> Result<bool> {
            *self.console.borrow_mut() = false;
            Ok(true)
        }
        fn http_ok(&self, _: &str, port: u16, _: &str) -> bool {
            if port == 58088 {
                *self.container.borrow() == Some(true)
            } else {
                *self.console.borrow()
            }
        }
        fn sleep(&self, _: Duration) {}
    }

    #[test]
    fn up_creates_and_initialises_superset_once_with_secrets_never_on_the_command_line() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let console = home.join("control").join("console.toml");
        let plan = init_plan(
            &StudioAnswers::default(),
            BUILT_IN_SET,
            home,
            &console,
            &Existing::default(),
        )
        .unwrap();
        assert!(apply_init(&plan).unwrap().iter().all(|s| s.ok));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(secrets_dir(home).join(PROXY_SECRET))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o777, 0o600);
            assert_eq!(
                std::fs::metadata(secrets_dir(home))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        // SAFETY of the test: the console's bi_url is read from the file, not a variable this process may hold.
        let served: BTreeSet<String> = crate::extension::MODULES
            .iter()
            .map(ToString::to_string)
            .collect();
        let fx = Fake {
            calls: RefCell::new(vec![]),
            container: RefCell::new(None),
            console: RefCell::new(false),
        };
        let (_, rows) = up(home, &served, &fx, Duration::from_secs(0)).unwrap();
        if std::env::var("EKOS_CONSOLE_BI_URL").is_err() {
            assert!(rows.iter().all(|r| r.healthy), "{rows:#?}");
        }
        let calls = fx.calls.borrow();
        let run = calls
            .iter()
            .find(|(a, _)| a[0] == "run")
            .expect("docker run");
        let secret = std::fs::read_to_string(secrets_dir(home).join(PROXY_SECRET)).unwrap();
        assert!(
            !run.0.iter().any(|a| a.contains(secret.trim())),
            "a secret value on the command line"
        );
        assert!(
            run.1
                .iter()
                .any(|(k, v)| k == "EKOS_BI_PROXY_SECRET" && v == secret.trim())
        );
        assert!(
            run.0
                .contains(&"SUPERSET_BIND_ADDRESS=127.0.0.1".to_string())
        );
        let execs: Vec<String> = calls
            .iter()
            .filter(|(a, _)| a[0] == "exec")
            .map(|(a, _)| a[2..].join(" "))
            .collect();
        assert_eq!(execs, ["superset db upgrade", "superset init"]);
        drop(calls);
        // Running: nothing is started or initialised again.
        fx.calls.borrow_mut().clear();
        up(home, &served, &fx, Duration::from_secs(0)).unwrap();
        assert!(fx.calls.borrow().iter().all(|(a, _)| a[0] == "container"));
        // The console's launcher takes its own secret, never Superset's key.
        let names: Vec<String> = console_secrets(home, &|_| None)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(names, [PROXY_SECRET]);
        assert!(
            console_secrets(home, &|k| (k == PROXY_SECRET).then(|| "from env".into())).is_empty(),
            "the environment wins"
        );
    }

    #[test]
    fn a_server_gets_the_compose_file_and_every_secret_and_this_machines_console_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let a = StudioAnswers {
            target: "server".into(),
            ..Default::default()
        };
        let console = home.join("control").join("console.toml");
        let plan = init_plan(&a, BUILT_IN_SET, home, &console, &Existing::default()).unwrap();
        assert!(
            !plan
                .iter()
                .any(|x| matches!(x, InitAction::WriteConsoleConfig { .. }))
        );
        assert!(apply_init(&plan).unwrap().iter().all(|s| s.ok));
        let studio: StudioToml =
            toml::from_str(&std::fs::read_to_string(studio_dir(home).join("studio.toml")).unwrap())
                .unwrap();
        assert_eq!(
            studio.modules,
            ["bi", "govern", "sources"],
            "what the images serve"
        );
        let compose = std::fs::read_to_string(studio_dir(home).join("compose.yaml")).unwrap();
        assert_eq!(
            compose,
            super::super::studio_deploy::compose(&set()).unwrap()
        );
        let pw = std::fs::read_to_string(secrets_dir(home).join("POSTGRES_PASSWORD")).unwrap();
        let flow = std::fs::read_to_string(secrets_dir(home).join("EKOS_FLOW_STATE")).unwrap();
        assert_eq!(
            flow,
            super::super::studio_deploy::flow_state_url("postgres", pw.trim())
        );
        // The doctor reads the same files: every secret private, only the console published on loopback.
        let ports = compose_ports(&compose).unwrap();
        let mut f = DoctorFacts {
            target: "server".into(),
            deploy_file: true,
            compose_available: true,
            compose_ports: Some(ports),
            ..Default::default()
        };
        for name in super::super::studio_deploy::SERVER_SECRETS {
            f.secrets
                .insert((*name).to_string(), private(&secrets_dir(home).join(name)));
        }
        let checks = doctor_checks(&f);
        for c in checks
            .iter()
            .filter(|c| c.check.starts_with("secret") || c.check == "superset not exposed")
        {
            assert_eq!(c.level, "ok", "{c:?}");
        }
        f.compose_ports
            .as_mut()
            .unwrap()
            .insert("superset".into(), vec!["8088:8088".into()]);
        let level = doctor_checks(&f)
            .into_iter()
            .find(|c| c.check == "superset not exposed")
            .unwrap()
            .level;
        assert_eq!(level, "fail", "a published Superset fails the install");
    }

    #[test]
    fn a_cluster_gets_the_helm_values_and_up_says_how_to_install_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let a = StudioAnswers {
            target: "kubernetes".into(),
            ..Default::default()
        };
        let plan = init_plan(
            &a,
            BUILT_IN_SET,
            home,
            &home.join("c.toml"),
            &Existing::default(),
        )
        .unwrap();
        assert!(apply_init(&plan).unwrap().iter().all(|s| s.ok));
        assert!(studio_dir(home).join("values-studio.yaml").is_file());
        let flow = std::fs::read_to_string(secrets_dir(home).join("EKOS_FLOW_STATE")).unwrap();
        assert!(
            flow.contains("@ekos-postgres:5432/"),
            "the chart's service for release `ekos`"
        );
        let fx = Fake {
            calls: RefCell::new(vec![]),
            container: RefCell::new(None),
            console: RefCell::new(false),
        };
        let err = up(home, &BTreeSet::new(), &fx, Duration::from_secs(0))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("helm install ekos") && err.contains("kubectl create secret"),
            "{err}"
        );
        assert!(fx.calls.borrow().is_empty(), "nothing is started");
    }

    #[test]
    fn compose_health_is_read_from_either_output_shape() {
        let lines = "{\"Service\":\"postgres\",\"Health\":\"healthy\"}\n{\"Service\":\"superset\",\"Health\":\"starting\"}";
        assert_eq!(compose_healthy(lines, "superset"), Some(false));
        assert_eq!(compose_healthy(lines, "postgres"), Some(true));
        let array = "[{\"Service\":\"superset\",\"Health\":\"healthy\"}]";
        assert_eq!(compose_healthy(array, "superset"), Some(true));
        assert_eq!(compose_healthy("", "superset"), None);
    }

    #[test]
    fn without_a_container_runtime_up_starts_the_console_and_says_bi_is_missing() {
        struct NoDocker(RefCell<bool>);
        impl StudioEffects for NoDocker {
            fn docker(&self, _: &[String], _: &[(String, String)]) -> Result<String> {
                bail!("docker: command not found")
            }
            fn start_console(&self, _: &Path) -> Result<()> {
                *self.0.borrow_mut() = true;
                Ok(())
            }
            fn stop_console(&self, _: &Path) -> Result<()> {
                Ok(())
            }
            fn stop_console_if_idle(&self, _: &Path) -> Result<bool> {
                *self.0.borrow_mut() = false;
                Ok(true)
            }
            fn http_ok(&self, _: &str, port: u16, _: &str) -> bool {
                port != 58088 && *self.0.borrow()
            }
            fn sleep(&self, _: Duration) {}
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let plan = init_plan(
            &StudioAnswers::default(),
            BUILT_IN_SET,
            home,
            &home.join("control/console.toml"),
            &Existing::default(),
        )
        .unwrap();
        assert!(apply_init(&plan).unwrap().iter().all(|s| s.ok));
        let fx = NoDocker(RefCell::new(false));
        let served: BTreeSet<String> = crate::extension::MODULES
            .iter()
            .map(ToString::to_string)
            .collect();
        let (_, rows) = up(home, &served, &fx, Duration::ZERO).unwrap();
        assert!(*fx.0.borrow(), "the console started");
        let bi = rows.iter().find(|r| r.module == "bi").unwrap();
        assert!(!bi.healthy && bi.reason.contains("/bi/health"));
        assert!(rows.iter().filter(|r| r.module != "bi").all(|r| r.healthy));
        assert!(down(home, &fx).unwrap());
        assert!(!*fx.0.borrow());
    }
}
