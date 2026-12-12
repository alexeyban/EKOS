//! RFC 0298 §3/§5: readability rules R1–R15 over a generated documentation tree.
//!
//! Pure: pages come in as `(path, text)` pairs (paths relative to the tree's root, `/`-separated)
//! together with the set of other files present (the `.facts.json` sidecars R10 looks for). Each
//! rule measures a proxy for a judgement; the thresholds are [`Thresholds`], set from
//! `[docs.readability]` by the caller.
//!
//! Pages under `guide/` are the reader layer and are held to every rule; the other directories
//! are the reference and are held to the rules §4.6 names for them (R1, R2, R4, R5, R7, R9, R11
//! table width, R12, R13). Findings are grouped per page and rule, with how often it happened.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Every rule, in order.
pub const RULES: [&str; 15] = [
    "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14", "R15",
];

/// What a rule's finding does to `ekos docs check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Off,
    Warn,
    Fail,
}

impl Severity {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "warn" => Some(Self::Warn),
            "fail" => Some(Self::Fail),
            _ => None,
        }
    }
}

/// The measured limits (RFC 0298 §3 defaults).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    /// R1: the opening paragraph has at least this many words.
    pub lead_words: usize,
    /// R5: more than this many items rendered the same way is a pattern to summarise.
    pub repeat: usize,
    /// R9: a table column empty in at least this share (%) of its rows is dropped.
    pub empty_column_pct: usize,
    /// R11: words on a guide page (≈ 5 minutes).
    pub guide_words: usize,
    /// R11: columns of any table.
    pub table_columns: usize,
    /// R11: rows of a table on a guide page.
    pub table_rows: usize,
    /// R12: nodes of a diagram on a guide page.
    pub guide_diagram_nodes: usize,
    /// R12: nodes of a diagram on a reference page.
    pub reference_diagram_nodes: usize,
    /// R13: a column with one value over more than this many rows becomes a banner.
    pub banner_rows: usize,
    /// R14: identifier tokens in guide prose, % of all tokens.
    pub identifier_pct: usize,
    /// Severity per rule; a rule not named here warns.
    pub severity: BTreeMap<String, Severity>,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            lead_words: 8,
            repeat: 5,
            empty_column_pct: 90,
            guide_words: 1200,
            table_columns: 7,
            table_rows: 40,
            guide_diagram_nodes: 9,
            reference_diagram_nodes: 25,
            banner_rows: 5,
            identifier_pct: 15,
            severity: BTreeMap::new(),
        }
    }
}

impl Thresholds {
    pub fn severity_of(&self, rule: &str) -> Severity {
        self.severity.get(rule).copied().unwrap_or(Severity::Warn)
    }
}

/// One rule broken on one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub page: String,
    pub rule: String,
    pub severity: Severity,
    /// How many times on the page.
    pub count: usize,
    pub detail: String,
}

/// One page's measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageMeasure {
    pub page: String,
    pub guide: bool,
    pub words: usize,
    /// Reading time at 240 words a minute, rounded up.
    pub minutes: usize,
    pub findings: usize,
}

/// The whole tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub pages: usize,
    pub guide_pages: usize,
    pub warnings: usize,
    pub failures: usize,
    /// Pages with no finding, % of all pages.
    pub score: usize,
    /// Rule → findings.
    pub by_rule: BTreeMap<String, usize>,
    pub findings: Vec<Finding>,
    pub measures: Vec<PageMeasure>,
}

impl Report {
    pub fn failed(&self) -> bool {
        self.failures > 0
    }
}

// ---------------------------------------------------------------------------------------------
// Markdown, as far as the rules need it.

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Heading {
        level: usize,
        text: String,
    },
    Para(String),
    List(Vec<String>),
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Code {
        lang: String,
        body: String,
    },
    /// An `ekos:manual` section: its body.
    Manual(String),
    /// Any other HTML (comments, `<details>`): not shown as prose.
    Html,
}

fn strip_front_matter(text: &str) -> &str {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        return &rest[end + 5..];
    }
    text
}

fn front_matter_title(text: &str) -> Option<String> {
    let rest = text.strip_prefix("---\n")?;
    let end = rest.find("\n---\n")?;
    rest[..end].lines().find_map(|l| {
        l.strip_prefix("title:")
            .map(|t| t.trim().trim_matches('"').to_string())
    })
}

fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    // A `|` inside backticks or escaped is part of the cell.
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut tick = false;
    let mut prev = ' ';
    for c in t.chars() {
        if c == '`' {
            tick = !tick;
        }
        if c == '|' && !tick && prev != '\\' {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        prev = c;
    }
    out.push(cur.trim().to_string());
    out
}

fn is_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn list_item(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(r);
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        return t[digits..].strip_prefix(". ");
    }
    None
}

/// Lines `i..` until `stop` holds (exclusive), and the index after the closing line.
fn until(lines: &[&str], mut i: usize, stop: impl Fn(&str) -> bool) -> (String, usize) {
    let mut body = String::new();
    while i < lines.len() && !stop(lines[i]) {
        body.push_str(lines[i]);
        body.push('\n');
        i += 1;
    }
    (body, i + 1)
}

fn parse_table(lines: &[&str], mut i: usize) -> (Block, usize) {
    let header = cells(lines[i]);
    let mut rows = Vec::new();
    i += 1;
    while i < lines.len() && lines[i].trim().starts_with('|') {
        if !is_separator(lines[i]) {
            rows.push(cells(lines[i]));
        }
        i += 1;
    }
    (Block::Table { header, rows }, i)
}

fn parse_list(lines: &[&str], mut i: usize) -> (Block, usize) {
    let mut items: Vec<String> = Vec::new();
    while i < lines.len() {
        if let Some(it) = list_item(lines[i]) {
            items.push(it.to_string());
        } else if lines[i].starts_with("  ") && !lines[i].trim().is_empty() {
            if let Some(last) = items.last_mut() {
                last.push(' ');
                last.push_str(lines[i].trim());
            }
        } else {
            break;
        }
        i += 1;
    }
    (Block::List(items), i)
}

fn ends_paragraph(line: &str) -> bool {
    let l = line.trim();
    l.is_empty()
        || l.starts_with('#')
        || l.starts_with('|')
        || l.starts_with("```")
        || l.starts_with('<')
        || list_item(line).is_some()
}

fn parse_para(lines: &[&str], mut i: usize) -> (Block, usize) {
    let mut para = String::new();
    while i < lines.len() && !ends_paragraph(lines[i]) {
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(lines[i].trim());
        i += 1;
    }
    (Block::Para(para), i)
}

