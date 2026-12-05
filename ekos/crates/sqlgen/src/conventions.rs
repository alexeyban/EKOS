//! RFC 0276: the conventions a database's data follows, which a schema does not state. A value
//! that means "missing" (`'-'`, a text of spaces), numbers or times stored as text, a table that
//! mixes rows of two levels, the same attribute in two tables, and numbered columns holding one
//! kind of value.
//!
//! Pure: callers read the counts and samples (the bench at `prepare`, `ekos profile run` on a live
//! database). This module decides what they mean and how they read in a prompt. Only counts, a
//! format class and short code literals are kept, never ordinary values.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Share of a table's rows a placeholder must hold.
pub const PLACEHOLDER_SHARE: f64 = 0.01;
/// A column with fewer distinct values is a code column: its `'-'` is a code, not a gap.
pub const PLACEHOLDER_MIN_DISTINCT: u64 = 20;
/// Share of a column's distinct values one text format must cover.
pub const FORMAT_SHARE: f64 = 0.75;
/// Share of the smaller value set that must be in the larger for two columns to be twins.
pub const TWIN_SHARE: f64 = 0.8;
/// Fewest distinct values a twin, and a column reporting rows per value, must have.
pub const TWIN_MIN_VALUES: usize = 3;
pub const ROWS_PER_VALUE_MIN_DISTINCT: u64 = 20;
/// Most distinct values a grain column may have.
pub const GRAIN_MAX_VALUES: usize = 4;
/// Share of another kind's rows a column must fill for "never filled" to mark a different kind.
pub const GRAIN_FILLED_SHARE: f64 = 0.9;
/// Most exceptions, placeholders, twins or absent columns shown for one column.
const MAX_SHOWN: usize = 3;

/// What a column's data says beyond its counts. Empty for most columns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Conventions {
    /// Non-empty text values made only of spaces.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blank_spaces: u64,
    /// Values that stand for "missing", with their row counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placeholders: Vec<(String, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<TextFormat>,
    /// The column's values split the table's rows into kinds that fill different columns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grain: Vec<GrainPart>,
    /// `(table, column)` of columns in other tables holding the same values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub twins: Vec<(String, String)>,
    /// Rows per distinct value, in tenths (`31` = 3.1), when a value repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows_per_value_tenths: Option<u32>,
}

/// Text values that follow one format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextFormat {
    pub kind: FormatKind,
    /// Values that do not follow it (at most three are kept).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FormatKind {
    Integer,
    Decimal,
    Year,
    YearMonth,
    Time,
}

/// One value of a grain column: the value, its rows, and each other column's filled rows.
pub type ValueCounts = (String, u64, Vec<(String, u64)>);

/// One kind of row: the grain column's value, its rows, and the columns it never fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrainPart {
    pub value: String,
    pub rows: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub never_filled: Vec<String>,
}

/// Numbered columns holding one kind of value (`home_player_1` … `home_player_11`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatedGroup {
    pub first: String,
    pub last: String,
    pub count: usize,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Conventions {
    pub fn is_empty(&self) -> bool {
        self == &Conventions::default()
    }

    /// The notes a prompt shows, one per fact. `quote` quotes an identifier for the engine, and
    /// `integer` names its integer cast type ([`INTEGER_CAST`]; MySQL refuses `CAST(x AS INTEGER)`
    /// and needs [`MYSQL_INTEGER_CAST`]).
    pub fn notes(&self, quote: &dyn Fn(&str) -> String, integer: &str) -> Vec<String> {
        let mut out = Vec::new();
        if self.blank_spaces > 0 {
            out.push(format!(
                "{} values of only spaces (a blank test needs TRIM(x) = '')",
                self.blank_spaces
            ));
        }
        if !self.placeholders.is_empty() {
            let shown: Vec<String> = self
                .placeholders
                .iter()
                .map(|(v, n)| format!("{} on {n} rows", literal(v)))
                .collect();
            out.push(format!("{} mean missing", shown.join(", ")));
        }
        if let Some(f) = &self.format {
            out.push(f.note(integer));
        }
        if !self.grain.is_empty() {
            out.push(grain_note(&self.grain));
        }
        if !self.twins.is_empty() {
            let shown: Vec<String> = self
                .twins
                .iter()
                .map(|(t, c)| format!("{}.{}", quote(t), quote(c)))
                .collect();
            out.push(format!("same values as {}", shown.join(", ")));
        }
        if let Some(t) = self.rows_per_value_tenths {
            out.push(format!("≈ {}.{} rows per value", t / 10, t % 10));
        }
        out
    }
}

