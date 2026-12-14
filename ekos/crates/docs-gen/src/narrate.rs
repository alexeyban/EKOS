//! RFC 0298 §4.4 level 2: narration a model writes from a page's facts, kept only where every
//! sentence is supported. Pure: the CLI makes the call (`--narrate`, opt-in) and caches by
//! [`Bundle::hash`].
//!
//! A [`Bundle`] is the facts one block may use (`F1`, `F2`, …) and the level-1 text to fall back
//! to. [`check`]:
//!
//! 1. splits the answer into sentences;
//! 2. rejects a sentence without a citation, or citing an id the bundle does not have;
//! 3. rejects a sentence naming an identifier, a code or a number that none of its cited facts
//!    holds;
//! 4. falls back to the level-1 text when nothing survives.

use serde::{Deserialize, Serialize};

/// One fact the model may use, as text, with its id in the page's fact list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// `F1`, `F2`, … — what a sentence cites.
    pub id: String,
    /// The fact id in `.facts.json` (`table:…`, `column:…`).
    pub source: String,
    pub text: String,
}

/// What one narrated block may say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    /// `<page>#<block>`.
    pub key: String,
    /// What the block is about, for the prompt.
    pub subject: String,
    pub facts: Vec<Fact>,
    /// The level-1 text, used when narration is off or nothing survives the check.
    pub fallback: String,
}

/// Bump when the prompt changes: cached narration made with another prompt is not reused.
pub const PROMPT_VERSION: &str = "rfc0298-narrate-v1";

impl Bundle {
    /// The cache key: the prompt version, the subject and every fact (FNV-1a, hex).
    pub fn hash(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |s: &str| {
            for b in s.bytes().chain([0u8]) {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        eat(PROMPT_VERSION);
        eat(&self.subject);
        for f in &self.facts {
            eat(&f.id);
            eat(&f.text);
        }
        format!("{h:016x}")
    }
}

/// The system and user prompt for one bundle.
pub fn prompt(b: &Bundle) -> (String, String) {
    let system =
        "You write one short paragraph of plain English documentation for a data newcomer. \
        Use only the numbered facts you are given. End every sentence with the ids of the facts it \
        uses, in square brackets, like [F1] or [F2, F3]. Write names, codes and numbers exactly as \
        the facts write them. Do not add anything the facts do not say. Three to five sentences."
            .to_string();
    let mut user = format!("Subject: {}\n\nFacts:\n", b.subject);
    for f in &b.facts {
        user.push_str(&format!("{}: {}\n", f.id, f.text));
    }
    (system, user)
}

/// What the check kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// The text to show: the kept sentences without their citations, or the fallback.
    pub text: String,
    /// At least one sentence of the model's survived.
    pub narrated: bool,
    /// The fact sources the kept sentences cite.
    pub cites: Vec<String>,
    /// (sentence, why it was removed).
    pub rejected: Vec<(String, String)>,
}

/// Sentences, split after `.`, `!` or `?` followed by a space (or the end).
fn sentences(text: &str) -> Vec<String> {
    // A blank line ends a sentence whatever its last character: a model's lead-in line
    // ("Here is the documentation:") is a sentence of its own, not the start of the next one.
    paragraphs(text).flat_map(|p| sentences_in(&p)).collect()
}

/// `text` split at blank lines, each paragraph's lines joined by a space.
fn paragraphs(text: &str) -> impl Iterator<Item = String> {
    let mut parts: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.lines() {
        if line.trim().is_empty() {
            parts.push(Vec::new());
        } else if let Some(last) = parts.last_mut() {
            last.push(line.trim());
        }
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.join(" "))
}

fn sentences_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        cur.push(c);
        i += 1;
        let end = matches!(c, '.' | '!' | '?') && chars.get(i).is_none_or(|n| n.is_whitespace());
        if !end {
            continue;
        }
        // A citation after the full stop belongs to the sentence: `… done [F1].` is the asked
        // form, but models also write `… done. [F1]` (Sonnet 5.5 did, 2026-12-14).
        while let Some(len) = trailing_citation(&chars[i..]) {
            cur.extend(&chars[i..i + len]);
            i += len;
        }
        out.push(cur.trim().to_string());
        cur.clear();
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// The length of whitespace plus one `[F1]` / `[F1, F2]` group at the start of `rest`, if that is
/// what it starts with.
fn trailing_citation(rest: &[char]) -> Option<usize> {
    let ws = rest.iter().take_while(|c| c.is_whitespace()).count();
    if rest.get(ws) != Some(&'[') {
        return None;
    }
    let close = rest[ws..].iter().position(|c| *c == ']')?;
    let inside: String = rest[ws + 1..ws + close].iter().collect();
    let ids: Vec<&str> = inside
        .split([',', ' '])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    let all_facts = !ids.is_empty()
        && ids.iter().all(|x| {
            x.len() > 1 && x.starts_with('F') && x[1..].chars().all(|c| char::is_ascii_digit(&c))
        });
    all_facts.then_some(ws + close + 1)
}

/// The ids a sentence cites, and the sentence without its citations.
fn citations(s: &str) -> (Vec<String>, String) {
    let mut ids = Vec::new();
    let mut plain = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let Some(j) = rest[i..].find(']') else {
            break;
        };
        let inside = &rest[i + 1..i + j];
        let cited: Vec<String> = inside
            .split([',', ' '])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect();
        if !cited.is_empty()
            && cited
                .iter()
                .all(|x| x.starts_with('F') && x[1..].chars().all(|c| char::is_ascii_digit(&c)))
        {
            ids.extend(cited);
            plain.push_str(rest[..i].trim_end());
        } else {
            plain.push_str(&rest[..i + j + 1]);
        }
        rest = &rest[i + j + 1..];
    }
    plain.push_str(rest);
    let plain = plain.replace(" .", ".").replace(" ,", ",");
    (ids, plain.trim().to_string())
}

