//! RFC 0298 R9/R13: tables written for people. A column that is empty in nearly every row is
//! dropped and its few values said in a sentence; a column with one value in every row becomes
//! one line above the table. The first column (what a row is about) always stays.

/// A column empty in at least this share (%) of the rows is dropped (RFC 0298 R9).
pub const EMPTY_PCT: usize = 90;
/// More rows than this with one value in a column make it a banner (RFC 0298 R13).
pub const BANNER_ROWS: usize = 5;
/// Fewest rows for R9 to judge a column.
const MIN_ROWS: usize = 3;

fn blank(cell: &str) -> bool {
    let c = cell.trim();
    c.is_empty() || c == "—" || c == "-" || c == "–"
}

fn plain(header: &str) -> String {
    let h = header.trim();
    if h.is_empty() {
        "value".into()
    } else {
        h.to_string()
    }
}

/// What happens to one column.
enum Fate {
    Keep,
    /// Shown as text: (row label, value) for the few rows that have one.
    Sparse(Vec<(String, String)>),
    /// One value in every row.
    Banner(String),
}

/// How a sentence names a row: its first cell, or its first two when the first repeats.
fn row_label(r: &[String], two: bool) -> String {
    let first = r.first().cloned().unwrap_or_default();
    match r.get(1) {
        Some(second) if two => format!("{first} {second}"),
        _ => first,
    }
}

fn fate(c: usize, rows: &[Vec<String>], two: bool) -> Fate {
    let n = rows.len();
    let at = |r: &Vec<String>| r.get(c).map_or("", String::as_str).trim().to_string();
    let filled: Vec<(String, String)> = rows
        .iter()
        .filter(|r| !blank(&at(r)))
        .map(|r| (row_label(r, two && c > 1), at(r)))
        .collect();
    if n >= MIN_ROWS && (n - filled.len()) * 100 >= n * EMPTY_PCT {
        return Fate::Sparse(filled);
    }
    if n > BANNER_ROWS && filled.len() == n {
        let first = &filled[0].1;
        if filled.iter().all(|(_, v)| v == first) {
            return Fate::Banner(first.clone());
        }
    }
    Fate::Keep
}

/// A Markdown table; R9 and R13 applied. `none` is what an empty table says.
pub fn table_or(headers: &[&str], rows: &[Vec<String>], none: &str) -> String {
    if rows.is_empty() {
        return format!("{none}\n");
    }
    let n = rows.len();
    let firsts: std::collections::BTreeSet<&str> = rows
        .iter()
        .map(|r| r.first().map_or("", String::as_str))
        .collect();
    let two = firsts.len() < n;
    let fates: Vec<Fate> = (0..headers.len())
        .map(|c| {
            if c == 0 {
                Fate::Keep
            } else {
                fate(c, rows, two)
            }
        })
        .collect();
    let mut before = String::new();
    let mut after = String::new();
    for (h, f) in headers.iter().zip(&fates) {
        match f {
            Fate::Banner(v) => before.push_str(&format!("{}: {v} (all {n} rows).\n\n", plain(h))),
            Fate::Sparse(filled) if !filled.is_empty() => {
                let listed: Vec<String> = filled
                    .iter()
                    .map(|(row, v)| format!("{row} ({v})"))
                    .collect();
                if !after.is_empty() {
                    after.push('\n');
                }
                after.push_str(&format!(
                    "{} is given for {} of {n} rows only: {}.\n",
                    plain(h),
                    filled.len(),
                    listed.join("; ")
                ));
            }
            _ => {}
        }
    }
    let kept: Vec<usize> = fates
        .iter()
        .enumerate()
        .filter(|(_, f)| matches!(f, Fate::Keep))
        .map(|(i, _)| i)
        .collect();
    let mut out = before;
    out.push_str(&format!(
        "| {} |\n|{}|\n",
        kept.iter()
            .map(|&i| headers[i])
            .collect::<Vec<_>>()
            .join(" | "),
        vec!["---"; kept.len()].join("|")
    ));
    for r in rows {
        let cells: Vec<&str> = kept
            .iter()
            .map(|&i| r.get(i).map_or("", String::as_str))
            .collect();
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    if !after.is_empty() {
        out.push('\n');
        out.push_str(&after);
    }
    out
}

/// [`table_or`] with `_None._` for no rows.
pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    table_or(headers, rows, "_None._")
}

// ── RFC 0298 §4.5: unfilled manual sections render nothing ───────────────────────────────────

const OPEN: &str = "<!-- ekos:manual id=\"";
const CLOSE: &str = "<!-- /ekos:manual -->";
/// The line above the unfilled sections at the end of a page.
pub const TO_FILL: &str = "<!-- Sections for people to fill in: write between a pair of markers below; the next generation moves the text to its place on the page. -->";

/// A manual section's body holds nothing a person wrote: blank, the generator's italic prompt,
/// or the prompt kept as a comment.
pub fn unfilled(body: &str) -> bool {
    body.lines().map(str::trim).all(|l| {
        l.is_empty()
            || (l.len() >= 2 && l.starts_with('_') && l.ends_with('_'))
            || (l.starts_with("<!--") && l.ends_with("-->"))
    })
}

