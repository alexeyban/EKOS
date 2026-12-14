//! `ekos docs generate --layout estate` — RFC 0214, source-estate documentation.
//!
//! The pages are `ekos_docs_gen::estate` (pure); this file reads the ledger (read-only), the
//! review state (RFC 0213: scope and sign-offs), the committed manifest (provenance) and each
//! source's licence file, then writes the pages with RFC 0208's file rules: manual sections are
//! carried over, an unchanged file is not rewritten, an estate page no longer produced is
//! deleted, and a page without the estate marker (hand-written, or another generator's) is never
//! touched.

use super::store::open_store_read_only;
use anyhow::{Context, Result};
use ekos_compiler_core::EkosConfig;
use ekos_docs_gen::estate::{self, EstateInput, Provenance, ScopeEntry, SubjectLine};
use ekos_semantic::review::SignState;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The front-matter line only estate pages carry; deletion keys on it.
const MARKER: &str = "ekos_estate_version:";

/// What a run wrote.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub written: Vec<String>,
    pub unchanged: Vec<String>,
    pub removed: Vec<String>,
}

/// Each source's and database's licence: `[docs-estate] licences` first, then the licence file at
/// a source's root, else `unknown`.
pub fn licences(config: &EkosConfig, cwd: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for s in &config.sources {
        let root = if s.path.is_absolute() {
            s.path.clone()
        } else {
            cwd.join(&s.path)
        };
        out.insert(
            s.name.clone(),
            licence_at(&root).unwrap_or("unknown").to_string(),
        );
    }
    for d in &config.databases {
        out.insert(d.name.clone(), "unknown".to_string());
    }
    for (k, v) in &config.docs_estate.licences {
        out.insert(k.clone(), v.clone());
    }
    out
}

fn licence_at(root: &Path) -> Option<&'static str> {
    let mut names: Vec<_> = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| {
            let u = n.to_ascii_uppercase();
            u.starts_with("LICENSE") || u.starts_with("LICENCE") || u.starts_with("COPYING")
        })
        .collect();
    names.sort();
    names.iter().find_map(|n| {
        let text = std::fs::read_to_string(root.join(n)).ok()?;
        estate::detect_licence(&text)
    })
}

