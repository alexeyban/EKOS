//! RFC 0275: a dialect's reference — which functions the engine has, and, for the forms a writer
//! most often borrows from another engine, what to write instead.
//!
//! The function list is read from the engine itself (SQLite's `pragma_function_list`,
//! PostgreSQL's `pg_proc`) and checked in, so it is exact for the version it names. Entries are
//! written in our own words and cite the engine's official documentation by URL; no documentation
//! text is copied.

/// One sourced rule: write `write`, never the forms in `instead_of`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefEntry {
    /// Stable id, e.g. `sqlite.date.year`.
    pub id: &'static str,
    /// `date`, `string`, `cast`, `division`, `aggregate`, `window`, `json`, `null`, `update`, …
    pub topic: &'static str,
    /// The form to write, e.g. `strftime('%Y', col)`.
    pub write: &'static str,
    /// What it does, in one line.
    pub meaning: &'static str,
    /// Lower-case function names (or `keyword:<word>` for a non-function form) this entry
    /// replaces. A function named here that the engine lacks is answered with this entry.
    pub instead_of: &'static [&'static str],
    /// A query that runs on an empty database and shows the form, e.g.
    /// `SELECT strftime('%Y', '2024-05-01')`. Tests run every example on the engine.
    pub example: &'static str,
    /// The official documentation page.
    pub url: &'static str,
}

/// A dialect's reference for one engine version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialectReference {
    /// Display name, e.g. `SQLite`.
    pub engine: &'static str,
    /// The version the function list was read from, e.g. `3.46`.
    pub version: &'static str,
    /// Lower-case function names, one per line (`#` lines are comments).
    pub functions: &'static str,
    pub entries: &'static [RefEntry],
}

impl DialectReference {
    /// The engine has a function of this name (case-insensitive, schema qualifier ignored).
    pub fn has_function(&self, name: &str) -> bool {
        let name = unqualified(name);
        self.functions
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .any(|l| l.eq_ignore_ascii_case(name))
    }

    /// The entry that replaces `name` (a function name, or `keyword:<word>`), if any.
    pub fn replacement(&self, name: &str) -> Option<&'static RefEntry> {
        let name = unqualified(name).to_ascii_lowercase();
        self.entries
            .iter()
            .find(|e| e.instead_of.iter().any(|w| *w == name))
    }

    /// The entry with this id.
    pub fn entry(&self, id: &str) -> Option<&'static RefEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Entries on a topic, in order.
    pub fn on_topic<'a>(&'a self, topic: &'a str) -> impl Iterator<Item = &'static RefEntry> + 'a {
        self.entries.iter().filter(move |e| e.topic == topic)
    }
}

impl RefEntry {
    /// One line for a prompt or a finding: `write — meaning (url)`.
    pub fn line(&self) -> String {
        format!("{} — {} ({})", self.write, self.meaning, self.url)
    }
}

fn unqualified(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name).trim_matches('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: DialectReference = DialectReference {
        engine: "Test",
        version: "1",
        functions: "# comment\nabs\nstrftime\n",
        entries: &[RefEntry {
            id: "t.date.year",
            topic: "date",
            write: "strftime('%Y', col)",
            meaning: "the year as text",
            instead_of: &["year", "extract"],
            example: "SELECT strftime('%Y', '2024-05-01')",
            url: "https://example.org/date",
        }],
    };

    #[test]
    fn functions_are_matched_without_case_or_schema() {
        assert!(R.has_function("ABS"));
        assert!(R.has_function("main.strftime"));
        assert!(!R.has_function("year"));
        assert!(!R.has_function("comment"));
    }

    #[test]
    fn a_borrowed_form_finds_its_entry() {
        assert_eq!(R.replacement("YEAR").map(|e| e.id), Some("t.date.year"));
        assert!(R.replacement("month").is_none());
        assert_eq!(R.on_topic("date").count(), 1);
        assert!(
            R.entry("t.date.year")
                .unwrap()
                .line()
                .contains("example.org")
        );
    }
}