/// One block starting at a non-blank line `i`, and where the next one starts.
fn parse_block(lines: &[&str], i: usize) -> (Block, usize) {
    let t = lines[i].trim();
    if let Some(fence) = t.strip_prefix("```") {
        let (body, next) = until(lines, i + 1, |l| l.trim().starts_with("```"));
        (
            Block::Code {
                lang: fence.trim().to_string(),
                body,
            },
            next,
        )
    } else if t.starts_with("<!-- ekos:manual") {
        let (body, next) = until(lines, i + 1, |l| l.contains("<!-- /ekos:manual"));
        (Block::Manual(body), next)
    } else if t.starts_with("<!--") {
        let (_, next) = until(lines, i, |l| l.contains("-->"));
        (Block::Html, next)
    } else if t.starts_with('<') {
        (Block::Html, i + 1)
    } else if t.starts_with('#') {
        let level = t.chars().take_while(|c| *c == '#').count();
        let text = t[level..].trim().to_string();
        (Block::Heading { level, text }, i + 1)
    } else if t.starts_with('|') {
        parse_table(lines, i)
    } else if list_item(lines[i]).is_some() {
        parse_list(lines, i)
    } else {
        parse_para(lines, i)
    }
}

fn parse(body: &str) -> Vec<Block> {
    let lines: Vec<&str> = body.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim().is_empty() {
            i += 1;
            continue;
        }
        let (block, next) = parse_block(&lines, i);
        out.push(block);
        i = next;
    }
    out
}

fn words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count()
}

/// Is this token an identifier rather than a word a person reads? Backticked, `snake_case`,
/// a register id (`CON-4243`), or an upper-case code with a digit or underscore.
fn is_identifier(token: &str) -> bool {
    let t = token.trim_matches(|c: char| ",.;:!?()[]\"'*".contains(c));
    if t.is_empty() {
        return false;
    }
    if t.contains('`') || t.contains('_') {
        return true;
    }
    if let Some((head, tail)) = t.split_once('-')
        && head.len() >= 2
        && head.chars().all(|c: char| c.is_ascii_uppercase())
        && !tail.is_empty()
        && tail.chars().all(|c: char| c.is_ascii_digit())
    {
        return true;
    }
    t.len() >= 4
        && t.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && t.chars().any(|c: char| c.is_ascii_digit())
}

/// Skip to (and past) `close`.
fn skip_to(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, close: char) {
    for d in chars.by_ref() {
        if d == close {
            break;
        }
    }
}

/// An upper-case identifier (`ADEMPIERE__AD_ORG."AD_ORG_ID"`) becomes `X`.
fn mask_identifier(w: &str) -> &str {
    let core = w.trim_matches(|c: char| ",.;:".contains(c));
    let shaped = core
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "_.\"-".contains(c));
    if core.len() >= 2 && shaped && core.chars().any(|c: char| c.is_ascii_uppercase()) {
        "X"
    } else {
        w
    }
}

/// A line with everything that differs between instances replaced: backticked and quoted text,
/// numbers, link targets and upper-case identifiers.
fn normalise(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' | '\'' | '"' => {
                skip_to(&mut chars, c);
                out.push('_');
            }
            '(' if out.ends_with(']') => {
                skip_to(&mut chars, ')');
                out.push_str("(_)");
            }
            '[' => {
                skip_to(&mut chars, ']');
                out.push_str("[_]");
            }
            c if c.is_ascii_digit() => {
                while chars.peek().is_some_and(char::is_ascii_digit) {
                    chars.next();
                }
                out.push('0');
            }
            _ => out.push(c),
        }
    }
    out.split_whitespace()
        .map(mask_identifier)
        .collect::<Vec<_>>()
        .join(" ")
}

/// An `erDiagram`: entities, and attribute lines that are not keys.
fn er_nodes<'a>(lines: impl Iterator<Item = &'a str>) -> (BTreeSet<String>, usize) {
    let mut nodes = BTreeSet::new();
    let mut non_key = 0;
    let mut inside = false;
    for l in lines {
        if inside {
            inside = !l.starts_with('}');
            let key = l.contains(" PK") || l.contains(" FK") || l.contains(" UK");
            if inside && !key {
                non_key += 1;
            }
            continue;
        }
        if let Some(name) = l.strip_suffix('{') {
            nodes.insert(name.trim().to_string());
            inside = true;
        } else if let Some((left, rest)) = l.split_once(' ')
            && (rest.contains("--") || rest.contains(".."))
        {
            // `A ||--o{ B : label`
            nodes.insert(left.to_string());
            if let Some(right) = rest.split_whitespace().nth(1) {
                nodes.insert(right.to_string());
            }
        }
    }
    (nodes, non_key)
}

const C4_ELEMENTS: [&str; 11] = [
    "Person",
    "Person_Ext",
    "System",
    "System_Ext",
    "SystemDb",
    "SystemDb_Ext",
    "Container",
    "ContainerDb",
    "Container_Ext",
    "Component",
    "ComponentDb",
];

fn c4_nodes<'a>(lines: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    lines
        .filter_map(|l| l.split_once('('))
        .filter(|(call, _)| C4_ELEMENTS.contains(call))
        .map(|(_, args)| args.split(',').next().unwrap_or("").trim().to_string())
        .collect()
}

fn sequence_nodes<'a>(lines: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    let mut nodes = BTreeSet::new();
    for l in lines {
        if let Some(p) = l
            .strip_prefix("participant ")
            .or_else(|| l.strip_prefix("actor "))
        {
            nodes.insert(p.split(" as ").next().unwrap_or(p).trim().to_string());
        } else if let Some((a, b)) = l.split_once("->>") {
            nodes.insert(a.trim_end_matches('-').trim().to_string());
            nodes.insert(b.split(':').next().unwrap_or("").trim().to_string());
        }
    }
    nodes
}

/// The node id a flowchart fragment starts with (`a[Bronze]` → `a`), edge labels dropped.
fn flow_node(part: &str) -> Option<String> {
    let p = part
        .trim()
        .trim_start_matches(['-', '.', '=', 'o', 'x', '|']);
    let p = if p.starts_with('|') {
        p.split_once('|').map_or(p, |x| x.1)
    } else {
        p
    };
    let p = p.trim_start_matches(['|', ' ']);
    let end = p
        .find(|c: char| !(c.is_alphanumeric() || "_.-".contains(c)))
        .unwrap_or(p.len());
    let id = p[..end].trim_end_matches(['-', '.']);
    id.chars()
        .next()
        .is_some_and(char::is_alphanumeric)
        .then(|| id.to_string())
}

