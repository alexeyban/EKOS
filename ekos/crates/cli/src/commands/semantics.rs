//! `ekos semantics …` and the `[semantics]` step of `ekos commit` — RFC 0170.
//!
//! The commit step reads the committed ledger, runs `ekos_semantic::business_semantics::synthesize`
//! with a `git blame` [`RationaleSource`] when the workspace is a git repository, and appends the
//! resulting hypotheses. It also writes `.ekos/semantics/current.json`: the ids the latest run
//! derived. The ledger is append-only, so an item whose traces disappeared from the sources is
//! still in it; the manifest is how `list`/`gaps`/`export linkml` show only what the current
//! sources support (RFC 0170 Phase 2 turns this into a `needs_review` status).
//!
//! Read commands never write. Nothing here confirms anything: every item is a hypothesis.

use super::store::{open_store, open_store_read_only};
use anyhow::{Context, Result};
use ekos_common::redaction::{RedactionConfig, is_excluded_path, redact};
use ekos_compiler_core::EkosConfig;
use ekos_kir::{KirGraph, KirId, KirObject};
use ekos_ledger::KnowledgeStore;
use ekos_semantic::business_semantics::{
    self, BlameHit, CONCEPT, CONFLICT, CONSTRAINT, ENUM_MEANING, GAP, KINDS, RATIONALE,
    RationaleSource, SemanticsConfig, SemanticsStats,
};
use ekos_semantic::semantics_review::{self, Decision};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

// ── Commit step ──────────────────────────────────────────────────────────────────────────────

fn manifest_path(config: &EkosConfig, cwd: &Path) -> PathBuf {
    config.ekos_dir(cwd).join("semantics").join("current.json")
}

/// RFC 0170: synthesize and append business-semantics hypotheses. `None` when `[semantics]` is off.
pub async fn commit_step(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn KnowledgeStore,
    yes: bool,
) -> Result<Option<(SemanticsStats, usize)>> {
    if !config.semantics.enabled {
        return Ok(None);
    }
    // RFC 0246: an Apache Ossie model is a meaning source; a deleted file's objects stay in the
    // ledger, so only the files the latest `recover` found are read.
    let ossie_files = super::export::current_ossie_files(config, cwd);
    let graph = KirGraph {
        objects: ledger
            .all_objects()?
            .into_iter()
            .filter(|o| ekos_semantic::ossie_links::is_current(o, ossie_files.as_ref()))
            .collect(),
        relationships: ledger.all_relationships()?,
        events: Vec::new(),
        evidence: Vec::new(),
    };
    let cfg = SemanticsConfig {
        min_sites: config.semantics.min_sites.max(1),
        max_enum_values: config.semantics.max_enum_values,
        ontology: load_vocabulary(config, cwd)?,
        // RFC 0252: what the latest `ekos profile run` measured.
        data: super::profile::load(config, cwd),
    };
    let dates_path = config
        .ekos_dir(cwd)
        .join("semantics")
        .join("code-dates.json");
    let blame = (config.semantics.rationale)
        .then(|| GitBlame::new(cwd, config.redaction_config()))
        .flatten()
        .map(|b| b.with_saved_dates(&dates_path));
    let mut out = business_semantics::synthesize(
        &graph,
        &cfg,
        blame.as_ref().map(|b| b as &dyn RationaleSource),
    );
    // RFC 0252: keep this run's literal dates for the next run at the same commit.
    if let Some(b) = &blame {
        b.save_dates(&dates_path);
    }
    // RFC 0170 Phase 2: a human decision holds while what it was about is unchanged.
    let current: HashMap<KirId, &KirObject> = graph
        .objects
        .iter()
        .filter(|o| kind_of(o).is_some())
        .map(|o| (o.id, o))
        .collect();
    for o in &mut out.objects {
        semantics_review::carry_forward(o, current.get(&o.id).copied());
    }
    // Opt-in, cited plain-language text for undocumented concepts (after carry-forward, so an
    // expert's description already present wins and nothing is asked for it).
    if config.semantics.llm_definitions {
        describe_with_llm(config, cwd, &mut out, yes).await?;
    }
    // A reviewed item the sources no longer support is not silently dropped: it is flagged.
    let fresh: std::collections::HashSet<KirId> = out.objects.iter().map(|o| o.id).collect();
    let mut stale: Vec<KirObject> = current
        .values()
        .filter(|o| !fresh.contains(&o.id))
        .filter(|o| semantics_review::is_reviewed(o) && s(o, "status") != "rejected")
        .map(|o| semantics_review::stale_version(o).unwrap_or_else(|| (*o).clone()))
        .collect();
    stale.sort_by(|a, b| a.name.cmp(&b.name));
    for ev in &out.evidence {
        ledger.append_evidence(ev)?;
    }
    // New ledger versions written: 0 on a re-run over unchanged sources (deterministic ids).
    let mut written = 0usize;
    for o in out.objects.iter().chain(&stale) {
        let w = ledger.append_object(o)?;
        written += usize::from(w);
    }
    for r in &out.relationships {
        written += usize::from(ledger.append_relationship(r)?);
    }
    let ids: Vec<String> = out
        .objects
        .iter()
        .chain(&stale)
        .map(|o| o.id.to_string())
        .collect();
    let path = manifest_path(config, cwd);
    tokio::fs::create_dir_all(path.parent().unwrap()).await?;
    tokio::fs::write(
        &path,
        serde_json::to_vec_pretty(&json!({
            "rfc": "0170",
            "stats": stats_json(&out.stats),
            "rationale": blame.is_some(),
            "stale_reviewed": stale.len(),
            "ids": ids,
        }))?,
    )
    .await
    .with_context(|| format!("writing {}", path.display()))?;
    Ok(Some((out.stats, written)))
}

/// RFC 0170 Phase 4: the user's ontology vocabulary (`[semantics] ontology`), or an empty one.
/// YAML or JSON by default; a `.ttl` / `.turtle` / `.nt` file is read as SKOS (RFC 0270 R4).
pub fn load_vocabulary(
    config: &EkosConfig,
    cwd: &Path,
) -> Result<ekos_semantic::ontology::Vocabulary> {
    let Some(rel) = &config.semantics.ontology else {
        return Ok(Default::default());
    };
    let path = cwd.join(rel);
    let extension = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    // RDF/XML is refused before the file is opened: nothing in EKOS reads XML as RDF.
    if matches!(extension.as_str(), "rdf" | "owl" | "xml") {
        anyhow::bail!(
            "[semantics] ontology: {} looks like RDF/XML, which is not read. Convert it to \
             Turtle first (for example `riot --output=turtle`), or list the terms in YAML",
            path.display()
        );
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("[semantics] ontology: reading {}", path.display()))?;
    // RFC 0270 R4: a Turtle file (N-Triples is Turtle too) is a SKOS vocabulary.
    if matches!(extension.as_str(), "ttl" | "turtle" | "nt") {
        return ekos_semantic::ontology::Vocabulary::from_turtle(&text)
            .map_err(|e| anyhow::anyhow!("[semantics] ontology: parsing {}: {e}", path.display()));
    }
    serde_yaml::from_str(&text)
        .with_context(|| format!("[semantics] ontology: parsing {}", path.display()))
}

/// RFC 0170 Phase 3: `llm_definition` on undocumented concepts, cite-or-drop
/// (`ekos_recovery::semantics_llm`). Asks before a metered provider runs, like `[llm-description]`.
async fn describe_with_llm(
    config: &EkosConfig,
    cwd: &Path,
    out: &mut business_semantics::SemanticsOutput,
    yes: bool,
) -> Result<()> {
    let undocumented = out
        .objects
        .iter()
        .filter(|o| kind_of(o) == Some(CONCEPT))
        .filter(|o| s(o, "expert_description").is_empty() && s(o, "description").is_empty())
        .count();
    if undocumented == 0 {
        return Ok(());
    }
    let n = undocumented.min(config.semantics.llm_max_definitions);
    let local = config.llm.provider.as_deref() == Some("ollama");
    if !local {
        println!(
            "[semantics] llm-definitions: up to {n} LLM call(s) to {} for concept text (cached answers are free).",
            config.llm.provider.as_deref().unwrap_or("anthropic")
        );
        if !super::commit::confirm_description_spend(yes)? {
            println!("  skipped.");
            return Ok(());
        }
    }
    // RFC 0197: its own route, `[llm.tasks.semantics]`.
    let provider = super::recover::build_llm_provider_strict_for(
        config,
        ekos_recovery::Task::Semantics,
        &config.ekos_dir(cwd).join("artifacts"),
    )?;
    let evidence: HashMap<KirId, ekos_kir::KirEvidence> =
        out.evidence.iter().map(|e| (e.id, e.clone())).collect();
    let mut concepts: Vec<KirObject> = Vec::new();
    let mut slots = Vec::new();
    for (i, o) in out.objects.iter().enumerate() {
        if kind_of(o) == Some(CONCEPT) {
            slots.push(i);
            concepts.push(o.clone());
        }
    }
    // What EKOS already knows the concept's codes mean is evidence too: the model must not have to
    // guess that `category = 'Q'` is equity when a column comment says so.
    let meanings: Vec<(String, String, String, ekos_kir::KirEvidence)> = out
        .objects
        .iter()
        .filter(|o| kind_of(o) == Some(ENUM_MEANING))
        .filter_map(|o| {
            let label = match s(o, "expert_label") {
                l if l.is_empty() => s(o, "label"),
                l => l,
            };
            if label.is_empty() {
                return None;
            }
            let (table, column, value) = (s(o, "table"), s(o, "column"), s(o, "value"));
            let source = p(o, "meanings")
                .as_array()
                .and_then(|a| a.first())
                .cloned()
                .unwrap_or_default();
            let ev = ekos_kir::KirEvidence::new(
                ekos_kir::SourceLocation {
                    path: source["path"].as_str().unwrap_or_default().to_string(),
                    line: source["line"].as_u64().map(|l| l as u32),
                    column: None,
                },
                format!(
                    "{table}.{column} = {value} means \"{label}\" ({})",
                    source["source"].as_str().unwrap_or("recovered")
                ),
            );
            Some((table, column, value, ev))
        })
        .collect();
    let stats = ekos_recovery::semantics_llm::describe_concepts(
        provider.as_ref(),
        &mut concepts,
        |c| {
            let mut evs: Vec<ekos_kir::KirEvidence> = c
                .evidence
                .iter()
                .filter_map(|id| evidence.get(id).cloned())
                .take(8)
                .collect();
            let def = s(c, "definition");
            evs.extend(
                meanings
                    .iter()
                    .filter(|(t, col, v, _)| {
                        def.contains(&format!("{t}.{col} ")) && def.contains(v.as_str())
                    })
                    .map(|(_, _, _, e)| e.clone())
                    .take(6),
            );
            evs
        },
        config.semantics.llm_max_definitions,
    )
    .await;
    for (slot, c) in slots.into_iter().zip(concepts) {
        out.objects[slot] = c;
    }
    println!(
        "  concept text: {} described, {} uncited sentence(s) dropped, {} error(s)",
        stats.described, stats.sentences_dropped, stats.errors
    );
    Ok(())
}