/// `[docs-estate] exclude`: whether `pattern` (`*` = any run, case ignored) matches `name`.
fn name_matches(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.replace('"', "").to_lowercase().chars().collect();
    // Greedy wildcard match with backtracking to the last `*`.
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && p[i] != '*' && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// The objects and relationships without the tables and views `[docs-estate] exclude` names, and
/// without the relationships that touch one.
fn without_excluded(
    patterns: &[String],
    objects: Vec<ekos_kir::KirObject>,
    relationships: Vec<ekos_kir::KirRelationship>,
) -> (Vec<ekos_kir::KirObject>, Vec<ekos_kir::KirRelationship>) {
    if patterns.is_empty() {
        return (objects, relationships);
    }
    let (left_out, kept): (Vec<_>, Vec<_>) = objects.into_iter().partition(|o| {
        let table_or_view = match &o.kind {
            ekos_kir::ObjectKind::Table => true,
            ekos_kir::ObjectKind::Custom(k) => k == "View",
            _ => false,
        };
        table_or_view && patterns.iter().any(|p| name_matches(p, &o.name))
    });
    let gone: std::collections::HashSet<_> = left_out.iter().map(|o| o.id).collect();
    let relationships = relationships
        .into_iter()
        .filter(|r| !gone.contains(&r.from) && !gone.contains(&r.to))
        .collect();
    (kept, relationships)
}

/// Scope per lower-case table name, from the review's scope items.
fn scope_from(items: &[ekos_semantic::review::Item]) -> BTreeMap<String, ScopeEntry> {
    let mut out = BTreeMap::new();
    for i in items {
        let Some(table) = i.facts.get("table").and_then(Value::as_str) else {
            continue;
        };
        let decided = i
            .decision
            .as_ref()
            .and_then(|d| d.get("scope"))
            .and_then(Value::as_str);
        let verdict = decided.or(i.proposed.as_deref()).unwrap_or("in");
        out.insert(
            table.to_ascii_lowercase(),
            ScopeEntry {
                in_scope: verdict == "in",
                class: i
                    .facts
                    .get("class")
                    .and_then(Value::as_str)
                    .unwrap_or("unclassified")
                    .to_string(),
                decided: decided.is_some(),
            },
        );
    }
    out
}

/// Carry each manual section's body from `old` into `new`.
fn keep_manual(new: &str, old: &str) -> String {
    const OPEN: &str = "<!-- ekos:manual id=\"";
    const CLOSE: &str = "<!-- /ekos:manual -->";
    let sections = |text: &str| -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut rest = text;
        while let Some(i) = rest.find(OPEN) {
            let after = &rest[i + OPEN.len()..];
            let Some(q) = after.find("\" -->\n") else {
                break;
            };
            let id = after[..q].to_string();
            let body_start = &after[q + "\" -->\n".len()..];
            let Some(end) = body_start.find(CLOSE) else {
                break;
            };
            out.insert(id, body_start[..end].to_string());
            rest = &body_start[end + CLOSE.len()..];
        }
        out
    };
    let old = sections(old);
    if old.is_empty() {
        return new.to_string();
    }
    let mut out = String::with_capacity(new.len());
    let mut rest = new;
    while let Some(i) = rest.find(OPEN) {
        let after = &rest[i + OPEN.len()..];
        let (Some(q), Some(end)) = (after.find("\" -->\n"), after.find(CLOSE)) else {
            break;
        };
        let id = &after[..q];
        out.push_str(&rest[..i + OPEN.len() + q + "\" -->\n".len()]);
        let body = &after[q + "\" -->\n".len()..end];
        out.push_str(old.get(id).map_or(body, String::as_str));
        out.push_str(CLOSE);
        rest = &after[end + CLOSE.len()..];
    }
    out.push_str(rest);
    out
}

/// Under the state directory: the latest estate generation — where, how many pages, when
/// (RFC 0218). The workflow's step 2 reads it.
pub const RECORD: &str = "docs/estate.json";

/// Write `pages` under `out` (RFC 0208's file rules).
pub fn write_pages(out: &Path, pages: &[estate::EstatePage]) -> Result<Written> {
    let files: Vec<(String, String)> = pages
        .iter()
        .map(|p| (p.path.clone(), p.body.clone()))
        .collect();
    write_files(out, &files, &[MARKER])
}

/// Write `(path, text)` files under `out`: manual sections are carried over, an unchanged file is
/// not rewritten, and a Markdown page no longer produced is deleted only when its front matter
/// carries one of `markers` (a hand-written page, or another generator's, is never touched).
pub fn write_files(out: &Path, files: &[(String, String)], markers: &[&str]) -> Result<Written> {
    write_files_with(out, files, markers, |_| {})
}