fn flow_nodes<'a>(lines: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    const SKIP: [&str; 9] = [
        "subgraph",
        "end",
        "classDef",
        "class ",
        "style ",
        "click ",
        "linkStyle",
        "direction",
        "%%",
    ];
    lines
        .filter(|l| !SKIP.iter().any(|s| l.starts_with(s)))
        .flat_map(|l| {
            l.split(['>', '<'])
                .flat_map(|p| p.split("---"))
                .flat_map(|p| p.split("-.-"))
                .flat_map(|p| p.split("==="))
                .filter_map(flow_node)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Nodes of a Mermaid diagram, and for an `erDiagram` how many attribute lines are not keys.
fn diagram_nodes(body: &str) -> (usize, usize) {
    let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
    let kind = lines.next().unwrap_or("");
    if kind.starts_with("erDiagram") {
        let (nodes, non_key) = er_nodes(lines);
        (nodes.len(), non_key)
    } else if kind.starts_with("C4") {
        (c4_nodes(lines).len(), 0)
    } else if kind.starts_with("sequenceDiagram") {
        (sequence_nodes(lines).len(), 0)
    } else {
        (flow_nodes(lines).len(), 0)
    }
}

// ---------------------------------------------------------------------------------------------
// The rules.

struct Page<'a> {
    path: &'a str,
    guide: bool,
    blocks: Vec<Block>,
    title: Option<String>,
}

#[derive(Default)]
struct Hits(BTreeMap<&'static str, (usize, String)>);

impl Hits {
    fn add(&mut self, rule: &'static str, detail: impl Into<String>) {
        let e = self.0.entry(rule).or_insert_with(|| (0, detail.into()));
        e.0 += 1;
    }
}

fn numeric(cell: &str) -> Option<f64> {
    let c: String = cell
        .trim()
        .trim_matches('*')
        .chars()
        .filter(|c| *c != ',' && *c != ' ')
        .collect();
    c.parse::<f64>().ok()
}

fn is_blank(cell: &str) -> bool {
    let c = cell.trim();
    c.is_empty() || c == "—" || c == "-" || c == "–"
}

/// R1: the first block under the title is a paragraph of `lead_words` words or more.
fn lead_with_meaning(p: &Page, t: &Thresholds, hits: &mut Hits) {
    let mut after_title = p
        .blocks
        .iter()
        .skip_while(|b| !matches!(b, Block::Heading { level: 1, .. }))
        .skip(1)
        .filter(|b| !matches!(b, Block::Html));
    match after_title.next() {
        Some(Block::Para(text)) if words(text) >= t.lead_words => {}
        Some(Block::Para(text)) => hits.add(
            "R1",
            format!(
                "the page opens with {} word(s) of prose; it should say what it covers and for whom",
                words(text)
            ),
        ),
        Some(Block::Manual(_)) => hits.add(
            "R1",
            "the page opens with a manual section, not a sentence about what it covers",
        ),
        Some(Block::Table { .. }) => hits.add("R1", "the page opens with a table, not a sentence"),
        Some(Block::List(_)) => hits.add("R1", "the page opens with a list, not a sentence"),
        Some(Block::Code { .. }) => hits.add("R1", "the page opens with a diagram or code"),
        Some(Block::Heading { .. }) | None => {
            hits.add("R1", "no sentence under the title before the first section")
        }
        Some(Block::Html) => {}
    }
}

fn is_values_header(h: &str) -> bool {
    let h = h.to_ascii_lowercase();
    h.contains("allowed value")
        || h.contains("accepted value")
        || h == "values"
        || h == "codes"
        || h.contains("code list")
}

/// A list of codes with no label: two or more items, none with a label beside it.
fn bare_codes(cell: &str) -> bool {
    let c = cell.trim();
    if c.is_empty() || c.contains("label unknown") {
        return false;
    }
    let items: Vec<&str> = c.split(',').map(str::trim).collect();
    items.len() >= 2
        && items.iter().all(|i| {
            let i = i.trim_matches('`');
            !i.is_empty() && !i.contains(' ') && !i.contains('=') && !i.contains(':')
        })
}

/// R2: codes travel with their labels.
fn codes_with_labels(p: &Page, hits: &mut Hits) {
    for b in &p.blocks {
        match b {
            Block::Table { header, rows } => {
                let cols: Vec<usize> = header
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| is_values_header(h))
                    .map(|(i, _)| i)
                    .collect();
                for r in rows {
                    for &c in &cols {
                        if r.get(c).is_some_and(|v| bare_codes(v)) {
                            hits.add("R2", "allowed values shown as bare codes, without labels");
                        }
                    }
                    for v in r {
                        if v.contains("accepted_values [") || v.contains("accepted_values: [") {
                            hits.add("R2", "allowed values shown as bare codes, without labels");
                        }
                    }
                }
            }
            Block::Para(v) | Block::Manual(v) if v.contains("accepted_values [") => {
                hits.add("R2", "allowed values shown as bare codes, without labels");
            }
            Block::List(items) => {
                for v in items.iter().filter(|v| v.contains("accepted_values [")) {
                    let _ = v;
                    hits.add("R2", "allowed values shown as bare codes, without labels");
                }
            }
            _ => {}
        }
    }
}

/// R3: a heading on a guide page carries a business name, not only an identifier.
fn business_names(p: &Page, hits: &mut Hits) {
    for b in &p.blocks {
        if let Block::Heading { level, text } = b
            && *level <= 3
        {
            let mut plain = String::new();
            let mut tick = false;
            for c in text.chars() {
                if c == '`' {
                    tick = !tick;
                } else if !tick {
                    plain.push(c);
                }
            }
            let has_word = plain.split_whitespace().any(|w| {
                let w = w.trim_matches(|c: char| !c.is_alphanumeric());
                w.len() >= 2 && !is_identifier(w) && w.chars().any(char::is_lowercase)
            });
            if !has_word {
                hits.add(
                    "R3",
                    format!(
                        "heading \"{text}\" is only an identifier; put the business name first"
                    ),
                );
            }
        }
    }
}

/// R5: no list (or table outside a column dictionary) repeats the same normalised line more than
/// `repeat` times.
fn pattern_first(p: &Page, t: &Thresholds, hits: &mut Hits) {
    let mut check = |lines: Vec<String>| {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for l in lines {
            *seen.entry(normalise(&l)).or_default() += 1;
        }
        for (shape, n) in seen {
            // A list of bare names has no fixed text to say once.
            let fixed = shape
                .split_whitespace()
                .filter(|w| {
                    w.chars().filter(|c: &char| c.is_alphabetic()).count() >= 2 && *w != "X"
                })
                .count();
            if n > t.repeat && fixed >= 2 {
                let shape: String = shape.chars().take(80).collect();
                hits.add(
                    "R5",
                    format!(
                        "{n} items render the same way (\"{shape}\"): say it once with the count and list the exceptions"
                    ),
                );
            }
        }
    };
    for b in &p.blocks {
        match b {
            Block::List(items) => check(items.clone()),
            Block::Table { header, rows }
                if !header
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case("column") || h.eq_ignore_ascii_case("#")) =>
            {
                check(rows.iter().map(|r| r.join(" | ")).collect());
            }
            _ => {}
        }
    }
}

fn links(text: &str) -> Vec<String> {
    text.match_indices("](")
        .filter_map(|(i, _)| {
            let rest = &text[i + 2..];
            rest.find(')').map(|e| rest[..e].to_string())
        })
        .collect()
}