/// The integer cast type of SQLite, PostgreSQL, Oracle, ClickHouse, DuckDB and SQL Server.
pub const INTEGER_CAST: &str = "INTEGER";
/// MySQL's: `CAST(x AS INTEGER)` is a syntax error there (RFC 0277 §6).
pub const MYSQL_INTEGER_CAST: &str = "SIGNED";

impl TextFormat {
    fn note(&self, integer: &str) -> String {
        let also = if self.exceptions.is_empty() {
            String::new()
        } else {
            let ex: Vec<String> = self.exceptions.iter().map(|e| literal(e)).collect();
            format!(" (also {})", ex.join(", "))
        };
        match self.kind {
            FormatKind::Integer | FormatKind::Year => format!(
                "text holding whole numbers{also}: compare and order as numbers, CAST(x AS {integer})"
            ),
            FormatKind::Decimal => {
                format!("text holding numbers{also}: compare and order as numbers, CAST(x AS REAL)")
            }
            FormatKind::YearMonth => {
                format!("text months 'YYYYMM'{also}: a year is x BETWEEN 'YYYY01' AND 'YYYY12'")
            }
            FormatKind::Time => format!(
                "text times 'M:SS.mmm'{also}: text order is wrong when minutes differ in width; convert to seconds before comparing"
            ),
        }
    }
}

fn grain_note(parts: &[GrainPart]) -> String {
    let shown: Vec<String> = parts
        .iter()
        .map(|p| {
            if p.never_filled.is_empty() {
                format!("{} ({} rows)", literal(&p.value), p.rows)
            } else {
                format!(
                    "{} ({} rows) never fill {}",
                    literal(&p.value),
                    p.rows,
                    p.never_filled.join(", ")
                )
            }
        })
        .collect();
    format!(
        "rows of different kinds: {}; filter to the kind asked about",
        shown.join("; ")
    )
}

fn literal(v: &str) -> String {
    format!("'{}'", v.replace('\'', "''"))
}

/// A value that stands for "missing" when it is frequent in a column of many values: short and
/// without a letter or digit (`'-'`, `'?'`, `'--'`), or a word for nothing.
pub fn is_placeholder(v: &str) -> bool {
    let t = v.trim();
    if t.is_empty() {
        return false;
    }
    // A sign is a result (`'+'` positive), not a gap.
    if t.chars().count() <= 3 && !t.chars().any(|c| c.is_alphanumeric() || c == '+') {
        return true;
    }
    matches!(
        t.to_lowercase().as_str(),
        "n/a" | "na" | "none" | "null" | "unknown" | "nan"
    )
}

/// The placeholders among a column's most frequent values (`counts`: value, rows), given the
/// table's rows and the column's distinct count.
pub fn placeholders(counts: &[(String, u64)], rows: u64, distinct: u64) -> Vec<(String, u64)> {
    if distinct < PLACEHOLDER_MIN_DISTINCT || rows == 0 {
        return Vec::new();
    }
    let min = (PLACEHOLDER_SHARE * rows as f64).max(2.0);
    let mut out: Vec<(String, u64)> = counts
        .iter()
        .filter(|(v, n)| is_placeholder(v) && *n as f64 >= min)
        .cloned()
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.truncate(MAX_SHOWN);
    out
}