fn stats_json(s: &SemanticsStats) -> Value {
    json!({
        "sites": s.sites, "sites_resolved": s.sites_resolved, "concepts": s.concepts,
        "concepts_from_views": s.concepts_from_views, "coded_columns": s.coded_columns,
        "enum_values": s.enum_values, "enum_values_explained": s.enum_values_explained,
        "key_like_columns": s.key_like_columns, "constraints": s.constraints, "gaps": s.gaps,
        "conflicts": s.conflicts,
        "mapping_suggestions": s.mapping_suggestions,
        "rationale_links": s.rationale_links,
        "data_values_measured": s.data_values_measured, "dead_codes": s.dead_codes,
        "never_seen_codes": s.never_seen_codes, "data_only_gaps": s.data_only_gaps,
        "data_before_code": s.data_before_code, "new_value_columns": s.new_value_columns,
    })
}

/// The one-line summary `ekos commit` prints.
pub fn summary_line(s: &SemanticsStats, written: usize) -> String {
    format!(
        "{} concept(s), {} coded value(s) in {} column(s) ({} explained), {} constraint(s), {} gap(s), {} conflict(s), {} rationale link(s), {} mapping suggestion(s) — all hypotheses ({} of {} predicate sites resolved; {written} new ledger entries)",
        s.concepts,
        s.enum_values,
        s.coded_columns,
        s.enum_values_explained,
        s.constraints,
        s.gaps,
        s.conflicts,
        s.rationale_links,
        s.mapping_suggestions,
        s.sites_resolved,
        s.sites
    )
}

// ── git blame ────────────────────────────────────────────────────────────────────────────────

/// `git blame --porcelain` over the workspace's files. Evidence paths are workspace-relative
/// (`recover.rs` keys SQL passes by `path.strip_prefix(cwd)`), so a path resolves against `cwd`;
/// git runs in the file's own directory, so an observe path holding a different repository works.
///
/// It is a raw-content entry point under RFC 0043 (amendment, issue #19): an excluded path is never
/// blamed, and each commit summary is redacted before it becomes a [`BlameHit`], since a summary
/// ends up in the append-only ledger. Author and date are structured metadata and stay as they are.
pub struct GitBlame {
    cwd: PathBuf,
    redaction: RedactionConfig,
    /// `introduced` answers of this run, by (path, line, literal): one history walk each.
    dates: std::sync::Mutex<HashMap<String, Option<BlameHit>>>,
}

impl GitBlame {
    /// `None` when `git` is unavailable or `cwd` is not inside a repository.
    pub fn new(cwd: &Path, redaction: RedactionConfig) -> Option<Self> {
        let ok = Command::new("git")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .arg("-C")
            .arg(cwd)
            .args(["rev-parse", "--is-inside-work-tree"])
            .output()
            .ok()?
            .status
            .success();
        ok.then(|| Self {
            cwd: cwd.to_path_buf(),
            redaction,
            dates: Default::default(),
        })
    }
}

impl RationaleSource for GitBlame {
    fn blame(&self, path: &str, lines: &[u32]) -> Vec<BlameHit> {
        // A project-qualified key (`proj:path`) is not a file path; nothing to blame.
        let file = self.cwd.join(path);
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return Vec::new();
        };
        if !file.is_file() || lines.is_empty() || is_excluded_path(path, &self.redaction) {
            return Vec::new();
        }
        let mut cmd = Command::new("git");
        // Read-only: git must not refresh the source tree's index (RFC 0178 — a project run
        // leaves the sources byte-identical).
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
        // `-w`: a whitespace-only commit ("remove trailing spaces") explains nothing.
        cmd.arg("-C").arg(dir).args(["blame", "--porcelain", "-w"]);
        for l in lines {
            cmd.arg("-L").arg(format!("{l},{l}"));
        }
        cmd.arg("--").arg(name);
        match cmd.output() {
            Ok(o) if o.status.success() => {
                let mut hits = parse_porcelain(&String::from_utf8_lossy(&o.stdout));
                for h in &mut hits {
                    h.summary = redact(&h.summary, &self.redaction);
                }
                hits
            }
            _ => Vec::new(),
        }
    }

    fn introduced(&self, path: &str, line: u32, needle: &str) -> Option<BlameHit> {
        let key = format!("{path}\u{0}{line}\u{0}{needle}");
        if let Some(hit) = self.dates.lock().ok()?.get(&key) {
            return hit.clone();
        }
        let mut hit = self
            .line_log(path, line)
            .and_then(|out| parse_line_log(&out, line, needle));
        if let Some(h) = &mut hit {
            h.summary = redact(&h.summary, &self.redaction);
        }
        self.dates.lock().ok()?.insert(key, hit.clone());
        hit
    }
}

impl GitBlame {
    /// The workspace repository's `HEAD`, which keys saved literal dates: a new commit can move a
    /// line, so dates from another `HEAD` are not reused.
    fn head(&self) -> Option<String> {
        let o = Command::new("git")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .arg("-C")
            .arg(&self.cwd)
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    /// Loads the literal dates a previous run saved at the same `HEAD` (`introduced` walks a
    /// line's history, ~0.3 s per line on LedgerSMB; a commit re-runs every one otherwise).
    pub fn with_saved_dates(self, path: &Path) -> Self {
        let saved: Option<Value> = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        if let (Some(v), Some(head)) = (saved, self.head())
            && v["head"].as_str() == Some(head.as_str())
            && let (Some(dates), Ok(mut mem)) = (v["dates"].as_object(), self.dates.lock())
        {
            for (k, h) in dates {
                mem.insert(k.clone(), hit_from_json(h));
            }
        }
        self
    }

    /// Writes this run's literal dates, keyed by `HEAD`. Best effort: a failure only costs time.
    pub fn save_dates(&self, path: &Path) {
        let (Some(head), Ok(mem)) = (self.head(), self.dates.lock()) else {
            return;
        };
        let dates: serde_json::Map<String, Value> = mem
            .iter()
            .map(|(k, h)| {
                (
                    k.clone(),
                    h.as_ref().map(hit_to_json).unwrap_or(Value::Null),
                )
            })
            .collect();
        let doc = json!({"rfc": "0252", "head": head, "dates": dates});
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_vec(&doc).unwrap_or_default());
    }

    /// The history of one line (`git log -L`), newest first, as `(sha, author time, author,
    /// summary, the line's text after the commit)`.
    fn line_log(&self, path: &str, line: u32) -> Option<String> {
        let file = self.cwd.join(path);
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return None;
        };
        if !file.is_file() || line == 0 || is_excluded_path(path, &self.redaction) {
            return None;
        }
        let mut cmd = Command::new("git");
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
        cmd.arg("-C")
            .arg(dir)
            .args(["log", "--no-color", "--format=%x1e%H%x1f%at%x1f%an%x1f%s"])
            .arg(format!("-L{line},{line}:{}", name.to_string_lossy()));
        match cmd.output() {
            Ok(o) if o.status.success() => Some(String::from_utf8_lossy(&o.stdout).into_owned()),
            _ => None,
        }
    }
}

fn hit_to_json(h: &BlameHit) -> Value {
    json!({"line": h.line, "sha": h.sha, "summary": h.summary, "author": h.author, "date": h.date})
}

fn hit_from_json(v: &Value) -> Option<BlameHit> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(BlameHit {
        line: u32::try_from(v.get("line")?.as_u64()?).ok()?,
        sha: s("sha")?,
        summary: s("summary").unwrap_or_default(),
        author: s("author").unwrap_or_default(),
        date: s("date")?,
    })
}

/// RFC 0252 §3.2(b): from `git log -L` output (newest first, records starting with `0x1e`, the
/// header fields split by `0x1f`), the oldest commit of the unbroken run, from the newest, whose
/// version of the line still names `needle`: where the code started to know the literal there.
pub fn parse_line_log(out: &str, line: u32, needle: &str) -> Option<BlameHit> {
    let mut found: Option<BlameHit> = None;
    for record in out.split('\u{1e}').filter(|r| !r.trim().is_empty()) {
        let (header, diff) = record.split_once('\n').unwrap_or((record, ""));
        let f: Vec<&str> = header.split('\u{1f}').collect();
        let [sha, time, author, summary] = f[..] else {
            continue;
        };
        // The line after the commit: added (`+`) or unchanged context (` `) lines of the hunk.
        let after = diff
            .lines()
            .skip_while(|l| !l.starts_with("@@"))
            .skip(1)
            .filter(|l| (l.starts_with('+') && !l.starts_with("+++")) || l.starts_with(' '))
            .any(|l| names_literal(&l[1..], needle));
        if !after {
            break;
        }
        found = Some(BlameHit {
            line,
            sha: sha.to_string(),
            summary: summary.to_string(),
            author: author.to_string(),
            date: time
                .trim()
                .parse::<i64>()
                .ok()
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .as_ref()
                .map(chrono::DateTime::to_rfc3339)
                .unwrap_or_default(),
        });
    }
    found
}