/// R6: a guide list of entities is drawn from tier 1 or says which tier it shows.
fn rank_before_render(p: &Page, hits: &mut Hits) {
    let mut heading = String::new();
    let reference = |l: &String| l.contains("source/tables/") || l.contains("source/data-model/");
    for b in &p.blocks {
        let items: Vec<String> = match b {
            Block::Heading { text, .. } => {
                heading = text.to_ascii_lowercase();
                continue;
            }
            Block::List(items) => items.clone(),
            Block::Table { rows, .. } => rows.iter().map(|r| r.join(" ")).collect(),
            _ => continue,
        };
        let mixed = items
            .iter()
            .filter(|i| links(i).iter().any(reference))
            .count();
        if mixed > 1 && !heading.contains("tier") {
            hits.add(
                "R6",
                "a list of reference tables with no tier stated: list core entities, or label the tier",
            );
        }
    }
}

/// R7: no code-declared test on the business-rules page.
fn business_rules(p: &Page, hits: &mut Hits) {
    if !p.path.ends_with("business/business-rules.md") {
        return;
    }
    let tests = ["accepted_values", "not_null", "relationships"];
    for b in &p.blocks {
        let lines: Vec<String> = match b {
            // The rule itself: its id and statement. A rule may be *checked by* such a test.
            Block::Table { rows, .. } => rows
                .iter()
                .map(|r| r.iter().take(2).cloned().collect::<Vec<_>>().join(" "))
                .collect(),
            Block::List(items) => items.clone(),
            Block::Para(t) => vec![t.clone()],
            _ => continue,
        };
        for l in lines {
            if tests.iter().any(|w| l.contains(w)) {
                hits.add(
                    "R7",
                    "a code-declared test (accepted_values / not_null / relationships) on the business-rules page; it belongs in the data-quality register",
                );
            }
        }
    }
}

/// R8: no zero row in an at-a-glance table; on a guide page every count says "so what".
fn numbers_with_judgement(p: &Page, hits: &mut Hits) {
    for b in &p.blocks {
        match b {
            Block::Table { header, rows }
                if (2..=3).contains(&header.len()) && !rows.is_empty() =>
            {
                let counted = rows
                    .iter()
                    .filter(|r| r.get(1).and_then(|c| numeric(c)).is_some())
                    .count();
                if counted * 2 < rows.len() {
                    continue;
                }
                for r in rows {
                    let Some(n) = r.get(1).and_then(|c| numeric(c)) else {
                        continue;
                    };
                    if n == 0.0 {
                        hits.add(
                            "R8",
                            format!(
                                "\"{}: 0\" shown; a zero or not-applicable count is left out",
                                r[0]
                            ),
                        );
                    } else if p.guide && r.get(2).is_none_or(|c| is_blank(c)) {
                        hits.add(
                            "R8",
                            format!(
                                "\"{}\" is a count with no comparison, consequence or next step",
                                r[0]
                            ),
                        );
                    }
                }
            }
            Block::List(items) => {
                for i in items {
                    if i.trim_end().ends_with(": 0") || i.trim_end().ends_with(": **0**") {
                        hits.add("R8", format!("\"{i}\" shown; a zero count is left out"));
                    }
                }
            }
            _ => {}
        }
    }
}

/// A manual section's body is only the generator's prompt.
fn unfilled(body: &str) -> bool {
    let lines: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.is_empty()
        || lines
            .iter()
            .all(|l| l.len() >= 2 && l.starts_with('_') && l.ends_with('_'))
}

/// R9: no mostly empty table column; no visible placeholder.
fn no_blanks(p: &Page, t: &Thresholds, hits: &mut Hits) {
    for b in &p.blocks {
        match b {
            Block::Table { header, rows } if rows.len() >= 3 => {
                for (c, h) in header.iter().enumerate() {
                    let empty = rows
                        .iter()
                        .filter(|r| r.get(c).is_none_or(|v| is_blank(v)))
                        .count();
                    if empty * 100 >= rows.len() * t.empty_column_pct {
                        let name = if h.is_empty() { "(unnamed)" } else { h };
                        hits.add(
                            "R9",
                            format!(
                                "column \"{name}\" is empty in {empty} of {} rows: drop it and state its few values in a sentence",
                                rows.len()
                            ),
                        );
                    }
                }
            }
            Block::Manual(body) if unfilled(body) => hits.add(
                "R9",
                "an unfilled manual section shows its prompt: render nothing and list it on guide/attention.md",
            ),
            _ => {}
        }
    }
}

/// R10: a guide page's prose has its fact list beside it.
fn grounded(p: &Page, files: &BTreeSet<String>, hits: &mut Hits) {
    let prose = p.blocks.iter().any(|b| matches!(b, Block::Para(_)));
    let sidecar = format!("{}.facts.json", p.path.trim_end_matches(".md"));
    if prose && !files.contains(&sidecar) {
        hits.add(
            "R10",
            format!("prose with no fact list ({sidecar} is missing)"),
        );
    }
}

/// R11: reading time, table width and (guide) table length.
fn size_budgets(p: &Page, t: &Thresholds, total_words: usize, hits: &mut Hits) {
    if p.guide && total_words > t.guide_words {
        hits.add(
            "R11",
            format!(
                "{total_words} words (max {}): move detail to the reference page",
                t.guide_words
            ),
        );
    }
    for b in &p.blocks {
        if let Block::Table { header, rows } = b {
            if header.len() > t.table_columns {
                hits.add(
                    "R11",
                    format!(
                        "table has {} columns (max {})",
                        header.len(),
                        t.table_columns
                    ),
                );
            }
            if p.guide && rows.len() > t.table_rows {
                hits.add(
                    "R11",
                    format!("table has {} rows (max {})", rows.len(), t.table_rows),
                );
            }
        }
    }
}

/// R12: small diagrams; an ER diagram lists keys only.
fn small_diagrams(p: &Page, t: &Thresholds, hits: &mut Hits) {
    let max = if p.guide {
        t.guide_diagram_nodes
    } else {
        t.reference_diagram_nodes
    };
    for b in &p.blocks {
        if let Block::Code { lang, body } = b
            && lang == "mermaid"
        {
            let (nodes, non_key) = diagram_nodes(body);
            if nodes > max {
                hits.add(
                    "R12",
                    format!("diagram has {nodes} nodes (max {max}): split it by area or process"),
                );
            }
            if non_key > 0 {
                hits.add(
                    "R12",
                    format!("ER diagram lists {non_key} non-key attribute(s): show keys only"),
                );
            }
        }
    }
}

