//! RFC 0329 part D — loss as a number: how much of what EKOS observed can still be read back.
//!
//! RFC 0152's coverage asks whether each kind of input compiled into anything. This asks the other
//! half: for every observed file, and for every text the ledger keeps a part of, can the whole be
//! read, from the ledger or from the source it refers to?
//!
//! Two things are a loss and fail `--fail-on-loss`: an observed file that cannot be read back, and
//! a cut text whose source cannot. The rest is reported beside them, because it is not whole
//! either: files that did not parse (their text is readable, their symbols are missing), files
//! with a value redacted, files the security rules exclude, and objects whose source is not a
//! file, for which there is no reference yet and so no answer.

use crate::freshness;
use anyhow::Result;
use ekos_common::redaction::{is_excluded_path, is_redacted};
use ekos_common::source_ref::{FILE_HASH, SPAN_HASH, SourceReader};
use ekos_compiler_core::EkosConfig;
use ekos_kir::{KirEvidence, KirObject, ObjectKind};
use ekos_ledger::KnowledgeStore;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// How many names a list in the text report shows.
const SHOWN: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub what: String,
    pub reason: String,
}

#[derive(Debug, Default, Serialize)]
pub struct LossReport {
    pub schema_version: u32,
    /// Nothing observed is out of reach.
    pub ok: bool,
    pub files_observed: usize,
    pub bytes_observed: u64,
    pub files_readable: usize,
    pub bytes_readable: u64,
    pub files_unreadable: Vec<Item>,
    /// Texts of which the ledger holds a part.
    pub cut_texts: usize,
    /// Of those, the whole can be read by the object's own reference.
    pub cut_texts_by_reference: usize,
    /// Of those, only by opening the file they are in.
    pub cut_texts_by_file: usize,
    pub cut_texts_unreachable: Vec<Item>,
    /// Readable, but nothing in them was recovered.
    pub files_unparsed: Vec<Item>,
    /// Readable, with a secret taken out.
    pub files_with_redactions: Vec<String>,
    /// Never read, by the security rules.
    pub files_excluded: Vec<String>,
    /// Objects by kind whose evidence is not in an observed file (a page, an issue, a live
    /// catalog). Whether their text was cut is not known.
    pub not_measured: BTreeMap<String, usize>,
}

/// Evidence text cut by `sql_objects::clip`, which ends it with this.
const CLIP_MARK: &str = " …";

fn text<'a>(o: &'a KirObject, key: &str) -> Option<&'a str> {
    o.properties.get(key).and_then(Value::as_str)
}

fn span(o: &KirObject) -> Option<(u64, u64)> {
    let s = o.properties.get("source_span")?;
    Some((s.get("start_line")?.as_u64()?, s.get("end_line")?.as_u64()?))
}

/// `cannot parse <path>: <why>` lines of the last `recover`.
fn unparsed(log: &str) -> Vec<Item> {
    let mut out: Vec<Item> = log
        .lines()
        .filter_map(|l| l.split_once("cannot parse "))
        .filter_map(|(_, rest)| rest.split_once(": ").or(rest.split_once(" — ")))
        .map(|(path, why)| Item {
            what: path.to_string(),
            reason: why.to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.what.cmp(&b.what));
    out.dedup();
    out
}

/// What the last commit compiled. The ledger keeps the objects of files that are gone; only these
/// count as observed. `None` (no manifest) counts everything.
struct Compiled(Option<BTreeSet<String>>);

impl Compiled {
    fn has(&self, path: &str) -> bool {
        self.0.as_ref().is_none_or(|files| {
            files.contains(path) || {
                let tail = format!("/{path}");
                files.iter().any(|f| f.ends_with(&tail))
            }
        })
    }
}

/// One pass over the ledger, filling a report.
struct Measure<'a> {
    reader: SourceReader<'a>,
    compiled: Compiled,
    /// Observed files, and whether at least one copy reads back.
    readable: HashMap<String, bool>,
    report: LossReport,
}

impl Measure<'_> {
    fn file(&mut self, o: &KirObject, path: &str) {
        let r = &mut self.report;
        let bytes = o
            .properties
            .get("size_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        r.files_observed += 1;
        r.bytes_observed += bytes;
        let outcome = match text(o, FILE_HASH) {
            Some(hash) => self.reader.file(path, hash).map_err(|e| e.to_string()),
            None => Err("no reference: compiled before RFC 0329".to_string()),
        };
        // Two sources may hold the same path: one unreadable copy does not hide a readable one.
        *self.readable.entry(path.to_string()).or_default() |= outcome.is_ok();
        match outcome {
            Ok(found) => {
                r.files_readable += 1;
                r.bytes_readable += bytes;
                if is_redacted(&found.text) {
                    r.files_with_redactions.push(path.to_string());
                }
            }
            Err(reason) => r.files_unreadable.push(Item {
                what: path.to_string(),
                reason,
            }),
        }
    }

    /// Counts one evidence of `o`; `false` when it is not in an observed file.
    fn evidence(&mut self, o: &KirObject, ev: &KirEvidence) -> bool {
        let path = ev.location.path.as_str();
        if !self.compiled.has(path) {
            return false;
        }
        let Some(&file_readable) = self.readable.get(path) else {
            return false;
        };
        let own_span = span(o).filter(|(start, _)| ev.location.line.map(u64::from) == Some(*start));
        if !is_cut(&ev.fragment, own_span) {
            return true;
        }
        let r = &mut self.report;
        r.cut_texts += 1;
        let by_reference = match (own_span, text(o, SPAN_HASH)) {
            (Some(lines), Some(hash)) => {
                let first = ev.fragment.lines().next().unwrap_or_default();
                self.reader.span(path, lines, hash, first).is_ok()
            }
            _ => false,
        };
        if by_reference {
            r.cut_texts_by_reference += 1;
        } else if file_readable {
            r.cut_texts_by_file += 1;
        } else {
            r.cut_texts_unreachable.push(Item {
                what: format!("{} {}", o.kind, o.name),
                reason: format!("{path} cannot be read back"),
            });
        }
        true
    }
}