/// Whether `text` names the literal `needle` as the ledger writes it: a quoted literal (`'A'`)
/// verbatim, anything else as a whole token (`7` in `= 7)` but not in `17` or `x7` or `7.5`).
pub fn names_literal(text: &str, needle: &str) -> bool {
    let needle = needle.trim();
    if needle.is_empty() {
        return false;
    }
    if needle.starts_with('\'') {
        return text.contains(needle);
    }
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let lower = text.to_lowercase();
    let n = needle.to_lowercase();
    lower.match_indices(&n).any(|(at, _)| {
        let before = lower[..at].chars().next_back();
        let after = lower[at + n.len()..].chars().next();
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

/// Parse `git blame --porcelain`: a header `<sha> <orig> <final> [<n>]` per line, with the
/// commit's `author`/`author-time`/`summary` only the first time that commit appears.
pub fn parse_porcelain(out: &str) -> Vec<BlameHit> {
    #[derive(Default, Clone)]
    struct Info {
        author: String,
        time: i64,
        summary: String,
    }
    let mut info: HashMap<String, Info> = HashMap::new();
    let mut entries: Vec<(String, u32)> = Vec::new();
    let mut current: Option<String> = None;
    for line in out.lines() {
        if line.starts_with('\t') {
            current = None;
            continue;
        }
        let mut words = line.split(' ');
        let first = words.next().unwrap_or_default();
        if current.is_none() && first.len() == 40 && first.chars().all(|c| c.is_ascii_hexdigit()) {
            let final_line = words.nth(1).and_then(|w| w.parse().ok()).unwrap_or(0);
            entries.push((first.to_string(), final_line));
            info.entry(first.to_string()).or_default();
            current = Some(first.to_string());
            continue;
        }
        let Some(sha) = &current else { continue };
        let rest = line.split_once(' ').map(|(_, r)| r).unwrap_or_default();
        let i = info.entry(sha.clone()).or_default();
        match first {
            "author" => i.author = rest.to_string(),
            "author-time" => i.time = rest.parse().unwrap_or(0),
            "summary" => i.summary = rest.to_string(),
            _ => {}
        }
    }
    entries
        .into_iter()
        // Uncommitted lines blame to the all-zero sha: no rationale to cite.
        .filter(|(sha, _)| sha.chars().any(|c| c != '0'))
        .map(|(sha, line)| {
            let i = info.get(&sha).cloned().unwrap_or_default();
            BlameHit {
                line,
                date: chrono::DateTime::from_timestamp(i.time, 0)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default(),
                sha,
                summary: i.summary,
                author: i.author,
            }
        })
        .collect()
}

// ── Reading ──────────────────────────────────────────────────────────────────────────────────

fn kind_of(o: &KirObject) -> Option<&'static str> {
    business_semantics::kind_name(o)
}

/// The RFC 0170 items the latest synthesis run derived — every one ever written when no manifest
/// exists yet (a ledger committed before the manifest, or by another tool). Opened read-only, so
/// it runs beside a serving `ekos mcp serve` or the web console; see [`current_items_for_write`].
pub fn current_items(
    config: &EkosConfig,
    cwd: &Path,
) -> Result<(Box<dyn KnowledgeStore>, Vec<KirObject>)> {
    items_from(config, cwd, false)
}

/// [`current_items`] on a writable store, for a review that appends a decision.
pub fn current_items_for_write(
    config: &EkosConfig,
    cwd: &Path,
) -> Result<(Box<dyn KnowledgeStore>, Vec<KirObject>)> {
    items_from(config, cwd, true)
}

/// The current RFC 0170 items in an already-open store (the MCP server's cached read-only handle,
/// or one of the openers above), sorted by kind then name.
pub fn items_in(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn ekos_ledger::KnowledgeReader,
) -> Result<Vec<KirObject>> {
    let current: Option<BTreeSet<String>> = std::fs::read(manifest_path(config, cwd))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            v["ids"].as_array().map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
        });
    let mut items: Vec<KirObject> = ledger
        .all_objects()?
        .into_iter()
        .filter(|o| kind_of(o).is_some())
        .filter(|o| {
            current
                .as_ref()
                .is_none_or(|c| c.contains(&o.id.to_string()))
        })
        .collect();
    items.sort_by(|a, b| (kind_rank(a), a.name.as_str()).cmp(&(kind_rank(b), b.name.as_str())));
    Ok(items)
}

fn items_from(
    config: &EkosConfig,
    cwd: &Path,
    writable: bool,
) -> Result<(Box<dyn KnowledgeStore>, Vec<KirObject>)> {
    let opened = if writable {
        open_store(config, cwd)
    } else {
        open_store_read_only(config, cwd)
    };
    let ledger = opened.map_err(|e| {
        anyhow::anyhow!("{e}\nRun the pipeline with `[semantics] enabled = true` first.")
    })?;
    let items = items_in(config, cwd, &*ledger)?;
    Ok((ledger, items))
}

fn kind_rank(o: &KirObject) -> usize {
    kind_of(o)
        .and_then(|k| KINDS.iter().position(|x| *x == k))
        .unwrap_or(99)
}

fn kind_filter(kind: &str) -> Result<&'static str> {
    Ok(match kind.to_ascii_lowercase().as_str() {
        "concept" | "concepts" | "businessconcept" => CONCEPT,
        "enum" | "enums" | "enummeaning" => ENUM_MEANING,
        "constraint" | "constraints" | "constraintcandidate" => CONSTRAINT,
        "gap" | "gaps" | "semanticgap" => GAP,
        "conflict" | "conflicts" | "conceptconflict" => CONFLICT,
        "rationale" | "rationalelink" => RATIONALE,
        other => anyhow::bail!(
            "unknown kind `{other}` — expected concept, enum, constraint, gap, conflict or rationale"
        ),
    })
}

fn p<'a>(o: &'a KirObject, k: &str) -> &'a Value {
    o.properties.get(k).unwrap_or(&Value::Null)
}

fn s(o: &KirObject, k: &str) -> String {
    match p(o, k) {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// One line describing an item.
/// The name a human gave the item, else the recovered one (with the recovered one alongside).
fn display_name(o: &KirObject) -> String {
    match s(o, "expert_name") {
        n if n.is_empty() => o.name.clone(),
        n => format!("{n} (recovered as {})", o.name),
    }
}

fn line_for(o: &KirObject) -> String {
    let status = s(o, "status");
    match kind_of(o).unwrap_or_default() {
        k if k == CONCEPT => format!(
            "[{status}] {}  — {}  ({} site(s), {}, confidence {})",
            display_name(o),
            s(o, "definition"),
            s(o, "sites"),
            s(o, "origin"),
            s(o, "confidence")
        ),
        k if k == ENUM_MEANING => {
            let label = match (s(o, "expert_label"), s(o, "label")) {
                (e, _) if !e.is_empty() => format!("{e} (expert)"),
                (_, l) if !l.is_empty() => l,
                _ => "?".into(),
            };
            let sources: Vec<String> = p(o, "meanings")
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m["source"].as_str().map(str::to_string))
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect()
                })
                .unwrap_or_default();
            format!(
                "[{status}] {}  → {label}  ({} usage site(s){})",
                o.name,
                s(o, "usage_sites"),
                if sources.is_empty() {
                    String::new()
                } else {
                    format!("; from {}", sources.join(", "))
                }
            )
        }
        k if k == CONSTRAINT => format!("[{status}] {}  ({})", o.name, s(o, "constraint_type")),
        k if k == GAP => format!("[{}] {}", s(o, "gap_type"), s(o, "question")),
        k if k == CONFLICT => format!("[{status}] {}", s(o, "question")),
        _ => format!(
            "[{status}] {}  ({}, {})",
            o.name,
            s(o, "path"),
            s(o, "date")
        ),
    }
}