/// The tokens of a sentence that must come from its facts: backticked spans, upper-case codes and
/// identifiers, numbers.
fn checked_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('`') {
        let Some(j) = rest[i + 1..].find('`') else {
            break;
        };
        out.push(rest[i + 1..i + 1 + j].to_string());
        rest = &rest[i + 2 + j..];
    }
    for w in s.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-')) {
        let w = w.trim_matches(['.', '-']);
        if w.is_empty() {
            continue;
        }
        let code = w.len() >= 2
            && w.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && w.chars().any(|c| char::is_ascii_uppercase(&c));
        let number = w.chars().any(|c| char::is_ascii_digit(&c))
            && w.chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == ',');
        if code || number || w.contains('_') {
            out.push(w.to_string());
        }
    }
    out
}

/// RFC 0298 §4.4: keep the supported sentences of a model's answer.
pub fn check(answer: &str, b: &Bundle) -> Verdict {
    let mut kept = Vec::new();
    let mut cites = Vec::new();
    let mut rejected = Vec::new();
    // Whether the sentence before the current one was kept: a connective ("Additionally, …")
    // that would point back to a removed sentence, or to nothing, is dropped.
    let mut prev_kept = false;
    for s in sentences(answer) {
        let after_a_gap = !prev_kept;
        prev_kept = false;
        let (ids, plain) = citations(&s);
        if ids.is_empty() {
            rejected.push((s, "cites no fact".into()));
            continue;
        }
        let facts: Vec<&Fact> = ids
            .iter()
            .filter_map(|id| b.facts.iter().find(|f| &f.id == id))
            .collect();
        if facts.len() != ids.len() {
            rejected.push((s, "cites a fact the page does not have".into()));
            continue;
        }
        let known = facts
            .iter()
            .map(|f| f.text.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(t) = checked_tokens(&plain)
            .into_iter()
            .find(|t| !known.contains(&t.to_lowercase()))
        {
            rejected.push((s, format!("`{t}` is in no fact it cites")));
            continue;
        }
        cites.extend(facts.iter().map(|f| f.source.clone()));
        kept.push(if after_a_gap {
            without_connective(&plain)
        } else {
            plain
        });
        prev_kept = true;
    }
    cites.sort();
    cites.dedup();
    if kept.is_empty() {
        return Verdict {
            text: b.fallback.clone(),
            narrated: false,
            cites,
            rejected,
        };
    }
    Verdict {
        text: kept.join(" "),
        narrated: true,
        cites,
        rejected,
    }
}

/// Words that tie a sentence to the one before it, and say nothing of their own.
const CONNECTIVES: &[&str] = &[
    "additionally",
    "also",
    "furthermore",
    "moreover",
    "in addition",
    "besides",
];

/// `s` without a leading connective and its comma, its first letter upper-cased.
fn without_connective(s: &str) -> String {
    let Some(rest) = CONNECTIVES.iter().find_map(|c| {
        s.get(..c.len())
            .filter(|head| head.eq_ignore_ascii_case(c))
            .and_then(|_| s[c.len()..].strip_prefix(','))
            .map(str::trim_start)
    }) else {
        return s.to_string();
    };
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => s.to_string(),
    }
}

