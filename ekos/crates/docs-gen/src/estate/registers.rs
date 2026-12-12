//! RFC 0296: the source application's part of the risk register, the technical-debt register and
//! the decision records of the RFC 0213 review.
//!
//! Pure over the estate [`Model`]. A risk is a finding EKOS recorded — a reference integrity error
//! or warning, open conflicts, invalid database objects, Talend findings, an open question — with
//! the page that shows its evidence; nothing is scored by a model. Mitigations are for a person.
//! In a composed tree the composer merges each register with the data product's (RFC 0292).

use super::{
    EstatePage, Model, cell, code, custom, link, manual, page, prop, slug, table, table_key,
};
use ekos_kir::KirObject;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const RISKS: &str = "findings/risks.md";
pub(super) const DEBT: &str = "findings/tech-debt.md";
pub(super) const DECISIONS: &str = "review-decisions/index.md";
const FINDINGS: &str = "findings/index.md";

/// Severity words in the order the register lists them.
const ORDER: [&str; 4] = ["Critical", "High", "Medium", "Low"];

/// `1 table`, `2 tables`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn rank(s: &str) -> usize {
    ORDER.iter().position(|o| *o == s).unwrap_or(ORDER.len())
}

/// What depends on a table: foreign keys into it and routines that read or write it.
fn table_impact(m: &Model, table: &str) -> String {
    let t = table_key(table);
    let fks = m.fks.iter().filter(|f| f.to == t && f.from != t).count();
    let readers = m.readers.get(&t).map_or(0, BTreeSet::len);
    let writers = m.writers.get(&t).map_or(0, BTreeSet::len);
    let parts: Vec<String> = [
        (fks, "table references it", "tables reference it"),
        (readers, "routine reads it", "routines read it"),
        (writers, "routine writes it", "routines write it"),
    ]
    .iter()
    .filter(|(n, _, _)| *n > 0)
    .map(|(n, one, many)| count(*n, one, many))
    .collect();
    if parts.is_empty() {
        "—".into()
    } else {
        parts.join("; ")
    }
}

/// An integrity finding about an out-of-scope table is not this documentation's concern.
fn integrity_rows<'a>(m: &'a Model) -> Vec<&'a super::IntegrityRow> {
    m.input.integrity.map_or_else(Vec::new, |i| {
        i.findings
            .iter()
            .filter(|r| {
                let t = table_key(r.target.rsplit('.').next().unwrap_or(&r.target));
                !(m.tables.contains_key(&t) && !m.in_scope(&t))
            })
            .collect()
    })
}

fn integrity_risks(m: &Model, here: &str, rows: &mut Vec<Vec<String>>) {
    for r in integrity_rows(m) {
        let severity = if r.severity == "error" {
            "High"
        } else {
            "Medium"
        };
        rows.push(vec![
            severity.into(),
            format!("{} {}: {}", code(&r.kind), code(&r.target), cell(&r.reason)),
            link(here, FINDINGS, "Findings — reference integrity"),
            format!("code at {}", cell(&r.location)),
        ]);
    }
}

fn conflict_risks(m: &Model, here: &str, rows: &mut Vec<Vec<String>>) {
    let mut by_type: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (t, cs) in &m.conflicts {
        if !m.in_scope(t) && m.tables.contains_key(t) {
            continue;
        }
        for c in cs {
            by_type
                .entry(prop(c, "conflict_type").unwrap_or("?").to_string())
                .or_default()
                .push(t);
        }
    }
    for (kind, tables) in by_type {
        let mut distinct = tables.clone();
        distinct.sort_unstable();
        distinct.dedup();
        rows.push(vec![
            "Medium".into(),
            format!(
                "{} of type {}: code and database disagree",
                count(
                    tables.len(),
                    "open code ↔ database conflict",
                    "open code ↔ database conflicts"
                ),
                code(&kind)
            ),
            link(here, FINDINGS, "Findings — conflicts"),
            count(distinct.len(), "table", "tables"),
        ]);
    }
}