/// R13: a column with one value in every row is a banner above the table.
fn status_banner(p: &Page, t: &Thresholds, hits: &mut Hits) {
    for b in &p.blocks {
        if let Block::Table { header, rows } = b
            && rows.len() > t.banner_rows
        {
            for (c, h) in header.iter().enumerate().skip(1) {
                let values: BTreeSet<&str> = rows
                    .iter()
                    .map(|r| r.get(c).map_or("", String::as_str).trim())
                    .collect();
                if values.len() == 1
                    && let Some(v) = values.iter().next()
                    && !is_blank(v)
                {
                    hits.add(
                        "R13",
                        format!(
                            "column \"{h}\" has one value (\"{v}\") in {} rows: say it once above the table",
                            rows.len()
                        ),
                    );
                }
            }
        }
    }
}

/// R14: identifiers in guide prose stay at or below `identifier_pct` % of its tokens.
fn provenance_in_footer(p: &Page, t: &Thresholds, hits: &mut Hits) {
    let mut total = 0;
    let mut ids = 0;
    for b in &p.blocks {
        let text = match b {
            Block::Para(s) => s.clone(),
            Block::List(items) => items.join(" "),
            _ => continue,
        };
        // A link's target is not read; its label is.
        let mut shown = String::new();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("](") {
            shown.push_str(&rest[..i]);
            rest = rest[i + 2..].split_once(')').map_or("", |x| x.1);
        }
        shown.push_str(rest);
        for tok in shown.split_whitespace() {
            if tok.chars().any(char::is_alphanumeric) {
                total += 1;
                if is_identifier(tok) {
                    ids += 1;
                }
            }
        }
    }
    if total >= 20 && ids * 100 > total * t.identifier_pct {
        hits.add(
            "R14",
            format!(
                "{}% of the prose is identifiers (max {}%): name things in words, keep ids for links and the engineers' box",
                ids * 100 / total,
                t.identifier_pct
            ),
        );
    }
}

/// R15: the home page's first section links into `guide/`.
fn navigate_by_reader(p: &Page, hits: &mut Hits) {
    let mut h2 = 0;
    let mut found = false;
    for b in &p.blocks {
        let text = match b {
            Block::Heading { level: 2, .. } => {
                h2 += 1;
                if h2 > 1 {
                    break;
                }
                continue;
            }
            Block::Para(s) => s.clone(),
            Block::List(items) => items.join(" "),
            Block::Table { rows, .. } => rows.iter().map(|r| r.join(" ")).collect(),
            _ => continue,
        };
        if links(&text).iter().any(|l| l.starts_with("guide/")) {
            found = true;
        }
    }
    if !found {
        hits.add(
            "R15",
            "the home page's first section does not link into guide/: start from the reader and the task",
        );
    }
}

fn table_key(title: &str) -> (String, String) {
    let full = title
        .trim_matches(['`', '"'])
        .replace(['`', '"'], "")
        .to_ascii_lowercase();
    let last = full.rsplit('.').next().unwrap_or(&full).to_string();
    (full, last)
}

/// Does the page render a table's column list?
fn has_column_list(p: &Page) -> bool {
    p.blocks.iter().any(|b| {
        matches!(b, Block::Table { header, .. }
        if header.iter().any(|h| h.eq_ignore_ascii_case("column"))
            && header.iter().any(|h| {
                let h = h.to_ascii_lowercase();
                h == "type" || h.contains("null")
            }))
    })
}

/// R4: no two pages render the same table's column list.
fn one_subject_one_page(pages: &[Page], hits: &mut BTreeMap<String, Hits>) {
    let mut by_last: BTreeMap<String, Vec<(&str, String)>> = BTreeMap::new();
    for p in pages.iter().filter(|p| has_column_list(p)) {
        let Some(title) = &p.title else { continue };
        let (full, last) = table_key(title);
        by_last.entry(last).or_default().push((p.path, full));
    }
    for group in by_last.values() {
        for (i, (a, fa)) in group.iter().enumerate() {
            for (b, fb) in group.iter().skip(i + 1) {
                if fa == fb || !fa.contains('.') || !fb.contains('.') {
                    hits.entry((*a).to_string()).or_default().add(
                        "R4",
                        format!(
                            "{b} also lists this table's columns: keep one page and link to it"
                        ),
                    );
                    hits.entry((*b).to_string()).or_default().add(
                        "R4",
                        format!(
                            "{a} also lists this table's columns: keep one page and link to it"
                        ),
                    );
                }
            }
        }
    }
}

/// Run every rule on a tree. `files` holds every file path in the tree (sidecars included).
pub fn check(pages: &[(String, String)], files: &BTreeSet<String>, t: &Thresholds) -> Report {
    let parsed: Vec<Page> = pages
        .iter()
        .map(|(path, text)| Page {
            path,
            guide: path.starts_with("guide/"),
            blocks: parse(strip_front_matter(text)),
            title: front_matter_title(text).or_else(|| {
                parse(strip_front_matter(text))
                    .into_iter()
                    .find_map(|b| match b {
                        Block::Heading { level: 1, text } => Some(text),
                        _ => None,
                    })
            }),
        })
        .collect();
    let mut hits: BTreeMap<String, Hits> = BTreeMap::new();
    let mut measures = Vec::new();
    for p in &parsed {
        let h = hits.entry(p.path.to_string()).or_default();
        let total_words: usize = p
            .blocks
            .iter()
            .map(|b| match b {
                Block::Para(s) | Block::Heading { text: s, .. } => words(s),
                Block::List(items) => items.iter().map(|i| words(i)).sum(),
                _ => 0,
            })
            .sum();
        lead_with_meaning(p, t, h);
        codes_with_labels(p, h);
        pattern_first(p, t, h);
        business_rules(p, h);
        numbers_with_judgement(p, h);
        no_blanks(p, t, h);
        size_budgets(p, t, total_words, h);
        small_diagrams(p, t, h);
        status_banner(p, t, h);
        if p.guide {
            business_names(p, h);
            rank_before_render(p, h);
            grounded(p, files, h);
            provenance_in_footer(p, t, h);
        }
        if p.path == "index.md" {
            navigate_by_reader(p, h);
        }
        measures.push(PageMeasure {
            page: p.path.to_string(),
            guide: p.guide,
            words: total_words,
            minutes: total_words.div_ceil(240),
            findings: 0,
        });
    }
    one_subject_one_page(&parsed, &mut hits);
    let mut findings = Vec::new();
    for (page, h) in hits {
        for (rule, (count, detail)) in h.0 {
            let severity = t.severity_of(rule);
            if severity == Severity::Off {
                continue;
            }
            findings.push(Finding {
                page: page.clone(),
                rule: rule.to_string(),
                severity,
                count,
                detail,
            });
        }
    }
    let mut per_page: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &findings {
        *per_page.entry(f.page.as_str()).or_default() += 1;
    }
    for m in &mut measures {
        m.findings = per_page.get(m.page.as_str()).copied().unwrap_or(0);
    }
    let mut by_rule = BTreeMap::new();
    for f in &findings {
        *by_rule.entry(f.rule.clone()).or_default() += 1;
    }
    let clean = measures.iter().filter(|m| m.findings == 0).count();
    Report {
        pages: measures.len(),
        guide_pages: measures.iter().filter(|m| m.guide).count(),
        warnings: findings
            .iter()
            .filter(|f| f.severity == Severity::Warn)
            .count(),
        failures: findings
            .iter()
            .filter(|f| f.severity == Severity::Fail)
            .count(),
        score: (clean * 100).checked_div(measures.len()).unwrap_or(100),
        by_rule,
        findings,
        measures,
    }
}