/// [`write_files`], with `finish` run over every page's final text (manual sections carried
/// over and settled) before anything is compared or written: a page made from the others, such
/// as the guide's attention page, is then written once, and only when it changed.
pub fn write_files_with(
    out: &Path,
    files: &[(String, String)],
    markers: &[&str],
    finish: impl FnOnce(&mut [(String, String)]),
) -> Result<Written> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut w = Written::default();
    let mut produced = BTreeSet::new();
    let mut olds = Vec::with_capacity(files.len());
    let mut settled = Vec::with_capacity(files.len());
    for (path, body) in files {
        if !produced.insert(path.clone()) {
            anyhow::bail!("two pages share the path {path}");
        }
        let old = std::fs::read_to_string(out.join(path)).ok();
        let text = match &old {
            // RFC 0298 §4.4: a narrated block a person reviewed stays while its facts do.
            Some(o) => ekos_docs_gen::narrate::keep_reviewed(&keep_manual(body, o), o),
            None => body.clone(),
        };
        // RFC 0298 §4.5: a section nobody filled renders nothing.
        let text = if path.ends_with(".md") {
            ekos_docs_gen::md::settle_manual(&text)
        } else {
            text
        };
        olds.push(old);
        settled.push((path.clone(), text));
    }
    finish(&mut settled);
    for ((path, text), old) in settled.into_iter().zip(olds) {
        if old.as_deref() == Some(text.as_str()) {
            w.unchanged.push(path);
            continue;
        }
        let target = out.join(&path);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&target, text)?;
        w.written.push(path);
    }
    let mut stack = vec![out.to_path_buf()];
    let mut dirs = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let path = e.path();
            if path.is_dir() {
                dirs.push(path.clone());
                stack.push(path);
                continue;
            }
            let rel = path
                .strip_prefix(out)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if !rel.ends_with(".md") || produced.contains(&rel) {
                continue;
            }
            let head: String = std::fs::read_to_string(&path)
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect();
            if head.starts_with("---") && markers.iter().any(|m| head.contains(m)) {
                std::fs::remove_file(&path)?;
                w.removed.push(rel);
            }
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        if std::fs::read_dir(&d)
            .map(|mut i| i.next().is_none())
            .unwrap_or(false)
        {
            let _ = std::fs::remove_dir(&d);
        }
    }
    w.written.sort();
    w.unchanged.sort();
    w.removed.sort();
    Ok(w)
}

/// RFC 0233: the integrity index as the estate's Findings page shows it — the headline numbers
/// and the error and warning findings (not reachability notes or coverage gaps).
fn integrity_summary(index: &super::check::Index) -> estate::IntegritySummary {
    use ekos_semantic::xref::{DiagnosticKind, Severity};
    let m = &index.report.metrics;
    let pct = |r: Option<f64>| r.map_or_else(|| "—".to_string(), |r| format!("{:.1}%", r * 100.0));
    estate::IntegritySummary {
        computed_at: Some(index.computed_at.format("%Y-%m-%d %H:%M UTC").to_string()),
        resolution: m.resolution_rate,
        cross_system_resolution: m.cross_system_resolution_rate,
        cycles: m.cycles,
        orphans: m.orphans.iter().map(|(k, n)| (k.clone(), *n)).collect(),
        reachability: m
            .reachability
            .iter()
            .map(|(f, r)| {
                let line = match &r.unsupported_because {
                    Some(why) => format!("unsupported: {why}"),
                    None => format!(
                        "{} of {} routines reachable ({}), {} unreachable, {} dynamic ({})",
                        r.reachable,
                        r.symbols,
                        pct(r.reachability_coverage),
                        r.unreachable,
                        r.dynamic,
                        pct(r.dynamic_share)
                    ),
                };
                (f.clone(), line)
            })
            .collect(),
        findings: index
            .report
            .diagnostics
            .iter()
            .filter(|d| d.severity >= Severity::Warning && !d.coverage_gap)
            .filter(|d| d.kind != DiagnosticKind::DynamicReferenceUnknown)
            .take(500)
            .map(|d| estate::IntegrityRow {
                severity: d.severity.as_str().to_string(),
                kind: d.kind.as_str().to_string(),
                target: d.target_spec.written.clone(),
                location: match (&d.source.file, d.source.line) {
                    (Some(f), Some(l)) => format!("{f}:{l}"),
                    (Some(f), None) => f.clone(),
                    _ => format!("{} {}", d.source.object_kind, d.source.object_name),
                },
                reason: d.reason.clone(),
            })
            .collect(),
    }
}

