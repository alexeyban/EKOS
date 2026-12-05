//! RFC 0276: query shapes from a dialect reference (entries of topic `pattern`), picked for one
//! question by the words it uses. Pure: no model, no database.
//!
//! The shapes are general (ties, the strictly second highest, a share over a whole cohort, a
//! percentage, a key absent from another period, numbered columns as rows). They are offered, not
//! imposed: a prompt shows them after the question as "may apply".

use ekos_sql_dialect_sdk::{DialectReference, RefEntry};

/// Most shapes offered for one question.
pub const MAX_PATTERNS: usize = 4;

/// Words that suggest each shape, by the entry id's last part (`sqlite.pattern.ties` → `ties`).
const TRIGGERS: &[(&str, &[&str])] = &[
    (
        "ties",
        &[
            "tie",
            "ties",
            "tied",
            "list every",
            "list all of them",
            "all of them",
        ],
    ),
    (
        "second",
        &[
            "second-highest",
            "second highest",
            "second-largest",
            "second largest",
            "second-best",
            "runner-up",
            "2nd",
        ],
    ),
    (
        "cohort",
        &[
            "counts as zero",
            "count as zero",
            "as zero",
            "including those",
            "including molecules",
            "not just the",
            "entire",
            "with no ",
            "without any",
            "per hero",
            "per race",
            "per customer",
            "per player",
        ],
    ),
    (
        "ratio",
        &[
            "percentage",
            "percent",
            "proportion",
            "ratio",
            "share of",
            "rate",
        ],
    ),
    (
        "absent",
        &[
            "not hosted",
            "never ",
            "were not",
            "was not",
            "did not",
            "not on the",
            "absent",
        ],
    ),
];

/// The shapes that may apply to `question`, at most [`MAX_PATTERNS`]. `repeated` holds the
/// name words of numbered column groups in the database (`home_player_1` gives `home`, `player`):
/// the unpivot shape is offered when the question uses one of them.
pub fn select(
    question: &str,
    reference: &DialectReference,
    repeated: &[String],
) -> Vec<&'static RefEntry> {
    let q = format!(" {} ", question.to_lowercase());
    let wanted = |suffix: &str| -> bool {
        if suffix == "unpivot" {
            return repeated
                .iter()
                .any(|w| w.len() >= 4 && q.contains(&w.to_lowercase()));
        }
        TRIGGERS
            .iter()
            .find(|(s, _)| *s == suffix)
            .is_some_and(|(_, words)| words.iter().any(|w| contains_word(&q, w)))
    };
    reference
        .on_topic("pattern")
        .filter(|e| wanted(e.id.rsplit('.').next().unwrap_or("")))
        .take(MAX_PATTERNS)
        .collect()
}

/// `needle` in `haystack` starting at a word boundary (so "rate" does not match "separate").
fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack.match_indices(needle).any(|(i, _)| {
        haystack[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
            && {
                let end = i + needle.len();
                needle.ends_with(' ')
                    || haystack[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric())
            }
    })
}

/// The words of numbered column names: `home_player_1` → `home`, `player`.
pub fn group_words(first_column: &str) -> Vec<String> {
    first_column
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .split(|c: char| c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The block a prompt shows after the question; empty when nothing applies.
pub fn render(entries: &[&RefEntry], reference: &DialectReference) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "\nQuery shapes that may apply ({} {} reference; use one only if the question needs it):\n",
        reference.engine, reference.version
    );
    for e in entries {
        out.push_str(&format!("- {}: {}\n", e.meaning, e.write));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn entry(id: &'static str) -> RefEntry {
        RefEntry {
            id,
            topic: "pattern",
            write: "w",
            meaning: "m",
            instead_of: &[],
            example: "SELECT 1",
            url: "https://www.sqlite.org/lang_select.html",
        }
    }

    const R: DialectReference = DialectReference {
        engine: "SQLite",
        version: "3.54",
        functions: "",
        entries: &[
            entry("sqlite.pattern.ties"),
            entry("sqlite.pattern.second"),
            entry("sqlite.pattern.cohort"),
            entry("sqlite.pattern.ratio"),
            entry("sqlite.pattern.absent"),
            entry("sqlite.pattern.unpivot"),
        ],
    };

    fn ids(question: &str, repeated: &[String]) -> Vec<&'static str> {
        select(question, &R, repeated)
            .iter()
            .map(|e| e.id.rsplit('.').next().unwrap())
            .collect()
    }

    #[test]
    fn words_in_the_question_pick_the_shapes() {
        assert_eq!(
            ids(
                "Which school had the second-highest score? If several tie, list them all.",
                &[]
            ),
            vec!["ties", "second"]
        );
        assert_eq!(
            ids("What percentage of cards are rare?", &[]),
            vec!["ratio"]
        );
        assert_eq!(
            ids(
                "Among the 2017 races that were not hosted in 2000, the average per race",
                &[]
            ),
            vec!["cohort", "absent"]
        );
    }

    #[test]
    fn nothing_is_offered_for_a_plain_question_or_inside_other_words() {
        assert!(ids("List the names of schools in Fresno.", &[]).is_empty());
        // "rate" inside "separate", "tie" inside "properties".
        assert!(ids("Treat the clubs as separate; show the properties.", &[]).is_empty());
    }

    #[test]
    fn numbered_columns_are_offered_when_the_question_names_them() {
        let words = group_words("home_player_1");
        assert_eq!(words, vec!["home", "player"]);
        assert_eq!(
            ids("How many matches did each player play?", &words),
            vec!["unpivot"]
        );
        assert!(ids("How many matches were played?", &words).is_empty());
    }

    #[test]
    fn at_most_four_are_offered_and_the_block_names_the_reference() {
        let q = "If they tie, list every one; second-highest percentage of races not hosted, counting the entire cohort";
        assert_eq!(select(q, &R, &[]).len(), MAX_PATTERNS);
        let text = render(&select("What percentage?", &R, &[]), &R);
        assert!(
            text.contains("SQLite 3.54 reference") && text.contains("- m: w"),
            "{text}"
        );
        assert_eq!(render(&[], &R), "");
    }
}
