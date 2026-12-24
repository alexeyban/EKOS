//! `ekos studio backup | restore | upgrade` — RFC 0320 §4.6 (P7.20).
//!
//! A backup is a directory `<home>/backups/studio-<time>/`, private to its owner:
//! - `home.tar.zst`: RFC 0183's home backup — every project, the console's database and run logs;
//! - `install/`: what that backup leaves out of `control/` — `console.toml` and `studio/` (the install, its set,
//!   Superset's configuration and the secrets, permissions kept);
//! - Superset's metadata: `superset.db` (a laptop's SQLite, copied with SQLite's online backup) or `postgres.sql` (a
//!   server's `pg_dump --clean`);
//! - `manifest.json` with each file's SHA-256, checked before a restore.
//!
//! `upgrade` runs in a fixed order and stops at the first failure: the target set must list the current one; back
//! up; stop writers; switch the install to the new set; migrate each store in the set's order; start and smoke-test;
//! on any failure restore the backup and start the old set. `--rehearse-rollback` fails the smoke test on purpose,
//! the rollback every set's end-to-end run exercises once.

use super::studio::{
    self, ModuleRow, StudioEffects, StudioSet, StudioToml, read_install, studio_dir,
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub set: String,
    pub target: String,
    pub at: String,
    /// File name → SHA-256.
    pub files: BTreeMap<String, String>,
}

fn sha256_of(path: &Path) -> Result<String> {
    use sha2::Digest;
    let mut f = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut h = sha2::Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(ToString::to_string).collect()
}