fn invalid_risk(m: &Model, here: &str, rows: &mut Vec<Vec<String>>) {
    let invalid: Vec<&KirObject> = m
        .input
        .objects
        .iter()
        .filter(|o| prop(o, "origin") == Some("live"))
        .filter(|o| prop(o, "status").is_some_and(|s| s != "VALID"))
        .collect();
    if !invalid.is_empty() {
        let mut names: Vec<String> = invalid.iter().map(|o| code(&o.name)).collect();
        names.sort();
        let more = names.len().saturating_sub(6);
        names.truncate(6);
        rows.push(vec![
            "High".into(),
            format!(
                "{}: {}{}",
                count(
                    invalid.len(),
                    "invalid database object",
                    "invalid database objects"
                ),
                names.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ),
            link(here, FINDINGS, "Findings — invalid objects"),
            "they fail when called".into(),
        ]);
    }
}

fn talend_risks(m: &Model, here: &str, rows: &mut Vec<Vec<String>>) {
    let mut by_class: BTreeMap<&str, usize> = BTreeMap::new();
    for o in m.input.objects {
        if custom(o) == Some("TalendFinding") {
            *by_class
                .entry(prop(o, "class").unwrap_or("other"))
                .or_default() += 1;
        }
    }
    for (class, n) in by_class {
        rows.push(vec![
            "Medium".into(),
            format!(
                "{}: {}",
                count(n, "Talend finding", "Talend findings"),
                class.replace('_', " ")
            ),
            link(here, "talend/index.md", "Talend assessment"),
            "—".into(),
        ]);
    }
}

fn question_risks(m: &Model, here: &str, rows: &mut Vec<Vec<String>>) {
    let mut open: Vec<(f64, &KirObject)> = m
        .input
        .objects
        .iter()
        .filter(|o| custom(o) == Some("OpenQuestion"))
        .filter(|o| {
            m.input
                .passport
                .questions
                .get(&o.id.to_string())
                .is_some_and(|s| s.status == "open")
        })
        .map(|o| {
            let p = o
                .properties
                .get("priority")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            (p, o)
        })
        .collect();
    // Highest priority first; the id breaks ties so the order never depends on the input's.
    open.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.id.to_string().cmp(&b.1.id.to_string()))
    });
    for (_, q) in open {
        let blocking = q.properties.get("blocking").and_then(Value::as_bool) == Some(true);
        let table = prop(q, "table").unwrap_or("");
        rows.push(vec![
            if blocking { "High" } else { "Medium" }.into(),
            format!(
                "Open question{}: {}",
                if blocking { " (blocking)" } else { "" },
                cell(prop(q, "text").unwrap_or(&q.name))
            ),
            if table.is_empty() || !m.tables.contains_key(&table_key(table)) {
                code(&format!("ekos questions show {}", q.id))
            } else {
                m.table_ref(here, &table_key(table))
            },
            if table.is_empty() {
                "—".into()
            } else {
                table_impact(m, table)
            },
        ]);
    }
}

fn risks_page(m: &Model) -> EstatePage {
    let here = RISKS;
    let mut rows = Vec::new();
    integrity_risks(m, here, &mut rows);
    conflict_risks(m, here, &mut rows);
    invalid_risk(m, here, &mut rows);
    talend_risks(m, here, &mut rows);
    question_risks(m, here, &mut rows);
    // A stable sort: within one severity, the order above (and each source's own order) stays.
    rows.sort_by_key(|r| rank(&r[0]));
    let mut b = String::from(
        "Risks the source application's findings show: reference integrity errors and warnings, open \
         code ↔ database conflicts, invalid database objects, Talend findings and open questions \
         (highest priority first). Each links the page with its evidence; impact is what depends on it. \
         Mitigation is for a person to write.\n\n",
    );
    if rows.is_empty() {
        b.push_str("_No risk recorded._\n");
    } else {
        b.push_str(&table(&["severity", "risk", "evidence", "impact"], &rows));
    }
    b.push_str("\n## Mitigations\n\n");
    b.push_str(&manual(
        "source-risk-mitigations",
        "_Per risk: the mitigation, its owner and the date it is due._",
    ));
    page(here.into(), "Risk register", 8, b)
}