const OPEN: &str = "<!-- ekos:narrated key=\"";
const CLOSE: &str = "<!-- /ekos:narrated -->";

fn marker(b: &Bundle, status: &str, body: &str) -> String {
    format!(
        "{OPEN}{}\" facts=\"{}\" status=\"{status}\" -->\n{body}\n{CLOSE}",
        b.key,
        b.hash()
    )
}

/// A block as the template writes it (no model): its level-1 text in the block's markers, so a
/// later `--narrate` run, or a person, can replace it in place.
pub fn template_block(b: &Bundle) -> String {
    marker(b, "template", &b.fallback)
}

/// A block a model wrote and the check kept: marked drafted until a person reviews it.
pub fn drafted_block(b: &Bundle, v: &Verdict) -> String {
    if !v.narrated {
        return template_block(b);
    }
    marker(
        b,
        "drafted",
        &format!(
            "{}\n\n_Drafted by EKOS from the facts in this page's fact list; not reviewed yet. Set `status=\"reviewed\"` in the marker above to sign it off._",
            v.text
        ),
    )
}

/// Every block of a page: (start, end, key, facts hash, status).
fn blocks(text: &str) -> Vec<(usize, usize, String, String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(OPEN) {
        let start = from + i;
        let Some(e) = text[start..].find(CLOSE) else {
            break;
        };
        let end = start + e + CLOSE.len();
        let head = &text[start..text[start..].find("-->").map_or(end, |h| start + h)];
        let attr = |k: &str| {
            head.split(&format!("{k}=\""))
                .nth(1)
                .and_then(|r| r.split('"').next())
                .unwrap_or("")
                .to_string()
        };
        out.push((start, end, attr("key"), attr("facts"), attr("status")));
        from = end;
    }
    out
}

/// Replace each block of `new` by its new text (`key` → the whole block). Blocks with no new text
/// stay as they are.
pub fn replace_blocks(new: &str, with: &std::collections::BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(new.len());
    let mut last = 0;
    for (start, end, key, _, _) in blocks(new) {
        if let Some(t) = with.get(&key) {
            out.push_str(&new[last..start]);
            out.push_str(t);
            last = end;
        }
    }
    out.push_str(&new[last..]);
    out
}