/// The most specific format of one value.
fn value_kind(v: &str) -> Option<FormatKind> {
    let t = v.trim();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c: char| c.is_ascii_digit());
    if digits(t) {
        let n: u32 = t.parse().unwrap_or(0);
        if t.len() == 4 && (1800..=2100).contains(&n) {
            return Some(FormatKind::Year);
        }
        if t.len() == 6 {
            let (y, m) = (t[..4].parse::<u32>().unwrap_or(0), &t[4..]);
            if (1800..=2100).contains(&y) && m.parse::<u32>().is_ok_and(|m| (1..=12).contains(&m)) {
                return Some(FormatKind::YearMonth);
            }
        }
        return Some(FormatKind::Integer);
    }
    let unsigned = t.strip_prefix('-').unwrap_or(t);
    if digits(unsigned) {
        return Some(FormatKind::Integer);
    }
    if let Some((a, b)) = unsigned.split_once('.')
        && digits(a)
        && digits(b)
    {
        return Some(FormatKind::Decimal);
    }
    if let Some((m, rest)) = t.split_once(':') {
        let secs = rest
            .split_once('.')
            .map_or(rest, |(s, frac)| if digits(frac) { s } else { "" });
        let secs = secs.rsplit(':').next().unwrap_or("");
        if digits(m) && secs.len() == 2 && digits(secs) {
            return Some(FormatKind::Time);
        }
    }
    None
}

/// Whether `kind` covers a value of `of` (a year is a whole number, a whole number a decimal).
fn covers(kind: FormatKind, of: FormatKind) -> bool {
    use FormatKind::*;
    match kind {
        Integer => matches!(of, Integer | Year | YearMonth),
        Decimal => matches!(of, Integer | Year | YearMonth | Decimal),
        _ => kind == of,
    }
}

/// The format a text column's distinct values follow, when [`FORMAT_SHARE`] of them do. A column
/// of codes with leading zeros (`'01100170109835'`) is an identifier, not a number, and has none;
/// so has a column the caller knows is unique, and one named as an identifier (`mcmId`).
pub fn classify_format(name: &str, values: &[String], unique: bool) -> Option<TextFormat> {
    let values: Vec<&str> = values
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect();
    if values.len() < TWIN_MIN_VALUES {
        return None;
    }
    let kinds: Vec<Option<FormatKind>> = values.iter().map(|v| value_kind(v)).collect();
    use FormatKind::*;
    let best = [Year, YearMonth, Time, Integer, Decimal]
        .into_iter()
        .find(|k| {
            let n = kinds
                .iter()
                .filter(|o| o.is_some_and(|o| covers(*k, o)))
                .count();
            n as f64 >= FORMAT_SHARE * values.len() as f64
        })?;
    let numeric = matches!(best, Integer | Decimal | Year | YearMonth);
    let leading_zero = values
        .iter()
        .any(|v| v.len() > 1 && v.starts_with('0') && !v.starts_with("0."));
    if numeric && (unique || leading_zero || is_key_name(name)) {
        return None;
    }
    let exceptions: Vec<String> = values
        .iter()
        .zip(&kinds)
        .filter(|(_, o)| !o.is_some_and(|o| covers(best, o)))
        .map(|(v, _)| v.to_string())
        .take(MAX_SHOWN)
        .collect();
    Some(TextFormat {
        kind: best,
        exceptions,
    })
}

/// RFC 0277: a text column's distinct non-blank values counted per format by the database, so a
/// live profile classifies a column without reading its values. Each count is of distinct trimmed
/// values matching that format's pattern; `integer` includes years and months, `decimal` includes
/// integers (as [`classify_format`] lets a wider format cover a narrower one).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCounts {
    pub values: u64,
    pub integer: u64,
    pub decimal: u64,
    pub year: u64,
    pub year_month: u64,
    pub time: u64,
    /// Values with a leading zero that is not `0.` — codes, not numbers.
    pub leading_zero: u64,
}