/// RFC 0254 §3.6: what the table pages' passport sections read beside the ledger — which derived
/// items are current, review decisions in words, and each open question's computed state.
fn passport_input(
    config: &EkosConfig,
    cwd: &Path,
    review: &super::review::ReviewState,
    objects: &[ekos_kir::KirObject],
) -> estate::PassportInput {
    use ekos_semantic::review::Subject;
    let mut reviewed = BTreeMap::new();
    for subject in [Subject::Relationships, Subject::WriteBehaviour] {
        for item in review.items(subject) {
            if let Some(w) = estate::decision_words(item.decision.as_ref(), item.outdated) {
                reviewed.insert(format!("{}:{}", subject.as_str(), item.id), w);
            }
        }
    }
    let semantics: Option<BTreeSet<String>> =
        std::fs::read(config.ekos_dir(cwd).join("semantics").join("current.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| {
                v["ids"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
            });
    estate::PassportInput {
        current_grain: super::profile::grain_ids(config, cwd),
        current_references: super::relationships::current_ids(config, cwd),
        current_semantics: semantics,
        reviewed,
        questions: super::questions::states(config, cwd, objects)
            .into_iter()
            .map(|(id, (status, addressee))| (id, estate::QuestionState { status, addressee }))
            .collect(),
        ..Default::default()
    }
}

/// What one estate build read and produced: the pages, and what a composer (RFC 0292) needs
/// beside them.
pub struct EstateRun {
    pub pages: Vec<estate::EstatePage>,
    pub provenance: Provenance,
    pub licences: BTreeMap<String, String>,
    /// Review subject → its sign-off state (RFC 0213).
    pub signoffs: BTreeMap<String, ekos_semantic::review::SignState>,
    /// The ledger holds application code (modules, symbols), so a curated architecture applies.
    pub holds_code: bool,
    /// RFC 0297: the documented tables' twin files and page digests.
    pub twin: Vec<estate::twin::TwinDataset>,
    /// RFC 0298: the reader layer, when asked for.
    pub guide: Option<estate::guide::Guide>,
}

/// Read the ledger and review state and build the estate pages (nothing is written).
pub fn build(config: &EkosConfig, cwd: &Path) -> Result<EstateRun> {
    build_with(config, cwd, None)
}

/// [`build`], and RFC 0298's reader layer when `reader` is given.
pub fn build_with(
    config: &EkosConfig,
    cwd: &Path,
    reader: Option<&estate::guide::ReaderInput>,
) -> Result<EstateRun> {
    let ledger = open_store_read_only(config, cwd).map_err(|e| {
        anyhow::anyhow!("{e}\nRun the pipeline (`ekos build` … `ekos commit`) first.")
    })?;
    let review = super::review::review_state(config, cwd, &*ledger)?;
    // RFC 0265: Talend objects the latest compile no longer holds stay out of the pages.
    let (objects, relationships) = without_excluded(
        &config.docs_estate.exclude,
        super::talend::current_only(config, cwd, ledger.all_objects()?),
        ledger.all_relationships()?,
    );
    let scope = scope_from(review.items(ekos_semantic::review::Subject::Scope));
    let subjects: Vec<SubjectLine> = review
        .statuses
        .iter()
        .map(|s| SubjectLine {
            subject: s.subject.clone(),
            items: s.items,
            blocking: s.blocking,
            state: s.signoff.name().to_string(),
            signed_by: match &s.signoff {
                SignState::Valid { signed_by, .. }
                | SignState::Stale { signed_by, .. }
                | SignState::Revoked { signed_by, .. } => Some(signed_by.clone()),
                SignState::None => None,
            },
            signed_at: match &s.signoff {
                SignState::Valid { signed_at, .. }
                | SignState::Stale { signed_at, .. }
                | SignState::Revoked { signed_at, .. } => Some(signed_at.clone()),
                SignState::None => None,
            },
            note: match &s.signoff {
                SignState::Stale {
                    added,
                    removed,
                    changed,
                    ..
                } => Some(format!(
                    "{} items added, {} removed, {} changed since signing",
                    added.len(),
                    removed.len(),
                    changed.len()
                )),
                SignState::Revoked { reason, .. } => Some(reason.clone()),
                _ => None,
            },
        })
        .collect();
    let committed = crate::freshness::read_manifest(
        &config
            .ekos_dir(cwd)
            .join(crate::freshness::COMMITTED_MANIFEST),
    );
    let provenance = Provenance {
        project: config
            .location
            .as_ref()
            .map(|l| l.project.clone())
            .or_else(|| cwd.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "project".into()),
        committed_at: committed
            .as_ref()
            .and_then(|m| m.committed_at)
            .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string()),
        git_head: committed
            .as_ref()
            .and_then(|m| m.git_head.clone())
            .map(|h| h[..h.len().min(12)].to_string()),
    };
    let licences = licences(config, cwd);
    let conflicts = super::conflicts::current_ids(config, cwd);
    let integrity = super::check::read_index(config, cwd).map(|i| integrity_summary(&i));
    let mut passport = passport_input(config, cwd, &review, &objects);
    let (matrix, observed) =
        super::interaction::build_from(config, cwd, &*ledger, &objects, &relationships)?;
    passport.interaction = Some(matrix);
    passport.observed_facts = observed;
    passport.interaction_findings =
        super::interaction::current_finding_ids(config, cwd).unwrap_or_default();
    let input = EstateInput {
        objects: &objects,
        relationships: &relationships,
        scope: &scope,
        subjects: &subjects,
        licences: &licences,
        provenance: &provenance,
        current_conflicts: conflicts.as_ref(),
        max_er_tables: config.docs_estate.max_er_tables.unwrap_or(30).max(2),
        integrity: integrity.as_ref(),
        passport: &passport,
    };
    let pages = estate::build(&input);
    let twin = estate::twin::datasets(&input);
    let guide = reader.map(|r| estate::guide::build(&input, r));
    let holds_code = objects.iter().any(|o| {
        matches!(&o.kind, ekos_kir::ObjectKind::Custom(k)
            if k.ends_with("Module") || k.ends_with("Symbol") || k == "Crate")
    });
    Ok(EstateRun {
        pages,
        provenance,
        licences,
        signoffs: review
            .statuses
            .iter()
            .map(|s| (s.subject.clone(), s.signoff.clone()))
            .collect(),
        holds_code,
        twin,
        guide,
    })
}