fn is_cut(fragment: &str, own_span: Option<(u64, u64)>) -> bool {
    fragment.ends_with(CLIP_MARK)
        || own_span.is_some_and(|(start, end)| {
            (fragment.split('\n').count() as u64) < end.saturating_sub(start) + 1
        })
}

pub fn measure(config: &EkosConfig, cwd: &Path, ledger: &dyn KnowledgeStore) -> Result<LossReport> {
    let redaction = config.redaction_config();
    let compiled: Option<BTreeSet<String>> =
        freshness::committed_manifest(config, cwd).map(|m| m.files.into_keys().collect());
    let mut m = Measure {
        reader: ekos_read::source::reader(config, cwd, &redaction),
        report: LossReport {
            schema_version: 1,
            files_excluded: compiled
                .iter()
                .flatten()
                .filter(|f| is_excluded_path(f, &redaction))
                .cloned()
                .collect(),
            ..Default::default()
        },
        compiled: Compiled(compiled),
        readable: HashMap::new(),
    };

    let objects = ledger.all_objects()?;
    for o in objects.iter().filter(|o| o.kind == ObjectKind::File) {
        if let Some(path) = text(o, "path")
            && m.compiled.has(path)
            && !is_excluded_path(path, &redaction)
        {
            m.file(o, path);
        }
    }
    for o in objects.iter().filter(|o| o.kind != ObjectKind::File) {
        let mut in_file = false;
        for id in &o.evidence {
            if let Some(ev) = ledger.get_evidence(id)? {
                in_file |= m.evidence(o, &ev);
            }
        }
        if !in_file {
            *m.report.not_measured.entry(o.kind.to_string()).or_default() += 1;
        }
    }

    let mut r = m.report;
    let log = config.ekos_dir(cwd).join("diagnostics/recover.log");
    r.files_unparsed = unparsed(&std::fs::read_to_string(log).unwrap_or_default());
    r.files_unreadable.sort_by(|a, b| a.what.cmp(&b.what));
    r.files_with_redactions.sort();
    r.ok = r.files_unreadable.is_empty() && r.cut_texts_unreachable.is_empty();
    Ok(r)
}

impl LossReport {
    pub fn render(&self) -> String {
        let mut out = String::from("Loss: what was observed vs. what can be read back\n\n");
        out += &format!(
            "  files        {} of {} readable ({} of {} bytes)\n",
            self.files_readable, self.files_observed, self.bytes_readable, self.bytes_observed
        );
        out += &format!(
            "  cut texts    {}: {} whole by reference, {} by opening the file, {} out of reach\n",
            self.cut_texts,
            self.cut_texts_by_reference,
            self.cut_texts_by_file,
            self.cut_texts_unreachable.len()
        );
        list(&mut out, "LOST: files", &self.files_unreadable, |i| {
            format!("{}: {}", i.what, i.reason)
        });
        list(&mut out, "LOST: texts", &self.cut_texts_unreachable, |i| {
            format!("{}: {}", i.what, i.reason)
        });
        list(
            &mut out,
            "did not parse (text readable, nothing recovered)",
            &self.files_unparsed,
            |i| format!("{}: {}", i.what, i.reason),
        );
        list(
            &mut out,
            "a value was redacted",
            &self.files_with_redactions,
            String::clone,
        );
        list(
            &mut out,
            "excluded by the security rules, never read",
            &self.files_excluded,
            String::clone,
        );
        if !self.not_measured.is_empty() {
            let kinds: Vec<String> = self
                .not_measured
                .iter()
                .map(|(k, n)| format!("{k} {n}"))
                .collect();
            out += &format!(
                "\n  not measured, no observed file behind them: {}\n",
                kinds.join(", ")
            );
        }
        out += if self.ok {
            "\nNothing observed is out of reach.\n"
        } else {
            "\nSome of what was observed cannot be read back.\n"
        };
        out
    }
}

fn list<T>(out: &mut String, title: &str, items: &[T], line: impl Fn(&T) -> String) {
    if items.is_empty() {
        return;
    }
    *out += &format!("\n  {title}: {}\n", items.len());
    for i in items.iter().take(SHOWN) {
        *out += &format!("    {}\n", line(i));
    }
    if items.len() > SHOWN {
        *out += &format!(
            "    … and {} more (--json lists all)\n",
            items.len() - SHOWN
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unparsed_files_are_read_from_the_recover_log() {
        let log = "[Warning] RUST003: cannot parse a/b.rs: expected `]`\n\
                   [Warning] X: something else\n\
                   [Warning] JS: cannot parse c.js — unrecoverable syntax error\n";
        let items = unparsed(log);
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].what.as_str(), items[0].reason.as_str()),
            ("a/b.rs", "expected `]`")
        );
        assert_eq!(items[1].what, "c.js");
    }
}