/// The one current item `target` names — by id, recovered name or expert name.
fn find_item<'a>(items: &'a [KirObject], target: &str) -> Result<&'a KirObject> {
    let matches: Vec<&KirObject> = items
        .iter()
        .filter(|o| o.id.to_string() == target || o.name == target || s(o, "expert_name") == target)
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => {
            let near: Vec<&str> = items
                .iter()
                .filter(|o| o.name.to_lowercase().contains(&target.to_lowercase()))
                .map(|o| o.name.as_str())
                .take(10)
                .collect();
            anyhow::bail!(
                "no business-semantics item named `{target}`{}",
                if near.is_empty() {
                    String::new()
                } else {
                    format!(" — did you mean: {}", near.join(", "))
                }
            )
        }
        many => anyhow::bail!(
            "`{target}` names {} items; pass an id: {}",
            many.len(),
            many.iter()
                .map(|o| o.id.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `ekos semantics confirm|reject|edit` — RFC 0170 Phase 2. **Human-only:** the CLI is the only
/// caller of `semantics_review::apply_review`; `commands/mcp.rs` must never reach it (a test below
/// scans for it). Writes one new version of the item, attributed to `by`.
pub fn review(
    config: &EkosConfig,
    cwd: &Path,
    target: &str,
    decision: Decision,
    by: Option<String>,
    note: Option<String>,
) -> Result<()> {
    review_many(config, cwd, &[target.to_string()], decision, by, note)
}

/// Several decisions of one kind (`confirm`/`reject` with many targets), **all or nothing**:
/// every target is resolved and every transition checked before anything is written.
pub fn review_many(
    config: &EkosConfig,
    cwd: &Path,
    targets: &[String],
    decision: Decision,
    by: Option<String>,
    note: Option<String>,
) -> Result<()> {
    let by = by
        .or_else(|| std::env::var("USER").ok())
        .filter(|b| !b.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("who is reviewing? Pass --as <you>"))?;
    if targets.is_empty() {
        anyhow::bail!("nothing to review");
    }
    let (ledger, items) = current_items_for_write(config, cwd)?;
    let at = chrono::Utc::now().to_rfc3339();
    let mut next = Vec::new();
    let mut errors = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for target in targets {
        match find_item(&items, target) {
            Ok(current) if !seen.insert(current.id) => {
                errors.push(format!("{target}: named twice"));
            }
            Ok(current) => {
                match semantics_review::apply_review(current, &decision, &by, &at, note.as_deref())
                {
                    Ok(o) => next.push(o),
                    Err(e) => errors.push(format!("{target}: {e}")),
                }
            }
            Err(e) => errors.push(format!("{target}: {e}")),
        }
    }
    if !errors.is_empty() {
        anyhow::bail!(
            "{} of {} target(s) cannot be reviewed; nothing was written:\n  {}",
            errors.len(),
            targets.len(),
            errors.join("\n  ")
        );
    }
    ledger.set_write_context(Some(ekos_ledger::provenance::WriteContext {
        run_id: ekos_ledger::provenance::new_run_id(),
        stage: "semantics-review".into(),
        source_artifact_id: None,
    }));
    for o in &next {
        ledger.append_object(o)?;
        println!(
            "{} {} — {} by {by}{}",
            kind_of(o).unwrap_or_default(),
            o.name,
            s(o, "status"),
            note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()
        );
    }
    if next.len() > 1 {
        println!("{} item(s) reviewed.", next.len());
    }
    Ok(())
}

/// `ekos semantics list`.
pub fn list(
    config: &EkosConfig,
    cwd: &Path,
    kind: Option<&str>,
    status: Option<&str>,
    json_out: bool,
) -> Result<()> {
    let want = kind.map(kind_filter).transpose()?;
    if let Some(st) = status
        && !["hypothesis", "confirmed", "rejected", "needs_review"].contains(&st)
    {
        anyhow::bail!("unknown status `{st}` — hypothesis, confirmed, rejected or needs_review");
    }
    let (_, items) = current_items(config, cwd)?;
    let items: Vec<&KirObject> = items
        .iter()
        .filter(|o| want.is_none_or(|w| kind_of(o) == Some(w)))
        .filter(|o| status.is_none_or(|st| s(o, "status") == st))
        .collect();
    if json_out {
        let rows: Vec<Value> = items.iter().map(|o| item_json(o)).collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    if items.is_empty() {
        if kind.is_some() || status.is_some() {
            println!("No business-semantics items match.");
        } else {
            println!(
                "No business-semantics items. Set `[semantics] enabled = true` in ekos.toml and \
                 re-run `ekos commit` (RFC 0170)."
            );
        }
        return Ok(());
    }
    let mut current = "";
    for o in &items {
        let k = kind_of(o).unwrap_or_default();
        if k != current {
            let n = items.iter().filter(|x| kind_of(x) == Some(k)).count();
            println!("\n{k} ({n})");
            current = k;
        }
        println!("  {}", line_for(o));
    }
    let confirmed = items
        .iter()
        .filter(|o| s(o, "status") == "confirmed")
        .count();
    println!(
        "\n{confirmed} of {} confirmed by a human; everything else is a hypothesis recovered from \
         code traces, or waiting for review.",
        items.len()
    );
    Ok(())
}

fn item_json(o: &KirObject) -> Value {
    let props: BTreeMap<&String, &Value> = o.properties.iter().collect();
    json!({"id": o.id.to_string(), "kind": kind_of(o), "name": o.name, "properties": props})
}

/// `ekos semantics show <name-or-id>`.
pub fn show(config: &EkosConfig, cwd: &Path, target: &str, json_out: bool) -> Result<()> {
    let (ledger, items) = current_items(config, cwd)?;
    let o = find_item(&items, target)?;
    let evidence: Vec<Value> = o
        .evidence
        .iter()
        .filter_map(|id| ledger.get_evidence(id).ok().flatten())
        .map(|e| json!({"path": e.location.path, "line": e.location.line, "fragment": e.fragment}))
        .collect();
    let by_id: HashMap<KirId, String> = ledger
        .all_objects()?
        .into_iter()
        .map(|x| (x.id, format!("{} ({})", x.name, x.kind)))
        .collect();
    let links: Vec<Value> = ledger
        .relationships_for(&o.id)?
        .into_iter()
        .filter(|r| r.from == o.id)
        .map(|r| {
            json!({"kind": r.kind.to_string(),
                   "to": by_id.get(&r.to).cloned().unwrap_or_else(|| r.to.to_string())})
        })
        .collect();
    if json_out {
        let mut v = item_json(o);
        v["evidence"] = json!(evidence);
        v["links"] = json!(links);
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    println!("{} — {}", o.name, kind_of(o).unwrap_or_default());
    println!("  id: {}", o.id);
    let mut keys: Vec<&String> = o.properties.keys().collect();
    keys.sort();
    for k in keys {
        println!("  {k}: {}", o.properties[k]);
    }
    println!("  evidence:");
    for e in &evidence {
        let line = e["line"]
            .as_u64()
            .map(|l| format!(":{l}"))
            .unwrap_or_default();
        println!(
            "    {}{line}  {}",
            e["path"].as_str().unwrap_or_default(),
            e["fragment"].as_str().unwrap_or_default()
        );
    }
    if !links.is_empty() {
        println!("  links:");
        for l in &links {
            println!(
                "    {} → {}",
                l["kind"].as_str().unwrap_or_default(),
                l["to"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(())
}

/// `ekos semantics gaps` — the gap report: the questions only a human can answer.
pub fn gaps(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let (_, items) = current_items(config, cwd)?;
    // A gap a human rejected ("not a real unknown") is closed.
    let gaps: Vec<&KirObject> = items
        .iter()
        .filter(|o| matches!(kind_of(o), Some(k) if k == GAP || k == CONFLICT))
        .filter(|o| s(o, "status") != "rejected")
        .collect();
    let waiting: Vec<&KirObject> = items
        .iter()
        .filter(|o| s(o, "status") == "needs_review")
        .collect();
    if json_out {
        let rows: Vec<Value> = gaps.iter().chain(&waiting).map(|o| item_json(o)).collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    let mut by_type: BTreeMap<String, Vec<&KirObject>> = BTreeMap::new();
    for g in &gaps {
        let t = match kind_of(g) {
            Some(k) if k == CONFLICT => {
                format!("conflicting definitions ({})", s(g, "conflict_type"))
            }
            _ => s(g, "gap_type"),
        };
        by_type.entry(t).or_default().push(g);
    }
    println!("Semantic gap report — {} open question(s)", gaps.len());
    for (t, gs) in by_type {
        println!("\n{t} ({})", gs.len());
        let mut gs = gs;
        // Most-used first: the gaps that matter most to the code.
        gs.sort_by_key(|g| {
            (
                std::cmp::Reverse(p(g, "usage_sites").as_u64().unwrap_or(0)),
                g.name.clone(),
            )
        });
        for g in gs {
            println!("  - {}", s(g, "question"));
        }
    }
    if !waiting.is_empty() {
        println!(
            "\nneeds_review ({}) — reviewed once, but the evidence changed or vanished",
            waiting.len()
        );
        for o in &waiting {
            println!("  - {}: {}", display_name(o), s(o, "review_reason"));
        }
    }
    println!(
        "\nNo trace, no recovery: these are the places where the code depends on a meaning no \
         source states. Answer them, then `ekos semantics confirm|reject|edit` the hypotheses."
    );
    Ok(())
}

// ── Agents (RFC 0170 Phase 4) — read-only, status on every answer ───────────────────────────

/// What an agent may say about an item's status, in words it cannot misread.
fn status_statement(o: &KirObject) -> &'static str {
    match s(o, "status").as_str() {
        "confirmed" => "CONFIRMED by a human reviewer — usable as the business definition",
        "rejected" => "REJECTED by a human reviewer — do not use",
        "needs_review" => {
            "NEEDS REVIEW — was reviewed, but its evidence changed; treat as unconfirmed"
        }
        _ => {
            "HYPOTHESIS — recovered from code traces, not confirmed by anyone; say so if you use it"
        }
    }
}

fn evidence_refs(ledger: &dyn KnowledgeStore, o: &KirObject, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    for id in &o.evidence {
        if let Ok(Some(e)) = ledger.get_evidence(id) {
            out.push(match e.location.line {
                Some(l) => format!("{}:{l} — {}", e.location.path, e.fragment),
                None => format!("{} — {}", e.location.path, e.fragment),
            });
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

fn agent_view(ledger: &dyn KnowledgeStore, o: &KirObject) -> Value {
    let kind = kind_of(o).unwrap_or_default();
    let mut v = json!({
        "id": o.id.to_string(),
        "kind": kind,
        "name": match s(o, "expert_name") {
            n if n.is_empty() => o.name.clone(),
            n => n,
        },
        "status": s(o, "status"),
        "status_means": status_statement(o),
        "evidence": evidence_refs(ledger, o, 5),
    });
    // Each output field from the first non-empty property: what a human set wins.
    for (k, from) in [
        ("definition", &["definition"][..]),
        ("description", &["expert_description", "description"]),
        ("table", &["table"]),
        ("column", &["column"]),
        ("value", &["value"]),
        ("meaning", &["expert_label", "label"]),
        ("expression", &["expression"]),
        ("ai_summary", &["llm_definition"]),
        ("question", &["question"]),
        ("confidence", &["confidence"]),
        ("reviewed_by", &["reviewed_by"]),
        ("review_note", &["review_note"]),
    ] {
        if let Some(val) = from.iter().map(|f| s(o, f)).find(|x| !x.is_empty()) {
            v[k] = json!(val);
        }
    }
    if !s(o, "expert_name").is_empty() {
        v["recovered_name"] = json!(o.name);
    }
    v
}

/// How well `o` matches `term` (lower-cased): 0 = exact name, 1 = name contains, 2 = a field
/// contains, `None` = no match.
fn match_rank(o: &KirObject, term: &str) -> Option<u8> {
    let names = [o.name.to_lowercase(), s(o, "expert_name").to_lowercase()];
    if names.iter().any(|n| !n.is_empty() && n == term) {
        return Some(0);
    }
    if names.iter().any(|n| n.contains(term)) {
        return Some(1);
    }
    let fields = [
        "definition",
        "table",
        "column",
        "label",
        "expert_label",
        "description",
        "expert_description",
        "expression",
    ];
    fields
        .iter()
        .any(|f| s(o, f).to_lowercase().contains(term))
        .then_some(2)
}

/// `ekos_semantics_lookup`: business definitions matching `term`, confirmed ones first, each with
/// its status spelled out. Rejected items are left out unless asked for.
pub fn agent_lookup(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn KnowledgeStore,
    term: &str,
    limit: usize,
    include_rejected: bool,
) -> Result<Value> {
    let term = term.trim().to_lowercase();
    if term.is_empty() {
        anyhow::bail!("term must not be empty");
    }
    let items = items_in(config, cwd, ledger)?;
    let status_rank = |o: &KirObject| match s(o, "status").as_str() {
        "confirmed" => 0,
        "needs_review" => 1,
        "hypothesis" => 2,
        _ => 3,
    };
    let mut hits: Vec<(u8, u8, &KirObject)> = items
        .iter()
        .filter(|o| matches!(kind_of(o), Some(k) if k == CONCEPT || k == ENUM_MEANING || k == CONSTRAINT))
        .filter(|o| include_rejected || s(o, "status") != "rejected")
        .filter_map(|o| match_rank(o, &term).map(|r| (r, status_rank(o), o)))
        .collect();
    hits.sort_by(|a, b| (a.0, a.1, &a.2.name).cmp(&(b.0, b.1, &b.2.name)));
    let total = hits.len();
    let results: Vec<Value> = hits
        .iter()
        .take(limit)
        .map(|(_, _, o)| agent_view(ledger, o))
        .collect();
    // Open questions touching the same thing: an agent should know what nobody has answered.
    let open: Vec<Value> = items
        .iter()
        .filter(|o| matches!(kind_of(o), Some(k) if k == GAP || k == CONFLICT))
        .filter(|o| s(o, "status") != "rejected")
        .filter(|o| {
            s(o, "question").to_lowercase().contains(&term) || o.name.to_lowercase().contains(&term)
        })
        .take(5)
        .map(
            |o| json!({"kind": kind_of(o), "question": s(o, "question"), "status": s(o, "status")}),
        )
        .collect();
    if results.is_empty() {
        return Ok(json!({
            "untrusted": true,
            "no_semantics_found": true,
            "term": term,
            "note": "No recovered business definition matches. Do not invent one; say the meaning is not recorded.",
            "open_questions": open,
        }));
    }
    Ok(json!({
        "untrusted": true,
        "term": term,
        "matches": total,
        "results": results,
        "open_questions": open,
        "note": "Each result carries its status. Only CONFIRMED results are reviewed business definitions; present anything else as a hypothesis from code, with its evidence.",
    }))
}

/// `ekos_semantics_gaps`: the open questions — unexplained codes, undocumented concepts, conflicting
/// definitions, and reviewed items whose evidence changed — optionally scoped to a table or term.
pub fn agent_gaps(
    config: &EkosConfig,
    cwd: &Path,
    ledger: &dyn KnowledgeStore,
    scope: Option<&str>,
    limit: usize,
) -> Result<Value> {
    let scope = scope
        .map(|x| x.trim().to_lowercase())
        .filter(|x| !x.is_empty());
    let items = items_in(config, cwd, ledger)?;
    let in_scope = |o: &KirObject| {
        scope.as_ref().is_none_or(|sc| {
            [
                o.name.clone(),
                s(o, "table"),
                s(o, "question"),
                s(o, "definition"),
            ]
            .iter()
            .any(|f| f.to_lowercase().contains(sc.as_str()))
        })
    };
    let mut questions: Vec<Value> = items
        .iter()
        .filter(|o| matches!(kind_of(o), Some(k) if k == GAP || k == CONFLICT))
        .filter(|o| s(o, "status") != "rejected")
        .filter(|o| in_scope(o))
        .map(|o| {
            json!({
                "kind": kind_of(o),
                "type": if kind_of(o) == Some(CONFLICT) { s(o, "conflict_type") } else { s(o, "gap_type") },
                "question": s(o, "question"),
                "status": s(o, "status"),
                "usage_sites": o.properties.get("usage_sites"),
                "evidence": evidence_refs(ledger, o, 3),
            })
        })
        .collect();
    questions.sort_by_key(|q| std::cmp::Reverse(q["usage_sites"].as_u64().unwrap_or(0)));
    let stale: Vec<Value> = items
        .iter()
        .filter(|o| s(o, "status") == "needs_review" && in_scope(o))
        .map(|o| json!({"name": display_name(o), "kind": kind_of(o), "reason": s(o, "review_reason")}))
        .collect();
    let total = questions.len();
    questions.truncate(limit);
    Ok(json!({
        "untrusted": true,
        "open_questions": questions,
        "total_open_questions": total,
        "needs_review": stale,
        "note": "These are questions for a human. Do not answer them by guessing; surface them.",
    }))
}

// ── Gold-set template ───────────────────────────────────────────────────────────────────────

/// The gold-set template's fixed part. A raw string on purpose: YAML indentation must survive,
/// and a `\` line continuation in an ordinary literal would strip it.
const GOLD_TEMPLATE_HEAD: &str = r#"# RFC 0170 gold set — to be written by a domain expert BEFORE looking at any EKOS output
# (`ekos semantics list/gaps`, the console's Semantics tab, an exported LinkML schema). Answers
# written after seeing EKOS's hypotheses measure agreement, not quality.
#
# Fill in what you know; leave out what you don't. 20–30 concepts is a good size.
# Predicates use this form (case and spacing do not matter; `a AND b` for a conjunction):
#   table.column IN (1, 3)      table.column IN ('A', 'L')     table.column NOT IN ('void')
#   table.column IS TRUE|FALSE|NULL|NOT NULL|NOT TRUE           table.column > 0
# Include rules you know exist even if they are not simple — those misses are worth measuring.

meta:
  author: ""                           # who wrote this
  domain: ""                           # e.g. accounting
  written_before_seeing_output: false  # set to true only if it is so

# Business concepts the code should reveal.
concepts: []
#  - name: Open sales order
#    predicate: oe.closed IS FALSE AND oe.oe_class_id IN (1)

# Coded columns and what each code means.
enums: []
#  - table: oe
#    column: oe_class_id
#    values: {"1": Sales order, "2": Purchase order}

# Values you know are used but whose meaning is NOT written down anywhere (to score the gap report).
known_unknowns: []
#  - {table: entity_employee, column: role, value: "'manager'"}

# ── The workspace's structure, for reference (from the compiled schema; no EKOS hypotheses) ──
"#;

/// `ekos semantics gold-template`: a blank gold set for a domain expert to fill in **before**
/// looking at any EKOS output. It shows the workspace's *structure* only — tables and their
/// columns, from the compiled schema — and nothing EKOS hypothesised, so the answers are the
/// expert's own.
pub fn gold_template(
    config: &EkosConfig,
    cwd: &Path,
    only: &[String],
    out: Option<&Path>,
) -> Result<()> {
    let ledger = open_store_read_only(config, cwd)?;
    let wanted: BTreeSet<String> = only.iter().map(|t| t.to_lowercase()).collect();
    let mut tables: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in ledger.all_objects()? {
        if o.kind != ekos_kir::ObjectKind::Table {
            continue;
        }
        let name = o.name.rsplit('.').next().unwrap_or(&o.name).to_lowercase();
        if !wanted.is_empty() && !wanted.contains(&name) {
            continue;
        }
        let cols: Vec<String> = p(&o, "columns")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["name"].as_str().map(str::to_lowercase))
                    .collect()
            })
            .unwrap_or_default();
        tables.entry(name).or_default().extend(cols);
    }
    let mut y = String::from(GOLD_TEMPLATE_HEAD);
    for (t, cols) in &tables {
        let mut cols = cols.clone();
        cols.dedup();
        y.push_str(&format!("# {t}: {}\n", cols.join(", ")));
    }
    match out {
        Some(path) => {
            std::fs::write(path, &y).with_context(|| format!("writing {}", path.display()))?;
            println!(
                "Wrote {} — {} table(s). Give it to the domain expert before they see any EKOS output.",
                path.display(),
                tables.len()
            );
        }
        None => print!("{y}"),
    }
    Ok(())
}

// ── Evaluation ───────────────────────────────────────────────────────────────────────────────

/// An expert-written gold set (RFC 0170 §5). Written **before** looking at EKOS's output.
///
/// ```yaml
/// concepts:                 # business concepts the code should reveal, as predicates
///   - name: Unapproved transaction
///     predicate: transactions.approved IS FALSE     # `a AND b` for a conjunction
/// enums:                    # coded columns and what each code means
///   - table: entity_credit_account
///     column: entity_class
///     values: {"1": Vendor, "2": Customer}
/// known_unknowns:           # values the expert agrees no source explains
///   - {table: acc_trans, column: status, value: "3"}
/// ```
/// Who wrote a gold set, and how. `eval` reports a result as an expert evaluation only when the
/// author says it was written before seeing EKOS's output.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct GoldMeta {
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub written_before_seeing_output: bool,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct GoldSet {
    #[serde(default)]
    pub meta: GoldMeta,
    #[serde(default)]
    pub concepts: Vec<GoldConcept>,
    #[serde(default)]
    pub enums: Vec<GoldEnum>,
    #[serde(default)]
    pub known_unknowns: Vec<GoldValue>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GoldConcept {
    pub name: String,
    pub predicate: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GoldEnum {
    pub table: String,
    pub column: String,
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GoldValue {
    pub table: String,
    pub column: String,
    pub value: String,
}

/// Atoms of a predicate, normalized for comparison: case, spacing and `AND` order do not matter.
pub fn predicate_atoms(p: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = p.trim();
    loop {
        let upper = rest.to_ascii_uppercase();
        let (atom, tail) = match upper.find(" AND ") {
            // `BETWEEN a AND b` is one atom.
            Some(at)
                if !upper[..at].contains(" BETWEEN ")
                    || upper[..at].matches(" AND ").count() > 0 =>
            {
                (&rest[..at], Some(&rest[at + 5..]))
            }
            Some(at) => match upper[at + 5..].find(" AND ") {
                Some(next) => (&rest[..at + 5 + next], Some(&rest[at + 10 + next..])),
                None => (rest, None),
            },
            None => (rest, None),
        };
        let norm = atom
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !norm.is_empty() {
            out.insert(norm);
        }
        match tail {
            Some(t) => rest = t.trim(),
            None => break,
        }
    }
    out
}

/// The code a gold value names, in EKOS's literal form, matched against the recovered values.
fn same_value(gold: &str, recovered: &str) -> bool {
    let g = gold.trim().trim_matches('\'');
    let r = recovered.trim_matches('\'');
    g == r
}

fn norm_label(l: &str) -> String {
    l.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn ratio(n: usize, d: usize) -> Value {
    if d == 0 {
        Value::Null
    } else {
        json!((n as f64 / d as f64 * 1000.0).round() / 1000.0)
    }
}

/// `ekos semantics eval --gold <file>`.
pub fn eval(config: &EkosConfig, cwd: &Path, gold_path: &Path, json_out: bool) -> Result<()> {
    let gold: GoldSet = serde_yaml::from_str(
        &std::fs::read_to_string(gold_path)
            .with_context(|| format!("reading {}", gold_path.display()))?,
    )
    .with_context(|| format!("parsing {}", gold_path.display()))?;
    let (ledger, items) = current_items(config, cwd)?;
    let report = score(
        &gold,
        &items,
        |o| {
            o.evidence
                .iter()
                .filter_map(|id| ledger.get_evidence(id).ok().flatten())
                .map(|e| (e.location.path, e.location.line))
                .collect()
        },
        cwd,
    );
    let caveat = (!gold.meta.written_before_seeing_output).then(|| {
        "NOT an expert evaluation: this gold set does not say it was written before seeing EKOS's \
         output (meta.written_before_seeing_output). Treat the numbers as a smoke test."
            .to_string()
    });
    if json_out {
        let mut report = report;
        report["meta"] = json!({
            "author": gold.meta.author, "domain": gold.meta.domain,
            "written_before_seeing_output": gold.meta.written_before_seeing_output,
            "caveat": caveat,
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("RFC 0170 evaluation against {}", gold_path.display());
    match (&caveat, &gold.meta.author) {
        (Some(c), _) => println!("  ⚠ {c}"),
        (None, Some(a)) => println!("  gold set by {a}, written before seeing EKOS's output"),
        (None, None) => {
            println!("  gold set written before seeing EKOS's output (author not named)")
        }
    }
    for (k, v) in report["metrics"].as_object().into_iter().flatten() {
        println!("  {k:28} {}", v["value"]);
        if let Some(d) = v["detail"].as_str() {
            println!("  {:28} {d}", "");
        }
    }
    for (k, v) in report["misses"].as_object().into_iter().flatten() {
        let list = v.as_array().cloned().unwrap_or_default();
        if !list.is_empty() {
            println!("\n  {k} ({}):", list.len());
            for m in list {
                println!("    - {}", m.as_str().unwrap_or_default());
            }
        }
    }
    Ok(())
}

/// (ok, edited, rejected) among the reviewed items of one kind — RFC 0170 §5 metrics that need
/// no gold set, only human reviews (Phase 2).
fn reviewed(items: &[KirObject], kind: &str) -> (usize, usize, usize) {
    let (mut ok, mut edited, mut rejected) = (0, 0, 0);
    for o in items.iter().filter(|o| kind_of(o) == Some(kind)) {
        match s(o, "status").as_str() {
            "confirmed" if o.properties.keys().any(|k| k.starts_with("expert_")) => edited += 1,
            "confirmed" => ok += 1,
            "rejected" => rejected += 1,
            _ => {}
        }
    }
    (ok, edited, rejected)
}

/// Where an item's evidence is: (path, line) per citation.
type EvidenceOf<'a> = &'a dyn Fn(&KirObject) -> Vec<(String, Option<u32>)>;

struct EnumScore {
    gold_codes: usize,
    covered: usize,
    correct: usize,
    misses: Vec<String>,
    wrong: Vec<String>,
}

/// Enum meanings against the gold set: coverage = gold codes with any recovered label;
/// accuracy = labels that agree.
fn enum_score(gold: &GoldSet, enums: &[&KirObject]) -> EnumScore {
    let mut gold_codes = 0;
    let mut covered = 0;
    let mut correct = 0;
    let mut enum_misses = Vec::new();
    let mut wrong = Vec::new();
    for g in &gold.enums {
        for (code, label) in &g.values {
            gold_codes += 1;
            let found = enums.iter().find(|e| {
                s(e, "table").eq_ignore_ascii_case(&g.table)
                    && s(e, "column").eq_ignore_ascii_case(&g.column)
                    && same_value(code, &s(e, "value"))
            });
            match found.map(|e| s(e, "label")).filter(|l| !l.is_empty()) {
                Some(l) => {
                    covered += 1;
                    let (a, b) = (norm_label(&l), norm_label(label));
                    if a == b || a.contains(&b) || b.contains(&a) {
                        correct += 1;
                    } else {
                        wrong.push(format!(
                            "{}.{} = {code}: gold `{label}`, recovered `{l}`",
                            g.table, g.column
                        ));
                    }
                }
                None => enum_misses.push(format!("{}.{} = {code} ({label})", g.table, g.column)),
            }
        }
    }
    EnumScore {
        gold_codes,
        covered,
        correct,
        misses: enum_misses,
        wrong,
    }
}

/// The words a cited line should mention for the citation to count.
fn evidence_needles(o: &KirObject) -> Vec<String> {
    match kind_of(o) {
        Some(k) if k == CONCEPT => p(o, "predicates")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .filter_map(|x| x.split_whitespace().next())
                    .map(|t| t.rsplit('.').next().unwrap_or(t).to_lowercase())
                    .collect()
            })
            .unwrap_or_default(),
        // A meaning is cited where it is stated: the column's comment or the lookup table's
        // seed row, which names the label, not necessarily the referencing column.
        _ => [s(o, "column"), s(o, "label")]
            .into_iter()
            .filter(|n| !n.is_empty())
            .map(|n| n.to_lowercase())
            .collect(),
    }
}

/// Evidence validity (no gold needed): does the cited line exist and mention the column or the
/// view/table it is about? Returns (citations, valid ones, the first 25 invalid ones).
fn evidence_validity(
    concepts: &[&KirObject],
    enums: &[&KirObject],
    evidence_of: EvidenceOf<'_>,
    cwd: &Path,
) -> (usize, usize, Vec<String>) {
    let mut refs = 0;
    let mut valid = 0;
    let mut invalid: Vec<String> = Vec::new();
    let mut files: HashMap<String, Option<Vec<String>>> = HashMap::new();
    for o in concepts.iter().chain(enums.iter()) {
        let needles = evidence_needles(o);
        // A multi-row `VALUES` list is cited at its `INSERT` line; its rows follow.
        let span = if kind_of(o) == Some(CONCEPT) { 4 } else { 12 };
        for (path, line) in evidence_of(o) {
            let Some(line) = line else { continue };
            refs += 1;
            let lines = files.entry(path.clone()).or_insert_with(|| {
                std::fs::read_to_string(cwd.join(&path))
                    .ok()
                    .map(|t| t.lines().map(str::to_lowercase).collect())
            });
            let Some(lines) = lines else {
                if invalid.len() < 25 {
                    invalid.push(format!("{path}:{line} — file not found"));
                }
                continue;
            };
            // Seed rows and comments cite their statement's first line; allow a short window.
            let window = lines
                .iter()
                .skip(line.saturating_sub(1) as usize)
                .take(span)
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            // Alphanumerics only: `EC_HOT_LEAD` cites the label "hot lead".
            let squash = |t: &str| {
                t.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            };
            let window_sq = squash(&window);
            if needles.is_empty()
                || needles.iter().any(|n| {
                    window.contains(n.as_str())
                        || (!squash(n).is_empty() && window_sq.contains(&squash(n)))
                })
            {
                valid += 1;
            } else if invalid.len() < 25 {
                invalid.push(format!(
                    "{path}:{line} cited for {} ({})",
                    o.name,
                    needles.join("/")
                ));
            }
        }
    }
    (refs, valid, invalid)
}

/// Score `items` against `gold`. `evidence_of` yields an item's `(path, line)` evidence; `cwd`
/// is where those paths are checked for evidence validity.
pub fn score(
    gold: &GoldSet,
    items: &[KirObject],
    evidence_of: impl Fn(&KirObject) -> Vec<(String, Option<u32>)>,
    cwd: &Path,
) -> Value {
    let concepts: Vec<&KirObject> = items
        .iter()
        .filter(|o| kind_of(o) == Some(CONCEPT))
        .collect();
    let enums: Vec<&KirObject> = items
        .iter()
        .filter(|o| kind_of(o) == Some(ENUM_MEANING))
        .collect();
    let gaps: Vec<&KirObject> = items.iter().filter(|o| kind_of(o) == Some(GAP)).collect();

    // Concepts: a gold concept is found when a recovered definition has exactly its atoms.
    let recovered_defs: Vec<BTreeSet<String>> = concepts
        .iter()
        .map(|c| predicate_atoms(&s(c, "definition")))
        .collect();
    let mut concept_hits = 0;
    let mut concept_misses = Vec::new();
    let mut matched_recovered: BTreeSet<usize> = BTreeSet::new();
    for g in &gold.concepts {
        let atoms = predicate_atoms(&g.predicate);
        match recovered_defs.iter().position(|d| *d == atoms) {
            Some(i) => {
                concept_hits += 1;
                matched_recovered.insert(i);
            }
            None => concept_misses.push(format!("{} — {}", g.name, g.predicate)),
        }
    }

    // Enum meanings: coverage = gold codes with any recovered label; accuracy = labels that agree.
    let EnumScore {
        gold_codes,
        covered,
        correct,
        misses: enum_misses,
        wrong,
    } = enum_score(gold, &enums);

    // Gaps: known unknowns reported as gaps.
    let mut gap_hits = 0;
    let mut gap_misses = Vec::new();
    for g in &gold.known_unknowns {
        let hit = gaps.iter().any(|x| {
            s(x, "table").eq_ignore_ascii_case(&g.table)
                && s(x, "column").eq_ignore_ascii_case(&g.column)
                && same_value(&g.value, &s(x, "value"))
        });
        if hit {
            gap_hits += 1;
        } else {
            gap_misses.push(format!("{}.{} = {}", g.table, g.column, g.value));
        }
    }

    // Evidence validity (no gold needed): does the cited line exist and mention the column or the
    // view/table it is about?
    let (refs, valid, invalid) = evidence_validity(&concepts, &enums, &evidence_of, cwd);

    let explained = enums.iter().filter(|e| !s(e, "label").is_empty()).count();

    // RFC 0170 §5 metrics that need no gold set, only human reviews (Phase 2).
    let (c_ok, c_edit, c_rej) = reviewed(items, CONCEPT);
    let (g_ok, g_edit, g_rej) = reviewed(items, GAP);
    json!({
        "gold": {"concepts": gold.concepts.len(), "enum_codes": gold_codes, "known_unknowns": gold.known_unknowns.len()},
        "recovered": {"concepts": concepts.len(), "enum_values": enums.len(), "gaps": gaps.len()},
        "metrics": {
            "concept_recall": {"value": ratio(concept_hits, gold.concepts.len()),
                "detail": format!("{concept_hits} of {} gold concepts recovered with exactly their predicate", gold.concepts.len())},
            "concept_precision_vs_gold": {"value": ratio(matched_recovered.len(), concepts.len()),
                "detail": format!("{} of {} recovered concepts are in the gold set (a lower bound unless the gold set is exhaustive)", matched_recovered.len(), concepts.len())},
            "enum_coverage_gold": {"value": ratio(covered, gold_codes),
                "detail": format!("{covered} of {gold_codes} gold codes have a meaning hypothesis")},
            "enum_label_accuracy": {"value": ratio(correct, covered),
                "detail": format!("{correct} of {covered} recovered labels agree with the gold label")},
            "enum_coverage_all": {"value": ratio(explained, enums.len()),
                "detail": format!("{explained} of {} recovered coded values have at least one meaning", enums.len())},
            "gap_recall": {"value": ratio(gap_hits, gold.known_unknowns.len()),
                "detail": format!("{gap_hits} of {} known unknowns reported as gaps", gold.known_unknowns.len())},
            "definition_precision_reviewed": {"value": ratio(c_ok, c_ok + c_edit + c_rej),
                "detail": format!("{c_ok} of {} reviewed concepts accepted without edits ({c_edit} edited, {c_rej} rejected)", c_ok + c_edit + c_rej)},
            "gap_usefulness_reviewed": {"value": ratio(g_ok + g_edit, g_ok + g_edit + g_rej),
                "detail": format!("{} of {} reviewed gaps confirmed as real unknowns", g_ok + g_edit, g_ok + g_edit + g_rej)},
            "evidence_validity": {"value": ratio(valid, refs),
                "detail": format!("{valid} of {refs} cited lines exist and mention what they are cited for")},
        },
        "misses": {"concepts": concept_misses, "enum_codes": enum_misses, "wrong_labels": wrong, "known_unknowns": gap_misses, "invalid_evidence (first 25)": invalid},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 0270 R4: `[semantics] ontology` takes a SKOS file in Turtle beside the YAML list, and
    /// the two give the same vocabulary — so the same suggestions, which stay suggestions.
    #[test]
    fn a_skos_vocabulary_loads_as_its_yaml_equivalent() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(
            dir.join("terms.ttl"),
            "@prefix skos: <http://www.w3.org/2004/02/skos/core#> .\n\
             @prefix schema: <https://schema.org/> .\n\
             schema:Invoice a skos:Concept ; skos:prefLabel \"Invoice\"@en ; skos:altLabel \"bill\"@en .\n\
             schema:Order skos:prefLabel \"Order\"@en .\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("terms.yaml"),
            "prefixes:\n  schema: https://schema.org/\nterms:\n  - id: schema:Invoice\n    label: Invoice\n    synonyms: [bill]\n  - id: schema:Order\n    label: Order\n",
        )
        .unwrap();
        let load = |file: &str| {
            let mut config = EkosConfig::default();
            config.semantics.ontology = Some(file.into());
            load_vocabulary(&config, dir)
        };
        let from_skos = load("terms.ttl").unwrap();
        assert_eq!(from_skos, load("terms.yaml").unwrap());
        assert_eq!(from_skos.suggest("bills")[0].id, "schema:Invoice");
        assert_eq!(from_skos.suggest("bills")[0].match_type, "close");

        std::fs::write(dir.join("broken.ttl"), "schema:Invoice skos:prefLabel").unwrap();
        let broken = load("broken.ttl").unwrap_err().to_string();
        assert!(
            broken.contains("broken.ttl") && broken.contains("line 1"),
            "{broken}"
        );
        // RDF/XML is named and refused without being read: the file does not even exist.
        let xml = load("thesaurus.rdf").unwrap_err().to_string();
        assert!(xml.contains("RDF/XML") && xml.contains("Turtle"), "{xml}");
        assert!(
            load("absent.ttl")
                .unwrap_err()
                .to_string()
                .contains("reading")
        );
        assert_eq!(
            load_vocabulary(&EkosConfig::default(), dir).unwrap(),
            Default::default()
        );
    }

    /// Issue #19: a commit subject holding a secret reaches the ledger only as a placeholder,
    /// and an excluded file is never blamed.
    #[test]
    fn git_blame_redacts_summaries_and_skips_excluded_paths() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(dir.path().join("schema.sql"), "CREATE TABLE t (a int);\n").unwrap();
        std::fs::write(dir.path().join("prod.sql"), "CREATE TABLE p (a int);\n").unwrap();
        git(&["add", "."]);
        git(&[
            "commit",
            "-q",
            "-m",
            "rotate AKIAIOSFODNN7EXAMPLE before prod",
        ]);

        let redaction = RedactionConfig {
            extra_patterns: Vec::new(),
            extra_excluded_globs: vec!["prod.sql".into()],
        };
        let blame = GitBlame::new(dir.path(), redaction).expect("a git repository");
        let hits = blame.blame("schema.sql", &[1]);
        assert_eq!(hits.len(), 1);
        assert!(
            !hits[0].summary.contains("AKIAIOSFODNN7EXAMPLE"),
            "{:?}",
            hits[0]
        );
        assert!(hits[0].summary.contains("[REDACTED:aws-access-key-id]"));
        assert!(blame.blame("prod.sql", &[1]).is_empty());
    }

    /// RFC 0252 §3.2(b): a literal's introduction is the oldest commit of the line's unbroken run
    /// of versions naming it — not the commit that last touched the line, and not an older
    /// version that named another value.
    #[test]
    fn a_literal_is_dated_by_the_commit_that_put_it_on_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str], when: &str| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .env("GIT_AUTHOR_DATE", when)
                .env("GIT_COMMITTER_DATE", when)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        let write = |text: &str| std::fs::write(dir.path().join("q.sql"), text).unwrap();
        git(&["init", "-q"], "2019-01-01T00:00:00Z");
        write("SELECT 1;\nWHERE status = 2\nAND kind = 'A'\n");
        git(&["add", "."], "2019-01-01T00:00:00Z");
        git(&["commit", "-q", "-m", "first"], "2019-01-01T00:00:00Z");
        // Line 2 now names 7 (not 2); line 3 is touched without changing its literal.
        write("SELECT 1;\nWHERE status = 7\nAND kind = 'A' -- AKIAIOSFODNN7EXAMPLE\n");
        git(
            &["commit", "-qam", "seven AKIAIOSFODNN7EXAMPLE"],
            "2021-05-01T00:00:00Z",
        );
        write("-- header\nSELECT 1;\nWHERE status = 7\nAND kind = 'A' -- AKIAIOSFODNN7EXAMPLE\n");
        git(&["commit", "-qam", "header"], "2023-03-01T00:00:00Z");

        let blame = GitBlame::new(dir.path(), RedactionConfig::default()).unwrap();
        let seven = blame.introduced("q.sql", 3, "7").expect("dated");
        assert!(seven.date.starts_with("2021-05-01"), "{seven:?}");
        assert!(!seven.summary.contains("AKIA"), "redacted: {seven:?}");
        let a = blame.introduced("q.sql", 4, "'A'").expect("dated");
        assert!(a.date.starts_with("2019-01-01"), "{a:?}");
        // The line does not name 2 any more: no answer, not the old commit.
        assert_eq!(blame.introduced("q.sql", 3, "2"), None);
        assert_eq!(blame.introduced("missing.sql", 1, "7"), None);

        // Saved at this HEAD, read back without walking history (the file is gone: only the saved
        // answer can give it); a new commit drops them.
        let saved = dir.path().join("dates.json");
        blame.save_dates(&saved);
        std::fs::remove_file(dir.path().join("q.sql")).unwrap();
        let again = GitBlame::new(dir.path(), RedactionConfig::default())
            .unwrap()
            .with_saved_dates(&saved);
        assert_eq!(again.introduced("q.sql", 3, "7"), Some(seven));
        assert_eq!(again.introduced("q.sql", 3, "2"), None);
        git(&["commit", "-qam", "drop q"], "2024-01-01T00:00:00Z");
        let moved = GitBlame::new(dir.path(), RedactionConfig::default())
            .unwrap()
            .with_saved_dates(&saved);
        assert_eq!(moved.introduced("q.sql", 3, "7"), None);
    }

    #[test]
    fn a_literal_is_a_whole_token() {
        assert!(names_literal("WHERE status = 7)", "7"));
        assert!(!names_literal("WHERE status = 17", "7"));
        assert!(!names_literal("WHERE x7 = 1", "7"));
        assert!(!names_literal("WHERE a = 7.5", "7"));
        assert!(names_literal("IN ('A', 'B')", "'A'"));
        assert!(!names_literal("IN (A)", "'A'"));
        assert!(names_literal("CASE WHEN c = -1", "-1"));
    }

    #[test]
    fn porcelain_reports_each_line_with_its_commit_details_once_given() {
        let sha_a = "a".repeat(40);
        let sha_b = "b".repeat(40);
        let out = format!(
            "{sha_a} 10 12 1\nauthor Ann\nauthor-mail <a@x>\nauthor-time 1600000000\nauthor-tz +0000\n\
             summary exclude suspended accounts\nfilename x.sql\n\tWHERE status <> 3\n\
             {sha_b} 3 40 1\nauthor Bob\nauthor-time 1500000000\nsummary initial schema\nfilename x.sql\n\t  AND x\n\
             {sha_a} 11 13 1\nfilename x.sql\n\t  AND y\n\
             {zero} 1 50 1\nauthor Not Committed Yet\nauthor-time 1700000000\nsummary Version of x.sql from x.sql\nfilename x.sql\n\tz\n",
            zero = "0".repeat(40)
        );
        let hits = parse_porcelain(&out);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert_eq!(hits[0].line, 12);
        assert_eq!(hits[0].summary, "exclude suspended accounts");
        assert_eq!(hits[0].author, "Ann");
        assert!(hits[0].date.starts_with("2020-09-13"));
        assert_eq!(hits[1].sha, sha_b);
        // The repeated commit carries the details from its first appearance.
        assert_eq!(hits[2].line, 13);
        assert_eq!(hits[2].summary, "exclude suspended accounts");
    }

    #[test]
    fn predicate_atoms_ignore_case_spacing_and_order() {
        assert_eq!(
            predicate_atoms("ar.approved IS TRUE AND  ar.amount_bc > 0"),
            predicate_atoms("ar.amount_bc > 0 and ar.approved is true")
        );
        assert_eq!(
            predicate_atoms("t.d BETWEEN 1 AND 5 AND t.x IS NULL").len(),
            2,
            "{:?}",
            predicate_atoms("t.d BETWEEN 1 AND 5 AND t.x IS NULL")
        );
    }

    #[test]
    fn scoring_counts_hits_and_reports_misses() {
        let mk = |kind: &str, name: &str, props: Value| {
            let mut o = KirObject::new(name, business_semantics::object_kind(kind));
            for (k, v) in props.as_object().unwrap() {
                o.properties.insert(k.clone(), v.clone());
            }
            o
        };
        let items = vec![
            mk(
                CONCEPT,
                "PartsNotObsolete",
                json!({"definition": "parts.obsolete IS FALSE",
                "predicates": ["parts.obsolete IS FALSE"]}),
            ),
            mk(
                ENUM_MEANING,
                "e1",
                json!({"table": "ec", "column": "cls", "value": "2", "label": "Customer"}),
            ),
            mk(
                ENUM_MEANING,
                "e2",
                json!({"table": "ec", "column": "cls", "value": "1", "label": "Seller"}),
            ),
            mk(
                ENUM_MEANING,
                "e3",
                json!({"table": "a", "column": "k", "value": "'Z'", "label": null}),
            ),
            mk(
                GAP,
                "g",
                json!({"table": "a", "column": "k", "value": "'Z'"}),
            ),
        ];
        let gold: GoldSet = serde_yaml::from_str(
            "concepts:\n  - {name: Active part, predicate: parts.obsolete is false}\n  - {name: Open, predicate: oe.closed IS FALSE}\n\
             enums:\n  - {table: ec, column: cls, values: {'1': Vendor, '2': customer, '3': Employee}}\n\
             known_unknowns:\n  - {table: a, column: k, value: Z}\n",
        )
        .unwrap();
        let r = score(&gold, &items, |_| Vec::new(), Path::new("."));
        assert_eq!(r["metrics"]["concept_recall"]["value"], json!(0.5));
        assert_eq!(r["metrics"]["enum_coverage_gold"]["value"], json!(0.667));
        assert_eq!(r["metrics"]["enum_label_accuracy"]["value"], json!(0.5));
        assert_eq!(r["metrics"]["gap_recall"]["value"], json!(1.0));
        assert_eq!(r["misses"]["wrong_labels"].as_array().unwrap().len(), 1);
    }

    /// RFC 0170 Phase 2: promotion stays human-only.
    #[test]
    fn no_mcp_code_can_reach_the_review_lifecycle() {
        let mcp = include_str!("mcp.rs");
        assert!(
            !mcp.contains("semantics_review"),
            "semantics review must stay CLI-only"
        );
        assert!(!mcp.contains("semantics::review"));
        assert!(
            !mcp.contains("import::linkml"),
            "LinkML import records human decisions"
        );
        assert!(
            !mcp.contains("import::ossie") && !mcp.contains("plan_ossie"),
            "an Apache Ossie import records human decisions (RFC 0245)"
        );
    }

    /// The commit step end to end over a real fact ledger: a review survives an unchanged re-run
    /// (which writes nothing), and a changed source flips it to `needs_review`.
    #[tokio::test]
    async fn a_review_holds_until_the_evidence_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EkosConfig::default();
        config.semantics.enabled = true;
        config.semantics.rationale = false;
        let ledger = ekos_ledger::FactLedger::open(&dir.path().join(".ekos/ledger/facts")).unwrap();

        let mut parts = KirObject::new("parts", ekos_kir::ObjectKind::Table);
        parts.properties.insert(
            "columns".into(),
            json!([{"name": "obsolete", "data_type": "BOOLEAN"}]),
        );
        ledger.append_object(&parts).unwrap();
        let carrier = |name: &str, op: &str| {
            let mut o = KirObject::new(
                name,
                ekos_kir::ObjectKind::Custom("ProcedureStatement".into()),
            );
            o.id = KirId(uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_URL,
                name.as_bytes(),
            ));
            o.properties
                .insert("source_path".into(), json!("sql/x.sql"));
            o.properties.insert(
                "predicates".into(),
                json!([{"relation": "parts", "column": "obsolete", "op": op,
                        "clause": "where", "top_level": true, "line": 3}]),
            );
            o
        };
        ledger.append_object(&carrier("a#1", "is_false")).unwrap();
        ledger.append_object(&carrier("b#1", "is_false")).unwrap();

        let (_, first) = commit_step(&config, dir.path(), &ledger, true)
            .await
            .unwrap()
            .unwrap();
        assert!(first > 0);
        let items: Vec<KirObject> = ledger
            .all_objects()
            .unwrap()
            .into_iter()
            .filter(|o| kind_of(o) == Some(CONCEPT))
            .collect();
        assert_eq!(items.len(), 1);
        let reviewed =
            semantics_review::apply_review(&items[0], &Decision::Confirm, "ann", "t", None)
                .unwrap();
        ledger.append_object(&reviewed).unwrap();

        let (_, again) = commit_step(&config, dir.path(), &ledger, true)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again, 0, "an unchanged re-run writes nothing");
        assert_eq!(
            ledger.get_object(&reviewed.id).unwrap().unwrap().properties["status"],
            json!("confirmed")
        );

        // One routine changes its filter: the concept rests on different evidence now.
        ledger
            .append_object(&carrier("b#1", "is_not_true"))
            .unwrap();
        ledger.append_object(&carrier("c#1", "is_false")).unwrap();
        commit_step(&config, dir.path(), &ledger, true)
            .await
            .unwrap();
        let after = ledger.get_object(&reviewed.id).unwrap().unwrap();
        assert_eq!(after.properties["status"], json!("needs_review"));
        assert_eq!(
            after.properties["previous_review"]["status"],
            json!("confirmed")
        );
    }

    /// RFC 0170 Phase 4: agents get status in words, confirmed first, and an explicit "nothing
    /// found" instead of an empty list to improvise from.
    #[tokio::test]
    async fn agent_lookup_states_the_status_and_never_returns_rejected_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EkosConfig::default();
        config.semantics.enabled = true;
        config.semantics.rationale = false;
        let ledger = ekos_ledger::FactLedger::open(&dir.path().join(".ekos/ledger/facts")).unwrap();
        let mut parts = KirObject::new("parts", ekos_kir::ObjectKind::Table);
        parts.properties.insert(
            "columns".into(),
            json!([{"name": "obsolete", "data_type": "BOOLEAN"},
                   {"name": "assembly", "data_type": "BOOLEAN"}]),
        );
        ledger.append_object(&parts).unwrap();
        for (name, col) in [
            ("a#1", "obsolete"),
            ("b#1", "obsolete"),
            ("c#1", "assembly"),
            ("d#1", "assembly"),
        ] {
            let mut o = KirObject::new(
                name,
                ekos_kir::ObjectKind::Custom("ProcedureStatement".into()),
            );
            o.id = KirId(uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_URL,
                name.as_bytes(),
            ));
            o.properties
                .insert("source_path".into(), json!("sql/x.sql"));
            o.properties.insert(
                "predicates".into(),
                json!([{"relation": "parts", "column": col, "op": "is_false",
                        "clause": "where", "top_level": true, "line": 3}]),
            );
            ledger.append_object(&o).unwrap();
        }
        commit_step(&config, dir.path(), &ledger, true)
            .await
            .unwrap();
        let items = items_in(&config, dir.path(), &ledger).unwrap();
        let find = |n: &str| items.iter().find(|o| o.name == n).unwrap().clone();
        let confirmed = semantics_review::apply_review(
            &find("PartsNotObsolete"),
            &Decision::Edit {
                name: Some("ActivePart".into()),
                description: None,
                label: None,
            },
            "ann",
            "t",
            None,
        )
        .unwrap();
        ledger.append_object(&confirmed).unwrap();
        let rejected = semantics_review::apply_review(
            &find("PartsNotAssembly"),
            &Decision::Reject,
            "ann",
            "t",
            Some("plumbing"),
        )
        .unwrap();
        ledger.append_object(&rejected).unwrap();

        let r = agent_lookup(&config, dir.path(), &ledger, "Parts", 10, false).unwrap();
        let results = r["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{r}");
        assert_eq!(results[0]["name"], json!("ActivePart"));
        assert_eq!(results[0]["recovered_name"], json!("PartsNotObsolete"));
        assert!(
            results[0]["status_means"]
                .as_str()
                .unwrap()
                .starts_with("CONFIRMED")
        );
        assert_eq!(r["untrusted"], json!(true));

        let all = agent_lookup(&config, dir.path(), &ledger, "parts", 10, true).unwrap();
        assert_eq!(all["results"].as_array().unwrap().len(), 2);

        let none = agent_lookup(&config, dir.path(), &ledger, "invoice", 10, false).unwrap();
        assert_eq!(none["no_semantics_found"], json!(true));
        assert!(agent_lookup(&config, dir.path(), &ledger, "  ", 10, false).is_err());

        let g = agent_gaps(&config, dir.path(), &ledger, Some("parts"), 20).unwrap();
        assert!(g["open_questions"].is_array());
    }

    /// The template's own body must parse as an (empty) gold set.
    #[test]
    fn the_gold_template_is_a_valid_empty_gold_set() {
        let dir = tempfile::tempdir().unwrap();
        let config = EkosConfig::default();
        let ledger = ekos_ledger::FactLedger::open(&dir.path().join(".ekos/ledger/facts")).unwrap();
        let mut t = KirObject::new("oe", ekos_kir::ObjectKind::Table);
        t.properties.insert(
            "columns".into(),
            json!([{"name": "oe_class_id"}, {"name": "closed"}]),
        );
        ledger.append_object(&t).unwrap();
        drop(ledger);
        let out = dir.path().join("gold.yaml");
        gold_template(&config, dir.path(), &[], Some(&out)).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("# oe: oe_class_id, closed"));
        let g: GoldSet = serde_yaml::from_str(&text).unwrap();
        assert!(g.concepts.is_empty() && !g.meta.written_before_seeing_output);
        // Filling in the template in place must set the gold set's own fields.
        let filled = text.replace("author: \"\"", "author: \"Ann\"").replace(
            "written_before_seeing_output: false",
            "written_before_seeing_output: true",
        );
        let g: GoldSet = serde_yaml::from_str(&filled).unwrap();
        assert_eq!(g.meta.author.as_deref(), Some("Ann"));
        assert!(g.meta.written_before_seeing_output);
    }

    #[test]
    fn kind_names_are_forgiving() {
        assert_eq!(kind_filter("concepts").unwrap(), CONCEPT);
        assert_eq!(kind_filter("Enum").unwrap(), ENUM_MEANING);
        assert!(kind_filter("tables").is_err());
    }
}