/// [`classify_format`] from counts: the same rule, with no exceptions listed (a live profile keeps
/// no values).
pub fn classify_format_counts(name: &str, c: &FormatCounts, unique: bool) -> Option<TextFormat> {
    if c.values < TWIN_MIN_VALUES as u64 {
        return None;
    }
    use FormatKind::*;
    let covered = |k: FormatKind| match k {
        Year => c.year,
        YearMonth => c.year_month,
        Time => c.time,
        Integer => c.integer,
        Decimal => c.decimal,
    };
    let best = [Year, YearMonth, Time, Integer, Decimal]
        .into_iter()
        .find(|k| covered(*k) as f64 >= FORMAT_SHARE * c.values as f64)?;
    let numeric = matches!(best, Integer | Decimal | Year | YearMonth);
    if numeric && (unique || c.leading_zero > 0 || is_key_name(name)) {
        return None;
    }
    Some(TextFormat {
        kind: best,
        exceptions: Vec::new(),
    })
}

/// The kinds a grain column's values make. `counts` holds, per value of the column, its rows and
/// each other column's count of filled rows. A grain exists when some column is never filled for
/// one value and filled on most rows of another.
pub fn grain(counts: &[ValueCounts]) -> Vec<GrainPart> {
    if counts.len() < 2
        || counts.len() > GRAIN_MAX_VALUES
        || counts.iter().all(|(v, _, _)| looks_like_date(v))
    {
        return Vec::new();
    }
    let filled_elsewhere = |col: &str, except: &str| {
        counts.iter().any(|(v, rows, cols)| {
            v != except
                && *rows > 0
                && cols
                    .iter()
                    .any(|(c, n)| c == col && *n as f64 >= GRAIN_FILLED_SHARE * *rows as f64)
        })
    };
    let parts: Vec<GrainPart> = counts
        .iter()
        .map(|(v, rows, cols)| GrainPart {
            value: v.clone(),
            rows: *rows,
            never_filled: cols
                .iter()
                .filter(|(c, n)| *n == 0 && filled_elsewhere(c, v))
                .map(|(c, _)| c.clone())
                .take(MAX_SHOWN)
                .collect(),
        })
        .collect();
    if parts.iter().all(|p| p.never_filled.is_empty()) {
        return Vec::new();
    }
    parts
}

/// A value starting with a four-digit year (`2010-02-22`, `1993`): a date or a year, never a
/// kind of row.
pub fn looks_like_date(v: &str) -> bool {
    let head: Vec<char> = v.trim().chars().take(4).collect();
    head.len() == 4 && head.iter().all(char::is_ascii_digit)
}