fn debt_page(m: &Model) -> EstatePage {
    let here = DEBT;
    let rows: Vec<Vec<String>> = integrity_rows(m)
        .iter()
        .map(|r| {
            vec![
                code(&r.kind),
                code(&r.target),
                cell(&r.location),
                cell(&r.reason),
            ]
        })
        .collect();
    let mut b = String::from(
        "Work the source application's code owes, from the RFC 0233 reference integrity check: \
         references that resolve to nothing or to several objects, and dependency cycles.\n\n",
    );
    if let Some(i) = m.input.integrity {
        let orphans: Vec<String> = i.orphans.iter().map(|(k, n)| format!("{n} {k}")).collect();
        b.push_str(&format!(
            "Module cycles: **{}**. Unused tables and views: **{}**. Details: {}.\n\n",
            i.cycles,
            if orphans.is_empty() {
                "none".to_string()
            } else {
                orphans.join(", ")
            },
            link(here, FINDINGS, "Findings")
        ));
    } else {
        b.push_str("_No integrity check recorded: run `ekos commit`._\n\n");
    }
    if !rows.is_empty() {
        b.push_str(&table(&["kind", "reference", "where", "why"], &rows));
    }
    b.push_str("\n## Plan\n\n");
    b.push_str(&manual(
        "source-debt-plan",
        "_Which debt is paid down when, and by whom._",
    ));
    page(here.into(), "Technical debt register", 9, b)
}

/// An RFC 0213 sign-off as a decision record: Accepted while it holds, Superseded once the facts
/// it was made on changed, Deprecated when revoked, Proposed while nobody signed.
fn status_of(state: &str) -> &'static str {
    match state {
        "valid" => "Accepted",
        "stale" => "Superseded",
        "revoked" => "Deprecated",
        _ => "Proposed",
    }
}

fn decision_pages(m: &Model, pages: &mut Vec<EstatePage>) {
    let mut rows = Vec::new();
    for s in m.input.subjects {
        let path = format!("review-decisions/{}.md", slug(&s.subject));
        let status = status_of(&s.state);
        let who = match (&s.signed_by, &s.signed_at) {
            (Some(by), Some(at)) => format!("{} on {}", cell(by), cell(at)),
            (Some(by), None) => cell(by),
            _ => "—".into(),
        };
        // RFC 0298 R1: what the record is, in a sentence, before its fields.
        let mut b = format!(
            "This record says what the `{}` review decided, who signed it and what follows from it.\n\n- **Status:** {status}\n- **Kind:** review decision (RFC 0213)\n- **Signed by:** {who}\n\n## Context\n\n\
             The review subject `{}` holds {} items, {} of them blocking. A person signs it off once \
             every item is decided.\n\n## Decision\n\n",
            cell(&s.subject),
            cell(&s.subject),
            s.items,
            s.blocking
        );
        b.push_str(&match s.state.as_str() {
            "valid" | "stale" | "revoked" => {
                format!("The `{}` review was signed off.\n", cell(&s.subject))
            }
            _ => "Not signed off yet.\n".into(),
        });
        if let Some(n) = &s.note {
            b.push_str(&format!(
                "\n**{}:** {}\n",
                if s.state == "revoked" {
                    "Revoked"
                } else {
                    "Superseded"
                },
                cell(n)
            ));
        }
        b.push_str(&format!(
            "\n## Consequences\n\nThe items as decided are what this documentation shows: `ekos review show {}` lists them.\n",
            cell(&s.subject)
        ));
        rows.push(vec![
            link(DECISIONS, &path, &s.subject),
            status.into(),
            who.clone(),
        ]);
        pages.push(page(
            path,
            &format!("Review decision — {}", s.subject),
            30,
            b,
        ));
    }
    let mut b = String::from(
        "Each RFC 0213 review subject of the source model is a decision a person signs: Accepted while \
         the sign-off holds, Superseded when the facts it was made on changed, Deprecated when revoked, \
         Proposed while unsigned.\n\n",
    );
    if rows.is_empty() {
        b.push_str("_No review subject yet._\n");
    } else {
        b.push_str(&table(&["subject", "status", "signed"], &rows));
    }
    pages.push(page(DECISIONS.into(), "Review decisions", 8, b));
}

/// Adds the two registers and the review decisions.
pub(super) fn pages(m: &Model, pages: &mut Vec<EstatePage>) {
    pages.push(risks_page(m));
    pages.push(debt_page(m));
    decision_pages(m, pages);
}