/// Back up the install: the home (with the install itself), then Superset's metadata.
pub fn backup(home: &Path, fx: &dyn StudioEffects, now: DateTime<Utc>) -> Result<PathBuf> {
    let (st, set) = read_install(home)?;
    let dir = home
        .join("backups")
        .join(format!("studio-{}", now.format("%Y%m%dT%H%M%SZ")));
    if dir.exists() {
        bail!("{} already exists; try again", dir.display());
    }
    private_dir(&dir)?;
    super::home_backup::backup(home, None, Some(dir.join("home.tar.zst")), now)
        .context("backing up the home")?;
    let install = dir.join("install");
    private_dir(&install)?;
    super::setup::copy_dir(&studio_dir(home), &install.join("studio"))
        .context("copying the install")?;
    let console_toml = home.join("control").join("console.toml");
    if console_toml.is_file() {
        std::fs::copy(&console_toml, install.join("console.toml"))?;
    }
    match st.target.as_str() {
        "server" => {
            fx.docker(
                &studio::compose_args(
                    home,
                    &[
                        "exec",
                        "-T",
                        "postgres",
                        "pg_dump",
                        "--clean",
                        "--if-exists",
                        "-U",
                        "ekos",
                        "-d",
                        "ekos",
                        "-f",
                        "/tmp/ekos-backup.sql",
                    ],
                ),
                &[],
            )
            .context("pg_dump")?;
            let out = dir.join("postgres.sql");
            fx.docker(
                &studio::compose_args(
                    home,
                    &[
                        "cp",
                        "postgres:/tmp/ekos-backup.sql",
                        &out.display().to_string(),
                    ],
                ),
                &[],
            )?;
        }
        _ => {
            if let Some(bi) = &st.bi {
                // SQLite's online backup: a consistent copy while Superset runs.
                let py = "import sqlite3; s = sqlite3.connect('/app/superset_home/superset.db'); \
                          d = sqlite3.connect('/app/superset_home/ekos-backup.db'); s.backup(d); d.close()";
                fx.docker(&args(&["exec", &bi.container, "python", "-c", py]), &[])
                    .context("copying Superset's metadata")?;
                let out = dir.join("superset.db");
                fx.docker(
                    &args(&[
                        "cp",
                        &format!("{}:/app/superset_home/ekos-backup.db", bi.container),
                        &out.display().to_string(),
                    ]),
                    &[],
                )?;
                let _ = fx.docker(
                    &args(&[
                        "exec",
                        &bi.container,
                        "rm",
                        "-f",
                        "/app/superset_home/ekos-backup.db",
                    ]),
                    &[],
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(&dir, &dir, &mut files)?;
    let manifest = BackupManifest {
        set: set.set,
        target: st.target,
        at: now.to_rfc3339(),
        files,
    };
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(dir)
}

/// Every file under `dir`, by its path relative to `root` (`/`-separated), with its SHA-256.
fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Result<()> {
    for e in std::fs::read_dir(dir)?.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out)?;
        } else {
            let rel = p.strip_prefix(root).unwrap_or(&p);
            let name: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.insert(name.join("/"), sha256_of(&p)?);
        }
    }
    Ok(())
}

/// Put the install back from a backup's `install/`: what is there now goes to `trash/`, never deleted.
fn put_back_install(home: &Path, dir: &Path, now: DateTime<Utc>) -> Result<()> {
    let install = dir.join("install");
    let when = now.format("%Y%m%dT%H%M%SZ").to_string();
    let trash = home.join("trash");
    let control = home.join("control");
    std::fs::create_dir_all(&control)?;
    let current = studio_dir(home);
    if current.exists() {
        std::fs::create_dir_all(&trash)?;
        std::fs::rename(&current, trash.join(format!("studio-{when}")))?;
    }
    super::setup::copy_dir(&install.join("studio"), &current)?;
    if current.join("secrets").is_dir() {
        private_dir(&current.join("secrets"))?;
    }
    if install.join("console.toml").is_file() {
        let toml = control.join("console.toml");
        if toml.exists() {
            std::fs::create_dir_all(&trash)?;
            std::fs::rename(&toml, trash.join(format!("console.toml-{when}")))?;
        }
        std::fs::copy(install.join("console.toml"), &toml)?;
    }
    Ok(())
}

/// Read a backup and check every file against its manifest.
pub fn check_backup(dir: &Path) -> Result<BackupManifest> {
    let m: BackupManifest = serde_json::from_str(
        &std::fs::read_to_string(dir.join("manifest.json"))
            .with_context(|| format!("no backup in {}", dir.display()))?,
    )?;
    for (name, want) in &m.files {
        let got = sha256_of(&dir.join(name))?;
        if &got != want {
            bail!(
                "{name} in {} does not match its manifest: the backup is damaged",
                dir.display()
            );
        }
    }
    if !m.files.contains_key("home.tar.zst") || !m.files.contains_key("install/studio/studio.toml")
    {
        bail!("{} holds no home backup or no install", dir.display());
    }
    let mut now_there = BTreeMap::new();
    walk(dir, dir, &mut now_there)?;
    now_there.remove("manifest.json");
    if let Some(extra) = now_there.keys().find(|k| !m.files.contains_key(*k)) {
        bail!(
            "{extra} in {} is not in its manifest: the backup was changed",
            dir.display()
        );
    }
    Ok(m)
}

/// Stop what writes: the console (after its runs), Superset.
fn stop_writers(home: &Path, st: &StudioToml, fx: &dyn StudioEffects) -> Result<()> {
    if st.target == "server" {
        fx.docker(&studio::compose_args(home, &["stop"]), &[])
            .context("docker compose stop")?;
        return Ok(());
    }
    fx.stop_console(home).context("stopping the console")?;
    if let Some(bi) = &st.bi {
        let _ = fx.docker(&args(&["stop", &bi.container]), &[]);
    }
    Ok(())
}

/// Put a backup back: the home (and with it the install the backup was taken of), then Superset's metadata.
/// Starts nothing; [`studio::up`] does.
pub fn restore(
    home: &Path,
    dir: &Path,
    fx: &dyn StudioEffects,
    now: DateTime<Utc>,
) -> Result<BackupManifest> {
    let m = check_backup(dir)?;
    if let Ok((st, _)) = read_install(home) {
        stop_writers(home, &st, fx)?;
    }
    super::home_backup::restore(home, &dir.join("home.tar.zst"), None, true, now)
        .context("restoring the home")?;
    put_back_install(home, dir, now).context("restoring the install")?;
    let (st, _) = read_install(home)?;
    match st.target.as_str() {
        "server" if m.files.contains_key("postgres.sql") => {
            fx.docker(
                &studio::compose_args(home, &["up", "-d", "--wait", "postgres"]),
                &[],
            )?;
            fx.docker(
                &studio::compose_args(
                    home,
                    &[
                        "cp",
                        &dir.join("postgres.sql").display().to_string(),
                        "postgres:/tmp/ekos-restore.sql",
                    ],
                ),
                &[],
            )?;
            fx.docker(
                &studio::compose_args(
                    home,
                    &[
                        "exec",
                        "-T",
                        "postgres",
                        "psql",
                        "-v",
                        "ON_ERROR_STOP=1",
                        "-U",
                        "ekos",
                        "-d",
                        "ekos",
                        "-f",
                        "/tmp/ekos-restore.sql",
                    ],
                ),
                &[],
            )
            .context("restoring PostgreSQL")?;
        }
        _ => {
            if let (Some(bi), true) = (&st.bi, m.files.contains_key("superset.db")) {
                // The container goes (its volume stays); the metadata is copied into the volume by the image itself,
                // as Superset's own user; `up` then creates the container again over it.
                let _ = fx.docker(&args(&["rm", "-f", &bi.container]), &[]);
                fx.docker(
                    &args(&[
                        "run",
                        "--rm",
                        "--entrypoint",
                        "cp",
                        "-v",
                        &format!("{}:/app/superset_home", bi.volume),
                        "-v",
                        &format!("{}:/ekos-backup:ro", dir.display()),
                        &bi.image,
                        "/ekos-backup/superset.db",
                        "/app/superset_home/superset.db",
                    ]),
                    &[],
                )
                .context("restoring Superset's metadata")?;
            }
        }
    }
    Ok(m)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpgradeReport {
    pub from: String,
    pub to: String,
    pub backup: Option<PathBuf>,
    /// Each step done, in order, with what it did.
    pub steps: Vec<(String, String)>,
    pub ok: bool,
    pub failed_at: Option<String>,
    pub error: Option<String>,
    pub rolled_back: bool,
    pub modules: Vec<ModuleRow>,
}

pub struct UpgradeOptions {
    pub rehearse_rollback: bool,
    pub wait: Duration,
}

/// Whether `target` may replace `current` (§4.6 step 1). Pure.
pub fn may_upgrade(current: &StudioSet, target: &StudioSet) -> Result<()> {
    let problems = studio::check_set(target);
    if !problems.is_empty() {
        bail!(
            "the set {} is not valid:\n  {}",
            target.set,
            problems.join("\n  ")
        );
    }
    if target.set == current.set {
        bail!("this install already follows {}", current.set);
    }
    if !target.upgrade_from.contains(&current.set) {
        bail!(
            "the set {} upgrades from {} only, not from {}",
            target.set,
            if target.upgrade_from.is_empty() {
                "no earlier set".to_string()
            } else {
                target.upgrade_from.join(", ")
            },
            current.set
        );
    }
    Ok(())
}

/// The install switched to `target`: the same modules and target, the new set's images. Pure.
pub fn switched(st: &StudioToml, target: &StudioSet) -> Result<StudioToml> {
    let mut next = st.clone();
    next.set = target.set.clone();
    let offered = target.modules();
    next.modules.retain(|m| offered.contains_key(m));
    if let Some(bi) = &mut next.bi {
        let c = offered
            .get("bi")
            .and_then(|c| target.components.get(c))
            .context("the new set has no `bi` component")?;
        bi.image = c.image.clone();
    }
    Ok(next)
}

/// `upgrade`. A failure after the backup restores it and starts the old set; the error then says so.
pub fn upgrade(
    home: &Path,
    target_text: &str,
    served: &BTreeSet<String>,
    fx: &dyn StudioEffects,
    opts: &UpgradeOptions,
    now: DateTime<Utc>,
) -> Result<UpgradeReport> {
    let (st, current) = read_install(home)?;
    let target = StudioSet::parse(target_text)?;
    may_upgrade(&current, &target)?;
    let mut r = UpgradeReport {
        from: current.set.clone(),
        to: target.set.clone(),
        ..Default::default()
    };
    let dir = backup(home, fx, now).context("the backup failed, so nothing was changed")?;
    r.steps.push(("backup".into(), dir.display().to_string()));
    r.backup = Some(dir.clone());
    match migrate_and_start(home, &st, &target, target_text, served, fx, opts, &mut r) {
        Ok(()) => {
            r.ok = true;
            Ok(r)
        }
        Err(e) => {
            r.error = Some(format!("{e:#}"));
            restore(home, &dir, fx, now).context("the upgrade failed and so did the rollback")?;
            let (_, rows) = studio::up(home, served, fx, opts.wait)
                .context("restored, but the old set did not start")?;
            r.rolled_back = true;
            r.modules = rows;
            Ok(r)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn migrate_and_start(
    home: &Path,
    st: &StudioToml,
    target: &StudioSet,
    target_text: &str,
    served: &BTreeSet<String>,
    fx: &dyn StudioEffects,
    opts: &UpgradeOptions,
    r: &mut UpgradeReport,
) -> Result<()> {
    let at = |r: &mut UpgradeReport, s: &str| r.failed_at = Some(s.to_string());
    at(r, "stop writers");
    stop_writers(home, st, fx)?;
    r.steps.push((
        "stop writers".into(),
        "the console after its runs, then Superset".into(),
    ));
    at(r, "switch the install");
    let next = switched(st, target)?;
    let dir = studio_dir(home);
    std::fs::write(dir.join("studio-set.toml"), target_text)?;
    std::fs::write(
        dir.join("studio.toml"),
        format!(
            "# EKOS Studio install (RFC 0320 §4.4), written by `ekos studio upgrade`.\n{}",
            toml::to_string(&next)?
        ),
    )?;
    if next.target == "server" {
        std::fs::write(
            dir.join("compose.yaml"),
            super::studio_deploy::compose(target)?,
        )?;
    }
    r.steps.push((
        "switch the install".into(),
        format!("studio.toml follows {}", target.set),
    ));
    for store in &target.migrations {
        at(r, &format!("migrate {store}"));
        let what = migrate(home, &next, store, fx)?;
        r.steps.push((format!("migrate {store}"), what));
    }
    at(r, "start");
    let (_, rows) = studio::up(home, served, fx, opts.wait)?;
    r.modules = rows.clone();
    at(r, "smoke test");
    let sick: Vec<String> = rows
        .iter()
        .filter(|m| !m.healthy)
        .map(|m| format!("{}: {}", m.module, m.reason))
        .collect();
    if !sick.is_empty() {
        bail!("not healthy after the upgrade: {}", sick.join("; "));
    }
    if opts.rehearse_rollback {
        bail!("rehearsal: the smoke test is failed on purpose, to exercise the rollback");
    }
    r.steps.push((
        "smoke test".into(),
        format!("{} modules healthy", rows.len()),
    ));
    r.failed_at = None;
    Ok(())
}

/// One store's migration, in words. Stores that migrate themselves when opened are started by `up`.
fn migrate(home: &Path, st: &StudioToml, store: &str, fx: &dyn StudioEffects) -> Result<String> {
    Ok(match store {
        "console" => "its database migrates when the console starts (models.MIGRATIONS)".into(),
        "flow" => "ekos-flow's state migrates when it is next opened".into(),
        "catalog" => "the catalog index is keyed by its version and rebuilt on first read".into(),
        "superset" => {
            if st.target == "server" {
                // The compose file's command runs `superset db upgrade` before the server starts.
                fx.docker(&studio::compose_args(home, &["pull", "superset"]), &[])?;
                "the new image runs `superset db upgrade` at start".into()
            } else if let Some(bi) = &st.bi {
                let _ = fx.docker(&args(&["rm", "-f", &bi.container]), &[]);
                studio::start_superset(home, bi, fx)?;
                format!(
                    "{} created, `superset db upgrade` and `superset init` run",
                    bi.image
                )
            } else {
                "no BI module".into()
            }
        }
        other => bail!("unknown store `{other}`"),
    })
}

// ── the commands ─────────────────────────────────────────────────────────────────────────────────

pub fn run_backup(home: &Path, json: bool) -> Result<()> {
    let dir = backup(home, &studio::RealStudio, Utc::now())?;
    if json {
        println!("{}", serde_json::json!({ "backup": dir }));
    } else {
        println!("backed up to {}", dir.display());
    }
    Ok(())
}

pub fn run_restore(
    home: &Path,
    dir: &Path,
    served: &BTreeSet<String>,
    wait: u64,
    json: bool,
) -> Result<()> {
    let m = restore(home, dir, &studio::RealStudio, Utc::now())?;
    let (address, rows) = studio::up(home, served, &studio::RealStudio, Duration::from_secs(wait))?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "restored": m, "address": address, "modules": rows })
        );
    } else {
        println!("restored {} (set {}, taken {})", dir.display(), m.set, m.at);
        for r in &rows {
            println!(
                "  {} {:<10} {}",
                if r.healthy { "✓" } else { "✗" },
                r.module,
                r.reason
            );
        }
    }
    Ok(())
}

pub fn run_upgrade(
    home: &Path,
    to: Option<&Path>,
    served: &BTreeSet<String>,
    rehearse_rollback: bool,
    wait: u64,
    json: bool,
) -> Result<()> {
    let text = match to {
        Some(p) => {
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?
        }
        None => studio::BUILT_IN_SET.to_string(),
    };
    let opts = UpgradeOptions {
        rehearse_rollback,
        wait: Duration::from_secs(wait),
    };
    let r = upgrade(home, &text, served, &studio::RealStudio, &opts, Utc::now())?;
    if json {
        println!("{}", serde_json::to_string(&r)?);
    } else {
        for (step, what) in &r.steps {
            println!("✓ {step}: {what}");
        }
        if let (Some(at), Some(e)) = (&r.failed_at, &r.error) {
            println!("✗ {at}: {e}");
        }
        if r.rolled_back {
            println!(
                "rolled back to {} from {}",
                r.from,
                r.backup
                    .as_ref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default()
            );
        }
    }
    if !r.ok {
        bail!(
            "the upgrade to {} did not complete; {} is running again",
            r.to,
            r.from
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// docker as a recording: `cp` from a container writes the file, so backups are real files.
    struct Fake {
        calls: RefCell<Vec<Vec<String>>>,
        running: RefCell<bool>,
        console: RefCell<bool>,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                calls: RefCell::new(vec![]),
                running: RefCell::new(false),
                console: RefCell::new(false),
            }
        }
        fn runs(&self) -> Vec<String> {
            self.calls
                .borrow()
                .iter()
                .filter(|a| a[0] == "run" && a[1] == "-d")
                .map(|a| a.last().unwrap().clone())
                .collect()
        }
    }
    impl StudioEffects for Fake {
        fn docker(&self, a: &[String], _: &[(String, String)]) -> Result<String> {
            self.calls.borrow_mut().push(a.to_vec());
            match a[0].as_str() {
                "container" => {
                    if *self.running.borrow() {
                        Ok("true\n".into())
                    } else {
                        bail!("no such container")
                    }
                }
                "run" | "start" => {
                    *self.running.borrow_mut() =
                        a.get(1).map(String::as_str) == Some("-d") || *self.running.borrow();
                    Ok(String::new())
                }
                "rm" | "stop" => {
                    *self.running.borrow_mut() = false;
                    Ok(String::new())
                }
                "cp" => {
                    std::fs::write(&a[2], b"SQLite format 3\0 metadata").unwrap();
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
                *self.running.borrow()
            } else {
                *self.console.borrow()
            }
        }
        fn sleep(&self, _: Duration) {}
    }

    /// An earlier set: the built-in one under another name with another Superset image.
    fn earlier(name: &str, image: &str) -> String {
        studio::BUILT_IN_SET
            .replace("set = \"2026.12-rc1\"", &format!("set = \"{name}\""))
            .replace("ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.32", image)
            .replace(
                "digest = \"sha256:5320b81a36229f0e7ca3e082eda316e93cf5d5df28173e6ad1aa4ab47fff58b1\"",
                "digest = \"\"",
            )
    }

    fn target() -> String {
        studio::BUILT_IN_SET.replace(
            "upgrade_from = []",
            "upgrade_from = [\"2026.12-rc0\", \"2026.12-rc0b\"]",
        )
    }

    fn installed(set_text: &str) -> (tempfile::TempDir, Fake) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("data")).unwrap();
        let plan = studio::init_plan(
            &studio::StudioAnswers::default(),
            set_text,
            home,
            &home.join("control").join("console.toml"),
            &studio::Existing::default(),
        )
        .unwrap();
        assert!(studio::apply_init(&plan).unwrap().iter().all(|s| s.ok));
        let fx = Fake::new();
        studio::up(home, &all(), &fx, Duration::ZERO).unwrap();
        (dir, fx)
    }

    fn all() -> BTreeSet<String> {
        crate::extension::MODULES
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    fn now() -> DateTime<Utc> {
        "2026-12-24T22:00:00Z".parse().unwrap()
    }

    #[test]
    fn a_set_that_does_not_list_the_current_one_is_refused_before_anything_is_touched() {
        let (dir, fx) = installed(&earlier(
            "2026.12-rc0",
            "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.31",
        ));
        fx.calls.borrow_mut().clear();
        let opts = UpgradeOptions {
            rehearse_rollback: false,
            wait: Duration::ZERO,
        };
        let err = upgrade(dir.path(), studio::BUILT_IN_SET, &all(), &fx, &opts, now())
            .unwrap_err()
            .to_string();
        assert!(err.contains("upgrades from no earlier set"), "{err}");
        assert!(fx.calls.borrow().is_empty());
        assert!(!dir.path().join("backups").exists(), "no backup either");
    }

    #[test]
    fn each_of_the_two_earlier_sets_upgrades_backup_first_then_the_stores_in_order() {
        for (name, image) in [
            (
                "2026.12-rc0",
                "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.31",
            ),
            (
                "2026.12-rc0b",
                "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.30",
            ),
        ] {
            let (dir, fx) = installed(&earlier(name, image));
            fx.calls.borrow_mut().clear();
            let opts = UpgradeOptions {
                rehearse_rollback: false,
                wait: Duration::ZERO,
            };
            let r = upgrade(dir.path(), &target(), &all(), &fx, &opts, now()).unwrap();
            assert!(r.ok && !r.rolled_back, "{name}: {r:?}");
            let steps: Vec<&str> = r.steps.iter().map(|(s, _)| s.as_str()).collect();
            assert_eq!(
                steps,
                [
                    "backup",
                    "stop writers",
                    "switch the install",
                    "migrate console",
                    "migrate flow",
                    "migrate catalog",
                    "migrate superset",
                    "smoke test"
                ],
                "{name}"
            );
            let calls = fx.calls.borrow();
            let first_stop = calls.iter().position(|a| a[0] == "stop").unwrap();
            let backup_copy = calls.iter().position(|a| a[0] == "cp").unwrap();
            assert!(
                backup_copy < first_stop,
                "{name}: the backup is taken before anything stops"
            );
            assert_eq!(
                fx.runs(),
                ["ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.32"],
                "{name}: the new image"
            );
            let (st, set) = read_install(dir.path()).unwrap();
            assert_eq!(
                (st.set.as_str(), set.set.as_str()),
                ("2026.12-rc1", "2026.12-rc1")
            );
            let m = check_backup(r.backup.as_ref().unwrap()).unwrap();
            assert_eq!(m.set, name);
            assert!(m.files.contains_key("superset.db") && m.files.contains_key("home.tar.zst"));
            assert!(
                m.files
                    .contains_key("install/studio/secrets/EKOS_CONSOLE_BI_PROXY_SECRET")
            );
        }
    }

    #[test]
    fn a_failed_smoke_test_rolls_back_to_the_old_set_and_its_image() {
        let old = earlier(
            "2026.12-rc0",
            "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.31",
        );
        let (dir, fx) = installed(&old);
        fx.calls.borrow_mut().clear();
        let opts = UpgradeOptions {
            rehearse_rollback: true,
            wait: Duration::ZERO,
        };
        let r = upgrade(dir.path(), &target(), &all(), &fx, &opts, now()).unwrap();
        assert!(!r.ok && r.rolled_back);
        assert_eq!(r.failed_at.as_deref(), Some("smoke test"));
        assert!(r.error.as_deref().unwrap().contains("rehearsal"));
        let (st, set) = read_install(dir.path()).unwrap();
        assert_eq!(set.set, "2026.12-rc0", "the old set is followed again");
        assert_eq!(
            st.bi.unwrap().image,
            "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.31"
        );
        assert_eq!(
            fx.runs(),
            [
                "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.32",
                "ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.31"
            ],
            "the new image, then the old one again"
        );
        // The metadata went back into the volume before the old container started.
        let calls = fx.calls.borrow();
        let copy_back = calls
            .iter()
            .position(|a| a[0] == "run" && a[1] == "--rm")
            .expect("metadata restored");
        let old_start = calls
            .iter()
            .rposition(|a| a[0] == "run" && a[1] == "-d")
            .unwrap();
        assert!(copy_back < old_start);
        assert!(
            r.modules.iter().all(|m| m.healthy),
            "the old set runs again"
        );
    }

    #[test]
    fn a_damaged_backup_is_refused() {
        let (dir, fx) = installed(&earlier("2026.12-rc0", "x/superset:1"));
        let b = backup(dir.path(), &fx, now()).unwrap();
        std::fs::write(b.join("superset.db"), b"changed").unwrap();
        let err = restore(dir.path(), &b, &fx, now()).unwrap_err().to_string();
        assert!(err.contains("does not match its manifest"), "{err}");
    }
}