/// §4.4: a block a person reviewed stays on regeneration while its facts are unchanged; when they
/// changed, it stays with a note saying so.
pub fn keep_reviewed(new: &str, old: &str) -> String {
    let reviewed: std::collections::BTreeMap<String, (String, String)> = blocks(old)
        .into_iter()
        .filter(|(_, _, _, _, status)| status == "reviewed" || status == "stale")
        .map(|(s, e, key, hash, _)| (key, (hash, old[s..e].to_string())))
        .collect();
    if reviewed.is_empty() {
        return new.to_string();
    }
    let mut with = std::collections::BTreeMap::new();
    for (_, _, key, hash, _) in blocks(new) {
        let Some((old_hash, block)) = reviewed.get(&key) else {
            continue;
        };
        if *old_hash == hash {
            with.insert(key, block.clone());
        } else {
            let body = block
                .split_once("-->\n")
                .map_or("", |x| x.1)
                .trim_end_matches(CLOSE)
                .trim_end();
            let note =
                "_The facts changed since this was reviewed: check it against the fact list._";
            let body = body.replace(&format!("\n\n{note}"), "");
            with.insert(
                key.clone(),
                format!(
                    "{OPEN}{key}\" facts=\"{hash}\" status=\"stale\" -->\n{body}\n\n{note}\n{CLOSE}"
                ),
            );
        }
    }
    replace_blocks(new, &with)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Bundle {
        Bundle {
            key: "guide/entities/c_order.md#what-it-is".into(),
            subject: "Order (C_ORDER)".into(),
            facts: vec![
                Fact {
                    id: "F1".into(),
                    source: "table:1".into(),
                    text: "Table C_ORDER, business name Order; one row is one order.".into(),
                },
                Fact {
                    id: "F2".into(),
                    source: "column:C_ORDER.DOCSTATUS".into(),
                    text: "Column DOCSTATUS (Document Status): CO = Completed, DR = Drafted."
                        .into(),
                },
            ],
            fallback: "One row is one order.".into(),
        }
    }

    #[test]
    fn only_supported_sentences_survive() {
        let answer = "An order is a customer's request for goods. Each row of C_ORDER is one order [F1]. \
            A completed order has DOCSTATUS VO [F2]. A drafted order has DOCSTATUS DR [F2]. \
            It links to invoices [F9].";
        let v = check(answer, &bundle());
        assert!(v.narrated);
        assert_eq!(
            v.text,
            "Each row of C_ORDER is one order. A drafted order has DOCSTATUS DR."
        );
        let why: Vec<&str> = v.rejected.iter().map(|(_, w)| w.as_str()).collect();
        assert_eq!(
            why,
            vec![
                "cites no fact",
                "`VO` is in no fact it cites",
                "cites a fact the page does not have"
            ]
        );
        assert_eq!(v.cites, vec!["column:C_ORDER.DOCSTATUS", "table:1"]);
    }

    /// Sonnet 5.5 put the citation after the full stop (`… table. [F1] Each row …`): the
    /// citation is the first sentence's, not the next one's.
    #[test]
    fn a_citation_after_the_full_stop_belongs_to_its_sentence() {
        let answer = "Each row of C_ORDER is one order. [F1] A drafted order has DOCSTATUS DR. [F2] \
            It links to invoices.";
        let v = check(answer, &bundle());
        assert_eq!(
            v.text,
            "Each row of C_ORDER is one order. A drafted order has DOCSTATUS DR."
        );
        let why: Vec<&str> = v.rejected.iter().map(|(_, w)| w.as_str()).collect();
        assert_eq!(why, vec!["cites no fact"], "{:?}", v.rejected);
    }

    /// llama3 opened with a lead-in line ending in a colon, then a blank line: the lead-in is a
    /// sentence of its own and cites nothing, so it goes (it used to ride on the next one).
    #[test]
    fn a_lead_in_line_is_its_own_sentence() {
        let answer =
            "Here is the plain English documentation:\n\nEach row of C_ORDER is one order [F1].";
        let v = check(answer, &bundle());
        assert_eq!(v.text, "Each row of C_ORDER is one order.");
        assert_eq!(v.rejected.len(), 1, "{:?}", v.rejected);
        assert!(v.rejected[0].0.starts_with("Here is"));
    }

    /// When the sentence before it was removed, a kept sentence does not open with a word that
    /// points back to it: "Additionally, every film …" became the whole paragraph once.
    #[test]
    fn a_connective_left_without_its_sentence_goes() {
        let answer = "The Order table holds orders. Additionally, each row of C_ORDER is one order [F1]. \
            Also, a drafted order has DOCSTATUS DR [F2].";
        let v = check(answer, &bundle());
        assert_eq!(
            v.text,
            "Each row of C_ORDER is one order. Also, a drafted order has DOCSTATUS DR."
        );
    }

    #[test]
    fn nothing_supported_falls_back_to_the_level_one_text() {
        let v = check("Orders are great. They have 42 lines [F1].", &bundle());
        assert!(!v.narrated);
        assert_eq!(v.text, "One row is one order.");
        assert_eq!(v.rejected.len(), 2);
    }

    #[test]
    fn a_reviewed_block_is_kept_until_its_facts_change() {
        let b = bundle();
        let new = format!("# T\n\n{}\n", template_block(&b));
        let reviewed = new
            .replace("status=\"template\"", "status=\"reviewed\"")
            .replace(
                "One row is one order.",
                "Orders, as the sales desk knows them.",
            );
        assert_eq!(
            keep_reviewed(&new, &reviewed),
            reviewed,
            "same facts: the person's text stays"
        );
        let mut changed = bundle();
        changed.facts[1].text.push_str(" VO = Voided.");
        let newer = format!("# T\n\n{}\n", template_block(&changed));
        let kept = keep_reviewed(&newer, &reviewed);
        assert!(
            kept.contains("Orders, as the sales desk knows them."),
            "{kept}"
        );
        assert!(kept.contains("status=\"stale\""));
        assert!(kept.contains("The facts changed since this was reviewed"));
        assert!(kept.contains(&changed.hash()));
        assert_eq!(keep_reviewed(&newer, &kept), kept, "stable once stale");
        let v = check("Each row of C_ORDER is one order [F1].", &b);
        assert!(drafted_block(&b, &v).contains("status=\"drafted\""));
    }

    #[test]
    fn the_hash_changes_with_the_facts_only() {
        let a = bundle();
        let mut b = bundle();
        b.fallback = "other".into();
        assert_eq!(a.hash(), b.hash());
        b.facts[1].text.push_str(" VO = Voided.");
        assert_ne!(a.hash(), b.hash());
        let (system, user) = prompt(&a);
        assert!(system.contains("[F1]"));
        assert!(user.contains("F2: Column DOCSTATUS"));
    }
}