/// A name's letters and digits, lower case (`School Type` → `schooltype`).
fn normalized(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// A column named as an identifier or a code (`mcmId`, `setCode`): its values match another
/// table's because it refers to it — a join, not a second copy.
pub fn is_key_name(name: &str) -> bool {
    let n = normalized(name);
    n.ends_with("id") || n.ends_with("code")
}

/// Whether two columns may be reported as twins by name: different names (the same name in two
/// tables is visible already, and is usually a join), neither an identifier or code.
pub fn twin_names(a: &str, b: &str) -> bool {
    normalized(a) != normalized(b) && !is_key_name(a) && !is_key_name(b)
}

/// Two columns hold the same values: at least [`TWIN_SHARE`] of the smaller set is in the larger,
/// and each has at least [`TWIN_MIN_VALUES`].
pub fn is_twin(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if small.len() < TWIN_MIN_VALUES {
        return false;
    }
    // Dates and years match across any two tables of one period.
    let dates = small.iter().filter(|v| looks_like_date(v)).count();
    if dates * 2 > small.len() {
        return false;
    }
    let shared = small.iter().filter(|v| large.contains(*v)).count();
    shared as f64 >= TWIN_SHARE * small.len() as f64
}

/// Rows per value, in tenths, when a text column has [`ROWS_PER_VALUE_MIN_DISTINCT`] or more values
/// on 1.5 to 10 rows each: an entity named on several rows (a card on each of its printings).
pub fn rows_per_value(rows: u64, nulls: u64, distinct: u64) -> Option<u32> {
    if distinct < ROWS_PER_VALUE_MIN_DISTINCT {
        return None;
    }
    let filled = rows.saturating_sub(nulls);
    let tenths = (filled * 10 + distinct / 2) / distinct;
    // Above ten rows a value is a category (a county, a type), not a repeated entity.
    (15..=100).contains(&tenths).then_some(tenths as u32)
}

/// Groups of three or more columns named `<prefix><n>` (`home_player_1`, `A11` is not one: the
/// prefix must end in `_` or the numbers must run from 1) with one declared type. `columns`:
/// (name, type) in table order.
pub fn repeated_groups(columns: &[(String, String)]) -> Vec<RepeatedGroup> {
    // (prefix, type, numbered members)
    type Group = (String, String, Vec<(u32, String)>);
    let mut groups: Vec<Group> = Vec::new();
    for (name, ty) in columns {
        let digits_at = name
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_digit())
            .last()
            .map(|(i, _)| i);
        let Some(i) = digits_at.filter(|i| *i > 0) else {
            continue;
        };
        let (prefix, n) = (&name[..i], name[i..].parse::<u32>().unwrap_or(0));
        match groups
            .iter_mut()
            .find(|(p, t, _)| p == prefix && t.eq_ignore_ascii_case(ty))
        {
            Some(g) => g.2.push((n, name.clone())),
            None => groups.push((prefix.to_string(), ty.clone(), vec![(n, name.clone())])),
        }
    }
    groups
        .into_iter()
        .filter_map(|(prefix, _, mut members)| {
            members.sort();
            let numbered_from_one = members.first().is_some_and(|m| m.0 == 1);
            (members.len() >= 3 && (prefix.ends_with('_') || numbered_from_one)).then(|| {
                RepeatedGroup {
                    first: members[0].1.clone(),
                    last: members[members.len() - 1].1.clone(),
                    count: members.len(),
                }
            })
        })
        .collect()
}