/// `ekos docs generate --layout estate --output <dir>`
pub fn generate(config: &EkosConfig, cwd: &Path, output: &Path) -> Result<()> {
    let EstateRun {
        pages,
        provenance,
        licences,
        ..
    } = build(config, cwd)?;
    let w = write_pages(output, &pages)?;
    let record = serde_json::json!({
        "output": crate::home::canonical_dir(output)
            .unwrap_or_else(|_| output.to_path_buf())
            .display()
            .to_string(),
        "pages": pages.len(),
        "written": w.written.len(),
        "unchanged": w.unchanged.len(),
        "removed": w.removed.len(),
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "committed_at": provenance.committed_at,
    });
    // RFC 0218: the workflow's step 2 reads this record; losing it only hides the step's state.
    let record_path = config.ekos_dir(cwd).join(RECORD);
    if let Some(dir) = record_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&record_path, format!("{record:#}\n")) {
        eprintln!("warning: {}: {e}", record_path.display());
    }
    ekos_common::run_log::emit("docs", "estate pages written", &record);
    println!(
        "estate docs: {} page(s) — {} written, {} unchanged, {} removed → {}",
        pages.len(),
        w.written.len(),
        w.unchanged.len(),
        w.removed.len(),
        output.display()
    );
    for (s, l) in &licences {
        if !estate::licence_allows_text(l) {
            println!(
                "  {s}: licence {l} — its text is left out (set [docs-estate] licences.{s} to use it)"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// `[docs-estate] exclude`: a pipeline's own targets, compiled from its SQL, are not the estate.
    #[test]
    fn an_excluded_table_and_its_relationships_leave_the_estate() {
        use ekos_kir::{KirObject, KirRelationship, ObjectKind, RelationshipKind};
        assert!(name_matches(
            "iceberg.*",
            r#""iceberg"."bronze_public"."film""#
        ));
        assert!(name_matches(
            "ICEBERG.*_public.f*m",
            "iceberg.bronze_public.film"
        ));
        assert!(!name_matches("iceberg.*", "film"));
        assert!(!name_matches("film", "film_actor"));
        assert!(name_matches("*", ""));
        let source = KirObject::new("film", ObjectKind::Table);
        let target = KirObject::new(r#""iceberg"."bronze_public"."film""#, ObjectKind::Table);
        let view = KirObject::new("iceberg.silver.v", ObjectKind::Custom("View".into()));
        let rel = KirRelationship::new(RelationshipKind::DependsOn, target.id, source.id);
        let (objects, relationships) = without_excluded(
            &["iceberg.*".to_string()],
            vec![source.clone(), target, view],
            vec![rel],
        );
        assert_eq!(
            objects.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
            ["film"]
        );
        assert!(relationships.is_empty());
        let (all, _) = without_excluded(&[], vec![source], vec![]);
        assert_eq!(all.len(), 1, "no pattern, nothing left out");
    }

    use super::*;

    fn page(path: &str, body: &str) -> estate::EstatePage {
        estate::EstatePage {
            path: path.into(),
            title: path.into(),
            body: format!("---\ntitle: \"x\"\n{MARKER} 1\n---\n\n{body}"),
        }
    }

    #[test]
    fn regeneration_keeps_notes_and_hand_pages_and_removes_stale_estate_pages() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        let note = |b: &str| format!("<!-- ekos:manual id=\"n\" -->\n{b}\n<!-- /ekos:manual -->\n");
        let first = vec![
            page("index.md", &note("_default_")),
            page("data-model/c/c_order.md", "order"),
        ];
        let w = write_pages(out, &first).unwrap();
        assert_eq!(w.written.len(), 2);

        // An unfilled section renders nothing (RFC 0298 §4.5): its markers wait at the end.
        let idx = out.join("index.md");
        let first_text = std::fs::read_to_string(&idx).unwrap();
        assert!(!first_text.contains("_default_"), "{first_text}");
        assert!(first_text.contains("<!-- ekos:manual id=\"n\" -->\n<!-- default -->\n"));
        // A person writes a note there and adds a page of their own.
        let text = first_text.replace("<!-- default -->", "Our ERP.");
        std::fs::write(&idx, text).unwrap();
        std::fs::write(out.join("data-model/hand.md"), "# mine\n").unwrap();

        // The next run no longer produces c_order.
        let second = vec![page("index.md", &note("_default_"))];
        let w = write_pages(out, &second).unwrap();
        assert_eq!(w.removed, vec!["data-model/c/c_order.md".to_string()]);
        assert_eq!(
            w.written,
            vec!["index.md".to_string()],
            "the note moves to its place"
        );
        let kept = std::fs::read_to_string(&idx).unwrap();
        assert!(
            kept.contains("\n<!-- ekos:manual id=\"n\" -->\nOur ERP.\n<!-- /ekos:manual -->\n")
        );
        assert!(!kept.contains(ekos_docs_gen::md::TO_FILL), "{kept}");
        assert!(
            out.join("data-model/hand.md").exists(),
            "a hand-written page is never touched"
        );
        assert!(
            !out.join("data-model/c").exists(),
            "an emptied directory goes"
        );
    }

    #[test]
    fn licences_come_from_the_config_then_the_licence_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(
            a.join("LICENSE.md"),
            "GNU General Public License\nVersion 2",
        )
        .unwrap();
        let mut config: EkosConfig = toml::from_str(&format!(
            "[[sources]]\nname = \"a\"\npath = \"{}\"\n[[sources]]\nname = \"b\"\npath = \"{}\"\n\
             [docs-estate]\nlicences = {{ c = \"MIT\" }}\n",
            a.display(),
            b.display()
        ))
        .unwrap();
        config.databases.clear();
        let l = licences(&config, dir.path());
        assert_eq!(l["a"], "GPL-2.0");
        assert_eq!(l["b"], "unknown");
        assert_eq!(l["c"], "MIT");
    }
}