/// The prompt of an unfilled body, as plain text.
fn prompt_of(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            l.trim_start_matches("<!--")
                .trim_end_matches("-->")
                .trim()
                .trim_matches('_')
                .replace("--", "–")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every manual section of a page: (start, end) byte offsets of the whole block, id, body.
fn manual_blocks(text: &str) -> Vec<(usize, usize, String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(OPEN) {
        let start = from + i;
        let after = start + OPEN.len();
        let Some(q) = text[after..].find("\" -->") else {
            break;
        };
        let id = text[after..after + q].to_string();
        let body_start = after + q + "\" -->".len();
        let Some(e) = text[body_start..].find(CLOSE) else {
            break;
        };
        let end = body_start + e + CLOSE.len();
        let body = text[body_start..body_start + e]
            .trim_matches('\n')
            .to_string();
        out.push((start, end, id, body));
        from = end;
    }
    out
}

/// Drop a heading left with nothing under it: a `#` line followed only by blank lines up to the
/// next heading of the same or a higher level, or the end.
fn drop_empty_headings(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let level = |l: &str| {
        let t = l.trim_start();
        let n = t.chars().take_while(|c| *c == '#').count();
        (n > 0 && t[n..].starts_with(' ')).then_some(n)
    };
    let mut keep = vec![true; lines.len()];
    let mut in_code = false;
    for i in 0..lines.len() {
        if lines[i].trim_start().starts_with("```") {
            in_code = !in_code;
        }
        let Some(n) = level(lines[i]).filter(|n| !in_code && *n >= 2) else {
            continue;
        };
        let next = lines[i + 1..]
            .iter()
            .position(|l| !l.trim().is_empty())
            .map(|k| i + 1 + k);
        let empty = match next {
            None => true,
            Some(j) => level(lines[j]).is_some_and(|m| m <= n),
        };
        if empty {
            keep[i] = false;
        }
    }
    let mut out: Vec<&str> = lines
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(l, _)| *l)
        .collect();
    // No run of more than one blank line.
    out.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    let mut s = out.join("\n");
    if text.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// RFC 0298 §4.5 / R9: a manual section nobody filled renders nothing. Its markers move to the end
/// of the page with the prompt as a comment (and a heading left empty goes); a filled section
/// stays where its template puts it. Idempotent: settling a settled page changes nothing.
pub fn settle_manual(text: &str) -> String {
    let blocks = manual_blocks(text);
    if blocks.iter().all(|(_, _, _, body)| !unfilled(body)) {
        return text.to_string();
    }
    let mut kept = String::with_capacity(text.len());
    let mut tail = Vec::new();
    let mut last = 0;
    for (start, end, id, body) in &blocks {
        if !unfilled(body) {
            continue;
        }
        kept.push_str(&text[last..*start]);
        last = *end;
        tail.push(format!(
            "{OPEN}{id}\" -->\n<!-- {} -->\n{CLOSE}",
            prompt_of(body)
        ));
    }
    kept.push_str(&text[last..]);
    let kept = kept.replace(&format!("{TO_FILL}\n"), "");
    let mut out = drop_empty_headings(&kept).trim_end().to_string();
    out.push_str("\n\n");
    out.push_str(TO_FILL);
    out.push('\n');
    out.push_str(&tail.join("\n"));
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter()
            .map(|r| r.iter().map(ToString::to_string).collect())
            .collect()
    }

    #[test]
    fn a_mostly_empty_column_becomes_a_sentence_and_a_uniform_one_a_banner() {
        let r: Vec<Vec<String>> = (0..12)
            .map(|i| {
                vec![
                    format!("c{i}"),
                    format!("t{i}"),
                    if i == 3 {
                        "email".into()
                    } else {
                        String::new()
                    },
                    "not run".into(),
                    String::new(),
                ]
            })
            .collect();
        let out = table(&["column", "type", "PII", "checked", "comment"], &r);
        assert!(out.starts_with("checked: not run (all 12 rows).\n\n| column | type |\n"));
        assert!(out.contains("PII is given for 1 of 12 rows only: c3 (email)."));
        assert!(!out.contains("comment"));
    }

    #[test]
    fn small_tables_and_varied_columns_stay() {
        let r = rows(&[&["a", ""], &["b", ""]]);
        assert_eq!(
            table(&["x", "y"], &r),
            "| x | y |\n|---|---|\n| a |  |\n| b |  |\n"
        );
        let r = rows(&[
            &["a", "1"],
            &["b", "1"],
            &["c", "1"],
            &["d", "1"],
            &["e", "2"],
            &["f", "1"],
        ]);
        assert!(table(&["x", "y"], &r).starts_with("| x | y |"));
        assert_eq!(table(&["x"], &[]), "_None._\n");
    }
    #[test]
    fn an_unfilled_manual_section_moves_to_the_end_and_a_filled_one_stays() {
        let page = "# T\n\nLead sentence of the page for its reader.\n\n## Notes\n\n<!-- ekos:manual id=\"a\" -->\n_Business notes about this table._\n<!-- /ekos:manual -->\n\n## Owner\n\n<!-- ekos:manual id=\"b\" -->\nThe sales desk.\n<!-- /ekos:manual -->\n";
        let s = settle_manual(page);
        assert!(!s.contains("## Notes"), "{s}");
        assert!(s.contains("## Owner\n\n<!-- ekos:manual id=\"b\" -->\nThe sales desk."));
        assert!(s.ends_with(&format!(
            "{TO_FILL}\n<!-- ekos:manual id=\"a\" -->\n<!-- Business notes about this table. -->\n<!-- /ekos:manual -->\n"
        )), "{s}");
        assert_eq!(settle_manual(&s), s, "idempotent");
        assert!(unfilled("<!-- Business notes about this table. -->"));
        assert!(!unfilled("Orders are booked by the sales desk."));
    }

    #[test]
    fn a_page_with_only_filled_sections_is_unchanged() {
        let page = "# T\n\n<!-- ekos:manual id=\"b\" -->\nText.\n<!-- /ekos:manual -->\n";
        assert_eq!(settle_manual(page), page);
    }
}
