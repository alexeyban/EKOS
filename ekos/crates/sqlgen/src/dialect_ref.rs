//! RFC 0275: the dialect reference where an answer is being repaired — an engine's error naming
//! a function it lacks (or a keyword form it does not read) is answered with the sourced entry
//! that replaces it. Pure: no database, no model.

use ekos_sql_dialect_sdk::{DialectReference, RefEntry};

/// The function or keyword an engine's error says it does not have, lower case: SQLite's
/// `no such function: YEAR`, PostgreSQL's `function year(date) does not exist`, MySQL's
/// `FUNCTION db.year does not exist`, or `keyword:interval` / `extract` for a syntax error at
/// those words.
pub fn missing_name(error: &str) -> Option<String> {
    let lower = error.to_lowercase();
    if let Some(rest) = after(&lower, "no such function: ") {
        return Some(word(rest));
    }
    if let Some(rest) = after(&lower, "function ")
        && lower.contains("does not exist")
    {
        let name = word(rest);
        return Some(name.rsplit('.').next().unwrap_or(&name).to_string());
    }
    for (needle, name) in [
        ("near \"interval\"", "keyword:interval"),
        ("near \"extract\"", "extract"),
    ] {
        if lower.contains(needle) {
            return Some(name.to_string());
        }
    }
    None
}

/// The entry that answers `error`, if the reference has one.
pub fn entry_for_error(error: &str, r: &DialectReference) -> Option<&'static RefEntry> {
    let name = missing_name(error)?;
    if !name.starts_with("keyword:") && name != "extract" && r.has_function(&name) {
        return None;
    }
    r.replacement(&name)
}

/// The text added to a repair message: what to write instead, with the source.
pub fn repair_hint(error: &str, r: &DialectReference) -> Option<String> {
    let e = entry_for_error(error, r)?;
    Some(format!(
        "{} {} reference: write {} — {} ({})",
        r.engine, r.version, e.write, e.meaning, e.url
    ))
}

fn after<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    text.find(needle).map(|i| &text[i + needle.len()..])
}

fn word(text: &str) -> String {
    text.trim_start_matches(['"', '`', '\''])
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: DialectReference = DialectReference {
        engine: "SQLite",
        version: "3.54",
        functions: "strftime\njulianday\n",
        entries: &[
            RefEntry {
                id: "sqlite.date.part",
                topic: "date",
                write: "strftime('%Y', col)",
                meaning: "a part of a date",
                instead_of: &["year", "extract"],
                example: "SELECT 1",
                url: "https://www.sqlite.org/lang_datefunc.html",
            },
            RefEntry {
                id: "sqlite.date.add",
                topic: "date",
                write: "date(col, '+1 month')",
                meaning: "date arithmetic",
                instead_of: &["keyword:interval"],
                example: "SELECT 1",
                url: "https://www.sqlite.org/lang_datefunc.html",
            },
        ],
    };

    #[test]
    fn engine_errors_name_the_missing_function() {
        assert_eq!(
            missing_name("no such function: YEAR").as_deref(),
            Some("year")
        );
        assert_eq!(
            missing_name("ERROR: function year(date) does not exist").as_deref(),
            Some("year")
        );
        assert_eq!(
            missing_name("FUNCTION shop.year does not exist").as_deref(),
            Some("year")
        );
        assert_eq!(
            missing_name("near \"INTERVAL\": syntax error").as_deref(),
            Some("keyword:interval")
        );
        assert_eq!(missing_name("no such column: x"), None);
    }

    #[test]
    fn a_hint_cites_the_entry_and_only_for_a_missing_function() {
        let h = repair_hint("no such function: YEAR", &R).unwrap();
        assert!(
            h.contains("strftime('%Y', col)") && h.contains("sqlite.org"),
            "{h}"
        );
        assert!(repair_hint("near \"INTERVAL\": syntax error", &R).is_some());
        // A function the engine has is never "replaced".
        assert!(repair_hint("no such function: strftime", &R).is_none());
        assert!(repair_hint("no such table: t", &R).is_none());
    }
}