/// The one-page report (§5).
pub fn render(r: &Report) -> String {
    let mut out = String::new();
    let mut by_page: BTreeMap<&str, Vec<&Finding>> = BTreeMap::new();
    for f in &r.findings {
        by_page.entry(f.page.as_str()).or_default().push(f);
    }
    for m in &r.measures {
        match by_page.get(m.page.as_str()) {
            None if m.guide => {
                out.push_str(&format!("{:<44} ok      {} min read\n", m.page, m.minutes))
            }
            None => {}
            Some(fs) => {
                out.push_str(&format!("{}\n", m.page));
                for f in fs {
                    let times = if f.count > 1 {
                        format!(" (×{})", f.count)
                    } else {
                        String::new()
                    };
                    out.push_str(&format!("  {:<4} {}{times}\n", f.rule, f.detail));
                }
            }
        }
    }
    let mut ordered: Vec<(&String, &usize)> = r.by_rule.iter().collect();
    ordered.sort_by_key(|(k, _)| k[1..].parse::<usize>().unwrap_or(usize::MAX));
    let rules: Vec<String> = ordered.iter().map(|(k, v)| format!("{k} {v}")).collect();
    out.push_str(&format!(
        "summary: {} pages ({} in guide/), {} warnings, {} failures — score {}/100\n",
        r.pages, r.guide_pages, r.warnings, r.failures, r.score
    ));
    if !rules.is_empty() {
        out.push_str(&format!("by rule: {}\n", rules.join(", ")));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Reader evals (§5): questions a newcomer asks, each answered by a page within its first screens.

/// `evals/docs-reader/<project>.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderEval {
    pub project: String,
    pub questions: Vec<ReaderQuestion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderQuestion {
    pub id: String,
    pub question: String,
    /// The page that should answer it, relative to the tree's root.
    pub page: String,
    /// The heading the answer sits under; none: the top of the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Text the answer must hold (case is ignored).
    pub facts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderAnswer {
    pub id: String,
    pub page: String,
    pub passed: bool,
    /// Facts not found in the answer's region.
    pub missing: Vec<String>,
    pub detail: String,
}

/// Lines read for an answer: the heading path plus this many non-blank lines.
pub const ANSWER_LINES: usize = 40;

/// The region a reader sees first: from `section`'s heading (else the page's title) through
/// [`ANSWER_LINES`] non-blank lines, front matter and HTML comments left out.
fn answer_region(text: &str, section: Option<&str>) -> Option<String> {
    let body = strip_front_matter(text);
    let lines: Vec<&str> = body
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("<!--"))
        .collect();
    let start = match section {
        None => 0,
        Some(s) => {
            let want = s.trim().to_ascii_lowercase();
            lines.iter().position(|l| {
                let t = l.trim();
                t.starts_with('#')
                    && t.trim_start_matches('#')
                        .trim()
                        .to_ascii_lowercase()
                        .contains(&want)
            })?
        }
    };
    Some(
        lines[start..]
            .iter()
            .take(ANSWER_LINES + 1)
            .copied()
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Run a reader eval on a tree's pages (no model: the facts must be on the page, near the top).
pub fn reader_eval(pages: &BTreeMap<String, String>, eval: &ReaderEval) -> Vec<ReaderAnswer> {
    eval.questions
        .iter()
        .map(|q| {
            let answer = |passed, missing, detail: String| ReaderAnswer {
                id: q.id.clone(),
                page: q.page.clone(),
                passed,
                missing,
                detail,
            };
            let Some(text) = pages.get(&q.page) else {
                return answer(false, q.facts.clone(), "the page does not exist".into());
            };
            let Some(region) = answer_region(text, q.section.as_deref()) else {
                return answer(
                    false,
                    q.facts.clone(),
                    format!("no heading \"{}\"", q.section.as_deref().unwrap_or("")),
                );
            };
            let lower = region.to_lowercase();
            let missing: Vec<String> = q
                .facts
                .iter()
                .filter(|f| !lower.contains(&f.to_lowercase()))
                .cloned()
                .collect();
            if missing.is_empty() {
                answer(true, missing, "answered".into())
            } else {
                answer(
                    false,
                    missing,
                    format!("not within the first {ANSWER_LINES} lines of the answer's section"),
                )
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(path: &str, text: &str) -> Report {
        run_with(path, text, &BTreeSet::new())
    }

    fn run_with(path: &str, text: &str, files: &BTreeSet<String>) -> Report {
        check(
            &[(path.to_string(), text.to_string())],
            files,
            &Thresholds::default(),
        )
    }

    fn rules(r: &Report) -> BTreeSet<String> {
        r.findings.iter().map(|f| f.rule.clone()).collect()
    }

    const LEAD: &str =
        "This page describes the orders a customer places and is meant for analysts.";

    #[test]
    fn r1_the_page_leads_with_a_sentence() {
        let bad = "# Orders\n\n<!-- ekos:manual id=\"x\" -->\nWritten.\n<!-- /ekos:manual -->\n";
        assert!(rules(&run("a.md", bad)).contains("R1"));
        let short = "# Orders\n\nOrders.\n";
        assert!(rules(&run("a.md", short)).contains("R1"));
        let table = "# Orders\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        assert!(rules(&run("a.md", table)).contains("R1"));
        let good = format!("---\ntitle: x\n---\n\n# Orders\n\n{LEAD}\n");
        assert!(!rules(&run("a.md", &good)).contains("R1"));
    }

    #[test]
    fn r2_codes_need_labels() {
        let bad = format!(
            "# T\n\n{LEAD}\n\n| Column | Allowed values |\n|---|---|\n| `DOCSTATUS` | CO, DR, VO |\n"
        );
        assert!(rules(&run("a.md", &bad)).contains("R2"));
        let tests = format!("# T\n\n{LEAD}\n\n- `X`: accepted_values ['A', 'B']\n");
        assert!(rules(&run("a.md", &tests)).contains("R2"));
        let good = format!(
            "# T\n\n{LEAD}\n\n| Column | Allowed values |\n|---|---|\n| `DOCSTATUS` | `CO` Completed, `DR` Drafted |\n| `X` | A, B (label unknown) |\n"
        );
        assert!(!rules(&run("a.md", &good)).contains("R2"));
    }

    #[test]
    fn r3_guide_headings_carry_a_business_name() {
        let bad = format!("# C_ORDER\n\n{LEAD}\n");
        assert!(rules(&run("guide/entities/c_order.md", &bad)).contains("R3"));
        let good = format!("# Sales / Purchase Order (`C_ORDER`)\n\n{LEAD}\n");
        assert!(!rules(&run("guide/entities/c_order.md", &good)).contains("R3"));
        // The reference is not held to R3.
        assert!(!rules(&run("source/tables/c_order.md", &bad)).contains("R3"));
    }

    #[test]
    fn r4_one_table_one_column_list() {
        let page = |title: &str| {
            format!(
                "---\ntitle: \"{title}\"\n---\n\n# {title}\n\n{LEAD}\n\n| Column | Type |\n|---|---|\n| a | int |\n"
            )
        };
        let r = check(
            &[
                ("source/tables/public.film.md".into(), page("public.film")),
                ("source/data-model/film/film.md".into(), page("FILM")),
                (
                    "target/silver/tables/public__film.md".into(),
                    page("public__film"),
                ),
            ],
            &BTreeSet::new(),
            &Thresholds::default(),
        );
        let r4: Vec<&str> = r
            .findings
            .iter()
            .filter(|f| f.rule == "R4")
            .map(|f| f.page.as_str())
            .collect();
        assert_eq!(
            r4,
            vec![
                "source/data-model/film/film.md",
                "source/tables/public.film.md"
            ]
        );
    }

    #[test]
    fn r5_repeated_items_are_a_pattern() {
        let steps: String = (1..=7)
            .map(|i| format!("{i}. `F{i}` = computed as `CASE \"F{i}\" WHEN 'Y' THEN TRUE END`.\n"))
            .collect();
        let bad = format!("# T\n\n{LEAD}\n\n{steps}");
        let r = run("a.md", &bad);
        assert!(rules(&r).contains("R5"), "{r:?}");
        let few: String = (1..=5)
            .map(|i| format!("{i}. `F{i}` = computed as `CASE`.\n"))
            .collect();
        assert!(!rules(&run("a.md", &format!("# T\n\n{LEAD}\n\n{few}"))).contains("R5"));
        // A column dictionary lists different things; it is not a pattern.
        let dict: String = (1..=9).map(|i| format!("| `c{i}` | int |\n")).collect();
        let dict = format!("# T\n\n{LEAD}\n\n| Column | Type |\n|---|---|\n{dict}");
        assert!(!rules(&run("a.md", &dict)).contains("R5"));
        let names: String = (1..=9).map(|i| format!("- `name{i}`\n")).collect();
        assert!(!rules(&run("a.md", &format!("# T\n\n{LEAD}\n\n{names}"))).contains("R5"));
    }

    #[test]
    fn r6_guide_lists_of_reference_tables_state_their_tier() {
        let list = "- [a](../../source/tables/a.md)\n- [b](../../source/tables/b.md)\n";
        let bad = format!("# Sales area\n\n{LEAD}\n\n## Entities\n\n{list}");
        assert!(rules(&run("guide/areas/sales.md", &bad)).contains("R6"));
        let good = format!("# Sales area\n\n{LEAD}\n\n## Other tables (tier 2)\n\n{list}");
        assert!(!rules(&run("guide/areas/sales.md", &good)).contains("R6"));
    }

    #[test]
    fn r7_tests_are_not_business_rules() {
        let bad = format!(
            "# Rules\n\n{LEAD}\n\n| ID | Rule |\n|---|---|\n| BR-1 | x: accepted_values ['A'] |\n"
        );
        assert!(rules(&run("business/business-rules.md", &bad)).contains("R7"));
        let good = format!(
            "# Rules\n\n{LEAD}\n\n| ID | Rule | Checked by |\n|---|---|---|\n| BR-1 | only completed orders are sales | not_null: not run |\n"
        );
        assert!(
            !rules(&run("business/business-rules.md", &good)).contains("R7"),
            "a rule may be checked by a not_null test"
        );
    }

    #[test]
    fn r8_counts_need_a_judgement_and_zeros_go() {
        let zero = format!(
            "# Home\n\n{LEAD}\n\n| Item | Count |\n|---|---|\n| Tables | 71 |\n| Talend jobs | 0 |\n"
        );
        let r = run("index.md", &zero);
        assert_eq!(
            r.findings
                .iter()
                .filter(|f| f.rule == "R8")
                .map(|f| f.count)
                .sum::<usize>(),
            1
        );
        let bare =
            format!("# Area\n\n{LEAD}\n\n| Item | Count |\n|---|---|\n| conflicts | 440 |\n");
        assert!(rules(&run("guide/attention.md", &bare)).contains("R8"));
        let judged = format!(
            "# Area\n\n{LEAD}\n\n| Item | Count | So what |\n|---|---|---|\n| conflicts | 440 | 12 touch the marts: review these first |\n"
        );
        assert!(!rules(&run("guide/attention.md", &judged)).contains("R8"));
    }

    #[test]
    fn r9_blank_columns_and_prompts_go() {
        let bad = format!(
            "# T\n\n{LEAD}\n\n| a | b |\n|---|---|\n| 1 | |\n| 2 | |\n| 3 | |\n\n<!-- ekos:manual id=\"m\" -->\n_Business meaning._\n<!-- /ekos:manual -->\n"
        );
        let r = run("a.md", &bad);
        assert_eq!(
            r.findings.iter().find(|f| f.rule == "R9").map(|f| f.count),
            Some(2)
        );
        let good = format!(
            "# T\n\n{LEAD}\n\n| a | b |\n|---|---|\n| 1 | x |\n| 2 | y |\n| 3 | z |\n\n<!-- ekos:manual id=\"m\" -->\nOrders are booked by the sales desk.\n<!-- /ekos:manual -->\n"
        );
        assert!(!rules(&run("a.md", &good)).contains("R9"));
    }

    #[test]
    fn r10_guide_prose_has_its_fact_list() {
        let page = format!("# Sales orders\n\n{LEAD}\n");
        assert!(rules(&run("guide/entities/c_order.md", &page)).contains("R10"));
        let files = BTreeSet::from(["guide/entities/c_order.facts.json".to_string()]);
        assert!(!rules(&run_with("guide/entities/c_order.md", &page, &files)).contains("R10"));
    }

    #[test]
    fn r11_size_budgets() {
        let long = format!("# Sales orders\n\n{}\n", "word ".repeat(1300));
        assert!(rules(&run("guide/entities/c_order.md", &long)).contains("R11"));
        let wide = format!(
            "# T\n\n{LEAD}\n\n| a | b | c | d | e | f | g | h |\n|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |\n"
        );
        assert!(rules(&run("source/tables/x.md", &wide)).contains("R11"));
        let rows: String = (0..41).map(|i| format!("| {i} | x{i} |\n")).collect();
        let tall = format!("# Sales orders\n\n{LEAD}\n\n| a | b |\n|---|---|\n{rows}");
        assert!(rules(&run("guide/entities/c_order.md", &tall)).contains("R11"));
        // A reference page may be long.
        assert!(!rules(&run("source/tables/x.md", &tall)).contains("R11"));
    }

    #[test]
    fn r12_small_diagrams_with_keys_only() {
        let nodes: String = (0..10)
            .map(|i| format!("  N{i} --> N{}\n", i + 1))
            .collect();
        let flow = format!("# Flow of orders\n\n{LEAD}\n\n```mermaid\nflowchart LR\n{nodes}```\n");
        assert!(rules(&run("guide/processes/o2c.md", &flow)).contains("R12"));
        assert!(!rules(&run("architecture/flow.md", &flow)).contains("R12"));
        let er = format!(
            "# T\n\n{LEAD}\n\n```mermaid\nerDiagram\n  A {{\n    int id PK\n    text name\n  }}\n  A ||--o{{ B : has\n```\n"
        );
        let r = run("source/er.md", &er);
        assert!(
            r.findings
                .iter()
                .any(|f| f.rule == "R12" && f.detail.contains("non-key"))
        );
        let keys = format!(
            "# T\n\n{LEAD}\n\n```mermaid\nerDiagram\n  A {{\n    int id PK\n  }}\n  A ||--o{{ B : has\n```\n"
        );
        assert!(!rules(&run("source/er.md", &keys)).contains("R12"));
    }

    #[test]
    fn r12_counts_nodes_of_each_diagram_kind() {
        assert_eq!(
            diagram_nodes("flowchart LR\n  a[Bronze] --> b(Silver)\n  b -->|dbt| c\n").0,
            3
        );
        assert_eq!(
            diagram_nodes(
                "C4Context\n  Person(u, \"User\")\n  System(s, \"S\")\n  Rel(u, s, \"uses\")\n"
            )
            .0,
            2
        );
        assert_eq!(
            diagram_nodes("sequenceDiagram\n  A->>B: hi\n  B-->>C: ok\n").0,
            3
        );
    }

    #[test]
    fn r13_one_value_columns_become_a_banner() {
        let rows: String = (0..6).map(|i| format!("| T{i} | not run |\n")).collect();
        let bad = format!("# T\n\n{LEAD}\n\n| Test | Checked by |\n|---|---|\n{rows}");
        assert!(rules(&run("quality/x.md", &bad)).contains("R13"));
        let rows: String = (0..5).map(|i| format!("| T{i} | not run |\n")).collect();
        let few = format!("# T\n\n{LEAD}\n\n| Test | Checked by |\n|---|---|\n{rows}");
        assert!(!rules(&run("quality/x.md", &few)).contains("R13"));
    }

    #[test]
    fn r14_guide_prose_is_words_not_identifiers() {
        let bad = format!(
            "# Sales orders\n\n{LEAD} See `CON-4243` `CBPARTNERBILL_CORDER` `ADEMPIERE__C_ORDER` CON-4244 BR-292 TR-453 `C_ORDER_ID` `AD_ORG_ID` `X_1` `Y_2`.\n"
        );
        assert!(rules(&run("guide/entities/c_order.md", &bad)).contains("R14"));
        let good = format!(
            "# Sales orders\n\n{LEAD} Each order belongs to one business partner, and an order has many order lines that are shipped and invoiced ([details](../../source/tables/adempiere.c_order.md)).\n"
        );
        assert!(!rules(&run("guide/entities/c_order.md", &good)).contains("R14"));
    }

    #[test]
    fn r15_the_home_page_starts_from_the_reader() {
        let bad = format!("# Home\n\n{LEAD}\n\n## Contents\n\n- [Coverage](coverage.md)\n");
        assert!(rules(&run("index.md", &bad)).contains("R15"));
        let good = format!(
            "# Home\n\n{LEAD}\n\n## Start here\n\n- Analyst: [questions the marts answer](guide/questions.md)\n"
        );
        assert!(!rules(&run("index.md", &good)).contains("R15"));
    }

    #[test]
    fn severity_comes_from_the_thresholds() {
        let page = "# T\n\nshort\n";
        let mut t = Thresholds::default();
        t.severity.insert("R1".into(), Severity::Fail);
        let r = check(&[("a.md".into(), page.into())], &BTreeSet::new(), &t);
        assert!(r.failed());
        t.severity.insert("R1".into(), Severity::Off);
        let r = check(&[("a.md".into(), page.into())], &BTreeSet::new(), &t);
        assert!(!rules(&r).contains("R1"));
        t.lead_words = 1;
        t.severity.clear();
        let r = check(&[("a.md".into(), page.into())], &BTreeSet::new(), &t);
        assert!(!rules(&r).contains("R1"));
    }

    #[test]
    fn identifiers_and_shapes() {
        for id in ["`x`", "C_ORDER", "CON-4243", "AD_ORG_ID", "CBPARTNER2"] {
            assert!(is_identifier(id), "{id}");
        }
        for w in ["Order", "PII", "SQL", "orders,", "C4"] {
            assert!(!is_identifier(w), "{w}");
        }
        assert_eq!(
            normalise("4. (result) `ISACTIVE` = computed as `CASE`."),
            normalise("17. (result) `POSTED` = computed as `CASE x`.")
        );
        assert_eq!(
            normalise("| CON-4240 | ADEMPIERE__AD_ORG.\"AD_ORG_ID\" | not run |"),
            normalise("| CON-4277 | ADEMPIERE__C_ELEMENTVALUE.\"C_ELEMENTVALUE_ID\" | not run |")
        );
    }
    #[test]
    fn a_reader_question_passes_when_its_facts_are_near_the_top_of_its_section() {
        let filler: String = (0..50).map(|i| format!("line {i}\n")).collect();
        let page = format!(
            "---\ntitle: x\n---\n# Orders\n\n{LEAD}\n\n## Lifecycle\n\n`CO` Completed, `DR` Drafted\n\n## Later\n\n{filler}`VO` Voided\n"
        );
        let pages = BTreeMap::from([("guide/entities/c_order.md".to_string(), page)]);
        let q = |id: &str, section: Option<&str>, facts: &[&str]| ReaderQuestion {
            id: id.into(),
            question: "?".into(),
            page: "guide/entities/c_order.md".into(),
            section: section.map(str::to_string),
            facts: facts.iter().map(ToString::to_string).collect(),
        };
        let eval = ReaderEval {
            project: "t".into(),
            questions: vec![
                q("ok", Some("lifecycle"), &["co", "Completed"]),
                q("top", None, &["Completed"]),
                q("deep", None, &["Voided"]),
                q("nosection", Some("Keys"), &["x"]),
                ReaderQuestion {
                    page: "guide/missing.md".into(),
                    ..q("nopage", None, &["x"])
                },
            ],
        };
        let r = reader_eval(&pages, &eval);
        let passed: Vec<bool> = r.iter().map(|a| a.passed).collect();
        assert_eq!(passed, vec![true, true, false, false, false], "{r:?}");
        assert_eq!(r[2].missing, vec!["Voided".to_string()]);
    }
}