impl RepeatedGroup {
    pub fn note(&self, quote: &dyn Fn(&str) -> String) -> String {
        format!(
            "{} … {}: one kind of value in {} columns; to use them as rows, UNION ALL one SELECT per column",
            quote(&self.first),
            quote(&self.last),
            self.count
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_dash_is_missing_only_in_a_column_of_many_values() {
        let counts = vec![("-".to_string(), 125), ("Bruce Wayne".to_string(), 1)];
        assert_eq!(placeholders(&counts, 750, 483), vec![("-".into(), 125)]);
        // A code column: '-' is a code (outpatient, single bond), not a gap.
        assert!(placeholders(&counts, 750, 3).is_empty());
        // Too rare to matter.
        assert!(placeholders(&[("-".into(), 2)], 750, 483).is_empty());
        assert!(is_placeholder("N/A") && is_placeholder("?") && !is_placeholder("-1"));
        assert!(!is_placeholder("a-b") && !is_placeholder("") && !is_placeholder("+"));
    }

    #[test]
    fn text_formats_are_recognised_with_their_exceptions() {
        let lap = classify_format(
            "c",
            &s(&["1:35.347", "1:36.000", "2:01.5", "10:02.1"]),
            false,
        );
        assert_eq!(lap.unwrap().kind, FormatKind::Time);
        let frame =
            classify_format("c", &s(&["1993", "1997", "2003", "2015", "future"]), false).unwrap();
        assert_eq!(frame.kind, FormatKind::Year);
        assert_eq!(frame.exceptions, vec!["future".to_string()]);
        let grade =
            classify_format("c", &s(&["K", "1", "2", "3", "4", "5", "8", "12"]), false).unwrap();
        assert_eq!(grade.kind, FormatKind::Integer);
        assert_eq!(grade.exceptions, vec!["K".to_string()]);
        let months = classify_format("c", &s(&["201201", "201202", "201312"]), false).unwrap();
        assert_eq!(months.kind, FormatKind::YearMonth);
        let dec = classify_format("c", &s(&["0.5", "1.25", "3"]), false).unwrap();
        assert_eq!(dec.kind, FormatKind::Decimal);
    }

    #[test]
    fn the_integer_cast_is_the_engines_own() {
        let c = Conventions {
            format: Some(TextFormat {
                kind: FormatKind::Integer,
                exceptions: vec![],
            }),
            ..Default::default()
        };
        let q = |x: &str| x.to_string();
        assert!(c.notes(&q, INTEGER_CAST)[0].ends_with("CAST(x AS INTEGER)"));
        // MySQL refuses `CAST(x AS INTEGER)`.
        assert!(c.notes(&q, MYSQL_INTEGER_CAST)[0].ends_with("CAST(x AS SIGNED)"));
    }

    #[test]
    fn identifiers_dates_and_words_have_no_format() {
        // Codes with leading zeros are identifiers.
        assert!(
            classify_format("c", &s(&["01100170109835", "01316170131763", "11"]), false).is_none()
        );
        // A unique numeric text column is a key.
        assert!(classify_format("c", &s(&["5", "6", "7"]), true).is_none());
        assert!(
            classify_format("c", &s(&["2024-05-01", "2024-05-02", "2024-06-01"]), false).is_none()
        );
        assert!(classify_format("c", &s(&["alpha", "beta", "1"]), false).is_none());
        assert!(classify_format("c", &s(&["1", "2"]), false).is_none());
        assert!(classify_format("mcmId", &s(&["5", "6", "7"]), false).is_none());
    }

    #[test]
    fn a_grain_column_names_what_each_kind_never_fills() {
        let counts = vec![
            (
                "D".to_string(),
                520,
                vec![("sname".into(), 0), ("dname".into(), 520)],
            ),
            (
                "S".to_string(),
                1749,
                vec![("sname".into(), 1749), ("dname".into(), 1749)],
            ),
        ];
        let g = grain(&counts);
        assert_eq!(g[0].never_filled, vec!["sname".to_string()]);
        assert!(g[1].never_filled.is_empty());
        let note = Conventions {
            grain: g,
            ..Default::default()
        }
        .notes(&|x: &str| x.to_string(), INTEGER_CAST)
        .join("");
        assert!(note.contains("'D' (520 rows) never fill sname"), "{note}");
        // No column differs: no grain.
        let even = vec![
            ("M".to_string(), 10, vec![("a".into(), 10)]),
            ("F".to_string(), 10, vec![("a".into(), 9)]),
        ];
        assert!(grain(&even).is_empty());
        // Dates are periods, not kinds; a column filled on only half the other rows says nothing.
        let dated = vec![
            ("2010-02-22".to_string(), 5, vec![("a".into(), 0)]),
            ("2011-02-22".to_string(), 5, vec![("a".into(), 5)]),
        ];
        assert!(grain(&dated).is_empty());
        // Text that is not ASCII is read by characters, never cut inside one.
        assert!(!looks_like_date("Bogotá") && !looks_like_date("éé") && looks_like_date("1993"));
        let half = vec![
            ("X".to_string(), 10, vec![("a".into(), 0)]),
            ("Y".to_string(), 10, vec![("a".into(), 5)]),
        ];
        assert!(grain(&half).is_empty());
    }

    #[test]
    fn twins_share_most_values_and_small_sets_are_not_twins() {
        let a: BTreeSet<String> = s(&["High", "Elementary", "K-12", "Juvenile"])
            .into_iter()
            .collect();
        let b: BTreeSet<String> = s(&["High", "Elementary", "K-12", "Juvenile", "Other"])
            .into_iter()
            .collect();
        assert!(is_twin(&a, &b));
        let yn: BTreeSet<String> = s(&["Y", "N"]).into_iter().collect();
        assert!(!is_twin(&yn, &yn));
        let c: BTreeSet<String> = s(&["High", "x", "y", "z"]).into_iter().collect();
        assert!(!is_twin(&a, &c));
        let d: BTreeSet<String> = s(&["2010-02-22", "2011-02-22", "2012-02-22"])
            .into_iter()
            .collect();
        assert!(!is_twin(&d, &d));
        assert!(twin_names("School Type", "SOCType"));
        assert!(!twin_names("language", "language") && !twin_names("setCode", "keyruneCode"));
        assert!(!twin_names("mcmId", "mcm"));
    }

    #[test]
    fn repeated_columns_are_grouped_and_ordinary_numbered_names_are_not() {
        let cols: Vec<(String, String)> = (1..=11)
            .map(|i| (format!("home_player_{i}"), "INTEGER".to_string()))
            .chain([
                ("A2".to_string(), "TEXT".to_string()),
                ("A3".to_string(), "TEXT".to_string()),
            ])
            .collect();
        let g = repeated_groups(&cols);
        assert_eq!(g.len(), 1);
        assert_eq!(
            (g[0].first.as_str(), g[0].last.as_str(), g[0].count),
            ("home_player_1", "home_player_11", 11)
        );
        // A2..A16 of different meanings in BIRD's `district` start at 2 and have no `_`.
        let district: Vec<(String, String)> = (2..=16)
            .map(|i| (format!("A{i}"), "TEXT".to_string()))
            .collect();
        assert!(repeated_groups(&district).is_empty());
    }

    #[test]
    fn rows_per_value_needs_repeats_and_many_values() {
        assert_eq!(rows_per_value(310, 0, 100), Some(31));
        assert_eq!(rows_per_value(110, 0, 100), None);
        assert_eq!(rows_per_value(300, 0, 10), None);
        assert_eq!(rows_per_value(17_000, 0, 20), None);
    }

    #[test]
    fn empty_conventions_serialise_to_nothing_and_notes_read_plainly() {
        assert_eq!(
            serde_json::to_string(&Conventions::default()).unwrap(),
            "{}"
        );
        let c = Conventions {
            blank_spaces: 53433,
            placeholders: vec![("-".into(), 125)],
            twins: vec![("frpm".into(), "School Type".into())],
            rows_per_value_tenths: Some(31),
            ..Default::default()
        };
        let notes = c.notes(&|x| format!("`{x}`"), INTEGER_CAST);
        assert_eq!(
            notes[0],
            "53433 values of only spaces (a blank test needs TRIM(x) = '')"
        );
        assert_eq!(notes[1], "'-' on 125 rows mean missing");
        assert_eq!(notes[2], "same values as `frpm`.`School Type`");
        assert_eq!(notes[3], "≈ 3.1 rows per value");
    }

    #[test]
    fn counts_classify_as_values_do() {
        let times = FormatCounts {
            values: 10,
            time: 9,
            ..Default::default()
        };
        assert_eq!(
            classify_format_counts("q1", &times, false).map(|f| f.kind),
            Some(FormatKind::Time)
        );
        let years = FormatCounts {
            values: 8,
            integer: 8,
            decimal: 8,
            year: 7,
            ..Default::default()
        };
        assert_eq!(
            classify_format_counts("season", &years, false).map(|f| f.kind),
            Some(FormatKind::Year)
        );
        let numbers = FormatCounts {
            values: 100,
            integer: 40,
            decimal: 90,
            ..Default::default()
        };
        let f = classify_format_counts("titre", &numbers, false).unwrap();
        assert_eq!(f.kind, FormatKind::Decimal);
        assert!(f.exceptions.is_empty(), "a live profile keeps no values");
        // Codes with leading zeros, identifiers, unique columns, too few values: none.
        let zeros = FormatCounts {
            leading_zero: 1,
            ..numbers
        };
        assert!(classify_format_counts("titre", &zeros, false).is_none());
        assert!(classify_format_counts("mcmId", &numbers, false).is_none());
        assert!(classify_format_counts("titre", &numbers, true).is_none());
        let few = FormatCounts {
            values: 2,
            integer: 2,
            decimal: 2,
            ..Default::default()
        };
        assert!(classify_format_counts("n", &few, false).is_none());
        let text = FormatCounts {
            values: 50,
            integer: 10,
            decimal: 12,
            ..Default::default()
        };
        assert!(classify_format_counts("name", &text, false).is_none());
    }
}
