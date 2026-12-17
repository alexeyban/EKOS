//! RFC 0252 §3.2 — the profile signals an analyst asks for, as SQL text and answer parsing. Pure.
//!
//! - **Literal coverage** (a): how many rows hold each value the code mentions, and how many hold
//!   a value no code mentions. A data value never leaves the database: the query returns a value
//!   only when it equals a literal the caller passed in — a literal recovered from code, already in
//!   the ledger — and `NULL` for every other value, so the unexplained rows come back as counts.
//! - **Temporal profile** (b): the first and last month each literal was seen, on a time column
//!   chosen by name ([`time_column`]).
//! - **Candidate keys** (d): the distinct-tuple count of a column set, searched levelwise
//!   ([`search_keys`]): a superset of a key is never tested.
//!
//! Every query is an aggregate over one table, rendered for one [`Flavor`]; identifiers go through
//! [`profile::ident`], literals through [`sql_string`].

use crate::profile::{self, Family, Flavor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// At most this many literals in one `IN` list (Oracle refuses more than 1000).
pub const MAX_LITERALS: usize = 500;

/// A literal as recovered from code (`'A'`, `7`, `-1`) → the text a database renders the value as.
pub fn literal_text(v: &str) -> String {
    let t = v.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_string()
    }
}

/// A SQL string literal for `flavor`.
pub fn sql_string(flavor: Flavor, s: &str) -> String {
    let body = s.replace('\'', "''");
    match flavor {
        // ClickHouse also reads backslash escapes inside a string literal.
        Flavor::ClickHouse => format!("'{}'", body.replace('\\', "\\\\")),
        _ => format!("'{body}'"),
    }
}

/// A column's value as text, so one `IN` list of text literals compares with any column type.
fn as_text(flavor: Flavor, col: &str) -> String {
    match flavor {
        Flavor::Oracle => format!("TO_CHAR({col})"),
        Flavor::Postgres => format!("{col}::text"),
        Flavor::SqlServer => format!("CAST({col} AS nvarchar(4000))"),
        Flavor::ClickHouse => format!("toString({col})"),
        Flavor::Informix => format!("CAST({col} AS LVARCHAR(4000))"),
        Flavor::Sqlite => format!("CAST({col} AS TEXT)"),
        Flavor::DuckDb => format!("CAST({col} AS VARCHAR)"),
        Flavor::MySql => format!("CAST({col} AS CHAR)"),
    }
}

/// `expr`'s month, `YYYY-MM`.
fn month(flavor: Flavor, expr: &str) -> String {
    match flavor {
        Flavor::Oracle => format!("TO_CHAR({expr}, 'YYYY-MM')"),
        Flavor::Postgres => format!("to_char({expr}, 'YYYY-MM')"),
        Flavor::SqlServer => format!("CONVERT(char(7), {expr}, 126)"),
        Flavor::ClickHouse => format!("formatDateTime({expr}, '%Y-%m')"),
        // GL_DATETIME directives; a `DATE` takes the date ones.
        Flavor::Informix => format!("TO_CHAR({expr}, '%Y-%m')"),
        Flavor::Sqlite => format!("strftime('%Y-%m', {expr})"),
        Flavor::DuckDb => format!("strftime({expr}, '%Y-%m')"),
        Flavor::MySql => format!("DATE_FORMAT({expr}, '%Y-%m')"),
    }
}

fn count(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::ClickHouse => "count()",
        Flavor::Oracle => "COUNT(*)",
        Flavor::Postgres => "count(*)",
        Flavor::SqlServer => "COUNT_BIG(*)",
        Flavor::Informix | Flavor::Sqlite | Flavor::DuckDb | Flavor::MySql => "COUNT(*)",
    }
}

/// The distinct literal texts, capped at [`MAX_LITERALS`], sorted.
fn literal_texts(literals: &[String]) -> Vec<String> {
    let set: BTreeSet<String> = literals.iter().map(|l| literal_text(l)).collect();
    set.into_iter().take(MAX_LITERALS).collect()
}

fn in_list(flavor: Flavor, texts: &[String]) -> String {
    texts
        .iter()
        .map(|t| sql_string(flavor, t))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One row per literal the column holds plus one row (value `NULL`) for all other values:
/// `value, rows, first month, last month`. The month cells are `NULL` without a time column.
pub fn literal_coverage_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    literals: &[String],
    time_column: Option<&str>,
) -> Result<String, String> {
    let texts = literal_texts(literals);
    if texts.is_empty() {
        return Err("no literal to count".into());
    }
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let txt = as_text(flavor, &col);
    let bucket = format!(
        "CASE WHEN {txt} IN ({}) THEN {txt} END",
        in_list(flavor, &texts)
    );
    let (first, last) = match time_column {
        Some(t) => {
            let t = profile::ident(flavor, t)?;
            (
                month(flavor, &format!("MIN({t})")),
                month(flavor, &format!("MAX({t})")),
            )
        }
        // Informix wants a typed NULL in a select list.
        None if flavor == Flavor::Informix => (
            "CAST(NULL AS CHAR(7))".to_string(),
            "CAST(NULL AS CHAR(7))".to_string(),
        ),
        None => ("NULL".to_string(), "NULL".to_string()),
    };
    // Informix groups by a select-list position, not by an expression.
    let group = if flavor == Flavor::Informix {
        "1"
    } else {
        bucket.as_str()
    };
    Ok(format!(
        "SELECT {bucket}, {}, {first}, {last} FROM {tbl} WHERE {col} IS NOT NULL GROUP BY {group}",
        count(flavor)
    ))
}

/// How many distinct values the column holds that no literal names.
pub fn unexplained_distinct_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    literals: &[String],
) -> Result<String, String> {
    let texts = literal_texts(literals);
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let txt = as_text(flavor, &col);
    let not_in = if texts.is_empty() {
        String::new()
    } else {
        format!(" AND {txt} NOT IN ({})", in_list(flavor, &texts))
    };
    Ok(format!(
        "SELECT COUNT(DISTINCT {txt}) FROM {tbl} WHERE {col} IS NOT NULL{not_in}"
    ))
}

/// Rows, first and last month of one value group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub rows: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
}

/// One coded column measured: counts only, and literals that came from code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// Rows where the column is not null.
    pub non_null: i64,
    /// Per literal **as the ledger writes it** (`'A'`, `7`): its rows; 0 when the data never holds it.
    pub literals: BTreeMap<String, Usage>,
    /// Rows holding a value no literal names.
    pub unexplained: Usage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unexplained_distinct: Option<i64>,
    /// The latest month any non-null row of the column was seen (the reference for "dead").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    /// Rows per month per literal (and for everything else), when the table has a time column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly: Option<Monthly>,
}

// ── Per-month usage ────────────────────────────────────────────────────────────────────────────

/// Months kept per value: the latest ones.
pub const MAX_MONTHS: usize = 120;

/// Rows of one value group in one month. `rows` is `None` when fewer than the run's `min_cell`
/// rows hold it that month (small-cell suppression): the month is known to have some, not how many.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthCount {
    pub month: String,
    pub rows: Option<i64>,
}

/// Per-month rows of a coded column, counted by the database. Keys are literals as the ledger
/// writes them; `other` is every value no literal names, as one group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monthly {
    /// The suppression threshold the counts were cut at.
    pub min_cell: i64,
    pub literals: BTreeMap<String, Vec<MonthCount>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<MonthCount>,
    /// Months older than the latest [`MAX_MONTHS`] of a value were dropped, or the database
    /// returned more groups than were read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// One row per (literal or `NULL` for everything else, month): `value, month, rows`, aggregated by
/// the database. Rows whose time column is null are not counted.
pub fn literal_monthly_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    literals: &[String],
    time_column: &str,
) -> Result<String, String> {
    let texts = literal_texts(literals);
    if texts.is_empty() {
        return Err("no literal to count".into());
    }
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let t = profile::ident(flavor, time_column)?;
    let txt = as_text(flavor, &col);
    let bucket = format!(
        "CASE WHEN {txt} IN ({}) THEN {txt} END",
        in_list(flavor, &texts)
    );
    let m = month(flavor, &t);
    // Informix groups by select-list positions, not by expressions.
    let group = if flavor == Flavor::Informix {
        "1, 2".to_string()
    } else {
        format!("{bucket}, {m}")
    };
    Ok(format!(
        "SELECT {bucket}, {m}, {} FROM {tbl} WHERE {col} IS NOT NULL AND {t} IS NOT NULL GROUP BY {group}",
        count(flavor)
    ))
}

/// The answer of [`literal_monthly_sql`]: months sorted, the latest [`MAX_MONTHS`] per value kept,
/// a month with fewer than `min_cell` rows (but some) kept without its count.
pub fn parse_monthly(
    literals: &[String],
    rows: &[Vec<Option<String>>],
    min_cell: i64,
    truncated: bool,
) -> Monthly {
    let by_text: BTreeMap<String, &String> =
        literals.iter().map(|l| (literal_text(l), l)).collect();
    let mut groups: BTreeMap<Option<String>, BTreeMap<String, i64>> = BTreeMap::new();
    for r in rows {
        let Some(month) = cell(r, 1) else { continue };
        let n = cell(r, 2)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0) as i64;
        // A value cell is a literal (the database returned it only because code names it) or NULL.
        let key = match row_value(r) {
            None => None,
            Some(v) => match by_text.get(&v) {
                Some(l) => Some((*l).clone()),
                None => continue,
            },
        };
        *groups.entry(key).or_default().entry(month).or_default() += n;
    }
    let mut out = Monthly {
        min_cell,
        truncated,
        ..Default::default()
    };
    for (key, months) in groups {
        let skip = months.len().saturating_sub(MAX_MONTHS);
        out.truncated |= skip > 0;
        let series: Vec<MonthCount> = months
            .into_iter()
            .skip(skip)
            .filter(|(_, n)| *n > 0)
            .map(|(month, n)| MonthCount {
                month,
                rows: (n >= min_cell).then_some(n),
            })
            .collect();
        match key {
            Some(l) => {
                out.literals.insert(l, series);
            }
            None => out.other = series,
        }
    }
    out
}

fn cell(row: &[Option<String>], i: usize) -> Option<String> {
    row.get(i)
        .cloned()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The answer of [`literal_coverage_sql`] for `literals` (as the ledger writes them).
pub fn parse_coverage(literals: &[String], rows: &[Vec<Option<String>>]) -> Coverage {
    let mut by_text: BTreeMap<String, Usage> = BTreeMap::new();
    let mut out = Coverage::default();
    for r in rows {
        let n = cell(r, 1)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0) as i64;
        let u = Usage {
            rows: n,
            first_seen: cell(r, 2),
            last_seen: cell(r, 3),
        };
        out.non_null += n;
        out.latest = out.latest.max(u.last_seen.clone());
        match row_value(r) {
            // A value in a NULL group is the "everything else" bucket; never a data value.
            None => out.unexplained = u,
            Some(v) => {
                by_text.insert(v, u);
            }
        }
    }
    for l in literals {
        let u = by_text.get(&literal_text(l)).cloned().unwrap_or_default();
        out.literals.insert(l.clone(), u);
    }
    out
}

fn row_value(r: &[Option<String>]) -> Option<String> {
    r.first().cloned().flatten()
}

/// Months between `from` and `to` (`YYYY-MM`), `None` when either does not parse.
pub fn months_between(from: &str, to: &str) -> Option<i64> {
    let ym = |s: &str| -> Option<i64> {
        let (y, m) = s.get(..7)?.split_once('-')?;
        Some(y.parse::<i64>().ok()? * 12 + m.parse::<i64>().ok()?)
    };
    Some(ym(to)? - ym(from)?)
}

/// Name fragments of a creation or event time, strongest first. An update time is last: it moves
/// every row forward and hides when a code was last *written*.
const TIME_NAMES: &[&[&str]] = &[
    &[
        "created",
        "creation",
        "createdon",
        "date_created",
        "create_date",
    ],
    &["inserted", "insert_date", "entered", "entry_date"],
    &[
        "transdate",
        "trans_date",
        "dateacct",
        "datetrx",
        "dateordered",
        "dateinvoiced",
    ],
    &[
        "posting_date",
        "document_date",
        "order_date",
        "invoice_date",
        "event_time",
        "placed_at",
        "ordered_at",
    ],
    &["updated", "modified", "last_update", "changed"],
];

/// The column that dates a row, chosen by name among date/time columns; `None` when no name fits.
pub fn time_column(flavor: Flavor, columns: &[Value]) -> Option<String> {
    let dated: Vec<&str> = columns
        .iter()
        .filter(|c| profile::family(flavor, c["data_type"].as_str().unwrap_or("")) == Family::Date)
        .filter_map(|c| c["name"].as_str())
        .filter(|n| ekos_common::pii::classify_name(n).is_none())
        .collect();
    for group in TIME_NAMES {
        let mut hits: Vec<&str> = dated
            .iter()
            .copied()
            .filter(|n| {
                let l = n.to_ascii_lowercase();
                group
                    .iter()
                    .any(|g| l == *g || l.starts_with(g) || l.ends_with(g))
            })
            .collect();
        hits.sort();
        if let Some(h) = hits.first() {
            return Some((*h).to_string());
        }
    }
    None
}

// ── Reveal on read (RFC 0254 §3.2) ─────────────────────────────────────────────────────────

/// The most frequent values of a column that no literal names, with their counts. **Returns data
/// values**: only for the person reading a question, live, never stored (RFC 0254 §3.2). The
/// caller withholds personal columns and passes the answer through [`suppress_small`].
pub fn reveal_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    literals: &[String],
    _top: usize,
) -> Result<String, String> {
    let texts = literal_texts(literals);
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let txt = as_text(flavor, &col);
    let not_in = if texts.is_empty() {
        String::new()
    } else {
        format!(" AND {txt} NOT IN ({})", in_list(flavor, &texts))
    };
    let n = count(flavor);
    Ok(format!(
        "SELECT {txt}, {n} FROM {tbl} WHERE {col} IS NOT NULL{not_in} GROUP BY {txt} ORDER BY {n} DESC"
    ))
}

/// Small-cell suppression: a value held by fewer than `min_cell` rows is shown as `<min_cell`
/// without the value; every shown value passes the built-in redaction.
pub fn suppress_small(
    rows: &[Vec<Option<String>>],
    min_cell: i64,
    redaction: &ekos_common::redaction::RedactionConfig,
) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            let n = cell(r, 1)
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0) as i64;
            if n < min_cell {
                serde_json::json!({"value": null, "rows": format!("<{min_cell}")})
            } else {
                let v = row_value(r).map(|v| ekos_common::redaction::redact(&v, redaction));
                serde_json::json!({"value": v, "rows": n})
            }
        })
        .collect()
}

// ── Conformance to a conversion (RFC 0254 §3.4 `cast_will_fail`) ──────────────────────────────

/// The class of a conversion code applies to a text column: to a date, or to a number.
pub const CONVERT_DATE: &str = "date";
pub const CONVERT_NUMBER: &str = "number";

const SPACE: &str = "[[:space:]]*";

/// The extended regular expression a text must match to convert to `class` — in the subset
/// PostgreSQL, Oracle and ClickHouse (RE2) read alike: no backslash, `[[:space:]]`, bounded
/// repeats. Without a format a date is ISO 8601 (`2024-01-31`, with an optional time); with one,
/// each Oracle/PostgreSQL format token becomes its digits. `None` when the class or a format token
/// is not understood — then nothing is measured, never a guess.
pub fn conformance_pattern(class: &str, format: Option<&str>) -> Option<String> {
    match (class, format) {
        (CONVERT_NUMBER, None) => Some(format!(
            "^{SPACE}[-+]?([0-9]+([.][0-9]*)?|[.][0-9]+)([eE][-+]?[0-9]+)?{SPACE}$"
        )),
        (CONVERT_DATE, None) => Some(format!(
            "^{SPACE}[0-9]{{4}}-[0-9]{{1,2}}-[0-9]{{1,2}}([ T][0-9]{{1,2}}:[0-9]{{2}}(:[0-9]{{2}}([.][0-9]+)?)?)?{SPACE}$"
        )),
        (CONVERT_DATE, Some(f)) => date_format_pattern(f).map(|p| format!("^{SPACE}{p}{SPACE}$")),
        _ => None,
    }
}

/// An Oracle/PostgreSQL date format (`DD.MM.YYYY HH24:MI`) as a regular expression.
fn date_format_pattern(format: &str) -> Option<String> {
    // Longest tokens first, so `YYYY` is not read as two `YY`s and `HH24` not as `HH` + `24`.
    const TOKENS: &[(&str, &str)] = &[
        ("YYYY", "[0-9]{4}"),
        ("HH24", "[0-9]{1,2}"),
        ("HH12", "[0-9]{1,2}"),
        ("MONTH", "[A-Za-z]{3,9}"),
        ("YY", "[0-9]{2}"),
        ("RR", "[0-9]{2}"),
        ("MM", "[0-9]{1,2}"),
        ("DD", "[0-9]{1,2}"),
        ("HH", "[0-9]{1,2}"),
        ("MI", "[0-9]{1,2}"),
        ("SS", "[0-9]{1,2}"),
        ("FF", "[0-9]+"),
        ("MON", "[A-Za-z]{3}"),
        ("AM", "([AaPp][Mm])"),
        ("PM", "([AaPp][Mm])"),
    ];
    let upper = format.to_ascii_uppercase();
    let mut rest = upper.as_str();
    let mut out = String::new();
    'outer: while !rest.is_empty() {
        for (tok, re) in TOKENS {
            if let Some(r) = rest.strip_prefix(tok) {
                out.push_str(re);
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next()?;
        match c {
            '-' | '/' | ':' | ',' | ';' => out.push(c),
            '.' => out.push_str("[.]"),
            ' ' => out.push_str("[[:space:]]+"),
            _ => return None,
        }
        rest = &rest[c.len_utf8()..];
    }
    (!out.is_empty()).then_some(out)
}

/// `non-null rows, rows that do not convert` of a text column, for a conversion to `class`
/// (with `format`, if code gives one). Counts only: no value leaves the database. SQL Server has
/// no regular expressions: it is asked whether its own `TRY_CONVERT` would succeed (no format).
/// Informix is not measured.
pub fn conformance_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    class: &str,
    format: Option<&str>,
) -> Result<String, String> {
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let fails = match flavor {
        Flavor::SqlServer => {
            if format.is_some() {
                return Err("a conversion with a format is not measured on SQL Server".into());
            }
            let target = match class {
                CONVERT_NUMBER => "float",
                CONVERT_DATE => "datetime2",
                other => return Err(format!("no conversion class {other:?}")),
            };
            format!("TRY_CONVERT({target}, {col}) IS NULL")
        }
        Flavor::Informix => return Err("conformance is not measured on Informix".into()),
        _ => {
            let re = conformance_pattern(class, format)
                .ok_or_else(|| format!("the conversion {class} {format:?} is not understood"))?;
            let re = sql_string(flavor, &re);
            match flavor {
                Flavor::Postgres => format!("NOT ({} ~ {re})", as_text(flavor, &col)),
                Flavor::Oracle => format!("NOT REGEXP_LIKE({col}, {re})"),
                Flavor::DuckDb => format!("NOT regexp_matches({}, {re})", as_text(flavor, &col)),
                _ => format!("NOT match({}, {re})", as_text(flavor, &col)),
            }
        }
    };
    let n = count(flavor);
    Ok(format!(
        "SELECT {n}, SUM(CASE WHEN {fails} THEN 1 ELSE 0 END) FROM {tbl} WHERE {col} IS NOT NULL"
    ))
}

// ── Conditional profile (c) ────────────────────────────────────────────────────────────────

/// Rows a value needs before an implication about it is reported.
pub const MIN_SUPPORT: i64 = 5;

/// Per code value of `column`: its rows and the non-null count of each of `then_columns`.
/// The value cell is a literal from code or `NULL` (everything else), as in coverage.
pub fn conditional_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    column: &str,
    literals: &[String],
    then_columns: &[String],
) -> Result<String, String> {
    let texts = literal_texts(literals);
    if texts.is_empty() || then_columns.is_empty() {
        return Err("nothing to condition on".into());
    }
    let tbl = profile::table_ref(flavor, owner, table)?;
    let col = profile::ident(flavor, column)?;
    let txt = as_text(flavor, &col);
    let bucket = format!(
        "CASE WHEN {txt} IN ({}) THEN {txt} END",
        in_list(flavor, &texts)
    );
    let counts = then_columns
        .iter()
        .map(|y| {
            profile::ident(flavor, y)
                .map(|y| format!("COUNT(CASE WHEN {y} IS NOT NULL THEN 1 END)"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Informix groups by a select-list position, not by an expression (measured: -201).
    let group = if flavor == Flavor::Informix {
        "1"
    } else {
        bucket.as_str()
    };
    Ok(format!(
        "SELECT {bucket}, {}, {} FROM {tbl} WHERE {col} IS NOT NULL GROUP BY {group}",
        count(flavor),
        counts.join(", ")
    ))
}

/// `column = value ⇒ then_column IS [NOT] NULL`, exact on the rows measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Implication {
    /// The literal as the ledger writes it.
    pub value: String,
    pub then_column: String,
    /// `not_null` or `null`.
    pub then: String,
    /// Rows holding `value`.
    pub support: i64,
}

/// The implications in a [`conditional_sql`] answer: a value for which a column is always (or
/// never) set, while across all rows the column is mixed.
pub fn parse_implications(
    literals: &[String],
    then_columns: &[String],
    rows: &[Vec<Option<String>>],
) -> Vec<Implication> {
    let num = |r: &[Option<String>], i: usize| -> i64 {
        cell(r, i)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0) as i64
    };
    let total: i64 = rows.iter().map(|r| num(r, 1)).sum();
    let mut out = Vec::new();
    for (j, y) in then_columns.iter().enumerate() {
        let set: i64 = rows.iter().map(|r| num(r, 2 + j)).sum();
        if set == 0 || set == total {
            continue; // not mixed overall: nothing conditional about it
        }
        for r in rows {
            let Some(v) = row_value(r) else { continue };
            let Some(lit) = literals.iter().find(|l| literal_text(l) == v) else {
                continue;
            };
            let (n, k) = (num(r, 1), num(r, 2 + j));
            if n < MIN_SUPPORT {
                continue;
            }
            let then = if k == n {
                "not_null"
            } else if k == 0 {
                "null"
            } else {
                continue;
            };
            out.push(Implication {
                value: lit.clone(),
                then_column: y.clone(),
                then: then.into(),
                support: n,
            });
        }
    }
    out.sort_by(|a, b| (&a.value, &a.then_column).cmp(&(&b.value, &b.then_column)));
    out
}

/// Nullable, non-personal columns of a table worth conditioning: at most `limit`, by name.
pub fn conditional_targets(columns: &[Value], except: &str, limit: usize) -> Vec<String> {
    let mut v: Vec<String> = columns
        .iter()
        .filter(|c| c["not_null"] != true && c["primary_key"] != true)
        .filter_map(|c| c["name"].as_str())
        .filter(|n| !n.eq_ignore_ascii_case(except))
        .filter(|n| ekos_common::pii::classify_name(n).is_none())
        .map(str::to_string)
        .collect();
    v.sort();
    v.truncate(limit);
    v
}

// ── History and deletion patterns (e) ──────────────────────────────────────────────────────

/// Validity-period column pairs by name: (from, to).
const VALIDITY: &[(&str, &str)] = &[
    ("valid_from", "valid_to"),
    ("validfrom", "validto"),
    ("effective_from", "effective_to"),
    ("effective_date", "expiry_date"),
    ("start_date", "end_date"),
    ("startdate", "enddate"),
    ("date_from", "date_to"),
    ("datefrom", "dateto"),
    ("begin_date", "end_date"),
];

/// Soft-delete or activity flags by name.
const FLAGS: &[&str] = &[
    "deleted",
    "is_deleted",
    "isdeleted",
    "archived",
    "is_archived",
    "voided",
    "obsolete",
    "isactive",
    "is_active",
    "active",
    "inactive",
    "disabled",
    "enabled",
];

/// Texts a flag column holds when it is set. A literal set of ours, never one read from data.
const TRUTHY: &[&str] = &[
    "Y", "y", "1", "t", "T", "true", "TRUE", "True", "yes", "YES",
];

/// A history or deletion pattern a table's column names suggest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPattern {
    /// `validity` (from/to dates) or `flag` (a soft-delete or activity flag).
    pub kind: String,
    pub columns: Vec<String>,
}

/// The patterns `columns`' names suggest.
pub fn history_patterns(flavor: Flavor, columns: &[Value]) -> Vec<HistoryPattern> {
    let names: Vec<(String, Family)> = columns
        .iter()
        .filter_map(|c| {
            Some((
                c["name"].as_str()?.to_string(),
                profile::family(flavor, c["data_type"].as_str().unwrap_or("")),
            ))
        })
        .collect();
    let find = |n: &str| names.iter().find(|(x, _)| x.eq_ignore_ascii_case(n));
    let mut out = Vec::new();
    for (from, to) in VALIDITY {
        if let (Some(f), Some(t)) = (find(from), find(to))
            && f.1 == Family::Date
            && t.1 == Family::Date
        {
            out.push(HistoryPattern {
                kind: "validity".into(),
                columns: vec![f.0.clone(), t.0.clone()],
            });
        }
    }
    for flag in FLAGS {
        if let Some((n, fam)) = find(flag)
            && *fam != Family::Date
        {
            out.push(HistoryPattern {
                kind: "flag".into(),
                columns: vec![n.clone()],
            });
        }
    }
    out
}

/// `rows, measured`: for `validity`, rows whose end is open (`to IS NULL`); for `flag`, rows
/// whose flag is set.
pub fn history_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    p: &HistoryPattern,
) -> Result<String, String> {
    let tbl = profile::table_ref(flavor, owner, table)?;
    let measured = match p.kind.as_str() {
        "validity" => {
            let to = profile::ident(flavor, &p.columns[1])?;
            format!("COUNT(CASE WHEN {to} IS NULL THEN 1 END)")
        }
        _ => {
            let c = profile::ident(flavor, &p.columns[0])?;
            let set: Vec<String> = TRUTHY.iter().map(|t| sql_string(flavor, t)).collect();
            format!(
                "COUNT(CASE WHEN {} IN ({}) THEN 1 END)",
                as_text(flavor, &c),
                set.join(", ")
            )
        }
    };
    Ok(format!("SELECT {}, {measured} FROM {tbl}", count(flavor)))
}

// ── Candidate keys ─────────────────────────────────────────────────────────────────────────────

/// Rows whose `columns` are all non-null, counted as distinct tuples.
pub fn distinct_tuples_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    columns: &[String],
) -> Result<String, String> {
    if columns.is_empty() {
        return Err("no column".into());
    }
    let tbl = profile::table_ref(flavor, owner, table)?;
    let cols = columns
        .iter()
        .map(|c| profile::ident(flavor, c))
        .collect::<Result<Vec<_>, _>>()?;
    let not_null = cols
        .iter()
        .map(|c| format!("{c} IS NOT NULL"))
        .collect::<Vec<_>>()
        .join(" AND ");
    Ok(format!(
        "SELECT {} FROM (SELECT DISTINCT {} FROM {tbl} WHERE {not_null}) d",
        count(flavor),
        cols.join(", ")
    ))
}

/// Columns worth testing as part of a key: non-null, countable, not personal, not long text;
/// highest distinct count first, at most `limit`.
pub fn key_candidates(flavor: Flavor, columns: &[Value], limit: usize) -> Vec<String> {
    let mut scored: Vec<(i64, bool, String)> = columns
        .iter()
        .filter_map(|c| {
            let name = c["name"].as_str()?;
            let fam = profile::family(flavor, c["data_type"].as_str().unwrap_or(""));
            if !matches!(fam, Family::Number | Family::Date | Family::Text) {
                return None;
            }
            if ekos_common::pii::classify_name(name).is_some() {
                return None;
            }
            let p = &c["profile"];
            let non_null = c["not_null"] == true || p["nulls"].as_i64() == Some(0);
            if !non_null {
                return None;
            }
            if fam == Family::Text && p["max_length"].as_i64().is_some_and(|l| l > 100) {
                return None;
            }
            // Notes that happen to be unique are not what a row is. (A `description` can be a
            // code column — `account_link.description` — so it stays, ranked after numbers.)
            let l = name.to_ascii_lowercase();
            if fam == Family::Text
                && ["note", "comment", "remark", "memo"]
                    .iter()
                    .any(|w| l == *w || l.ends_with(&format!("_{w}")))
            {
                return None;
            }
            Some((
                p["distinct"].as_i64().unwrap_or(-1),
                fam != Family::Number,
                name.to_string(),
            ))
        })
        .collect();
    // Highest distinct first; on a tie, numbers before text (an id before a description).
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored.into_iter().take(limit).map(|(_, _, n)| n).collect()
}

/// What a key search found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySearch {
    /// Minimal keys found, in the order found.
    pub keys: Vec<Vec<String>>,
    /// Column sets tested (one query each).
    pub tested: usize,
    /// The query budget ran out before every set up to the width was tested.
    pub exhausted: bool,
    /// Failures, as engine messages (redacted by the caller).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// Levelwise search for minimal keys among `candidates`: a set is a key when its distinct
/// non-null tuples equal `rows`. A superset of a found key is never tested. `distinct` runs one
/// [`distinct_tuples_sql`] and returns its count.
pub fn search_keys(
    candidates: &[String],
    rows: i64,
    max_width: usize,
    max_queries: usize,
    distinct: &mut dyn FnMut(&[String]) -> Result<i64, String>,
) -> KeySearch {
    let mut out = KeySearch::default();
    if rows <= 0 {
        return out;
    }
    for width in 1..=max_width.min(candidates.len()) {
        for set in combinations(candidates, width) {
            if out.keys.iter().any(|k| k.iter().all(|c| set.contains(c))) {
                continue;
            }
            if out.tested >= max_queries {
                out.exhausted = true;
                return out;
            }
            out.tested += 1;
            match distinct(&set) {
                Ok(n) if n == rows => out.keys.push(set),
                Ok(_) => {}
                Err(e) => out.errors.push(e),
            }
        }
    }
    out
}

/// Every `k`-subset of `items`, in lexicographic index order.
fn combinations(items: &[String], k: usize) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut idx: Vec<usize> = (0..k).collect();
    if k == 0 || k > items.len() {
        return out;
    }
    loop {
        out.push(idx.iter().map(|&i| items[i].clone()).collect());
        let mut i = k;
        while i > 0 && idx[i - 1] == items.len() - k + i - 1 {
            i -= 1;
        }
        if i == 0 {
            return out;
        }
        idx[i - 1] += 1;
        for j in i..k {
            idx[j] = idx[j - 1] + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lits(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn coverage_sql_returns_only_literals_or_null_in_every_dialect() {
        for f in [
            Flavor::Postgres,
            Flavor::Oracle,
            Flavor::ClickHouse,
            Flavor::SqlServer,
            Flavor::Informix,
            Flavor::Sqlite,
        ] {
            let sql = literal_coverage_sql(
                f,
                "public",
                "orders",
                "status",
                &lits(&["1", "'A'", "'it''s'"]),
                Some("created_at"),
            )
            .unwrap();
            // The value column is a CASE that yields a literal or NULL — never the raw column.
            assert!(sql.starts_with("SELECT CASE WHEN"), "{sql}");
            assert!(sql.contains("THEN"), "{sql}");
            assert!(!sql.contains("ELSE"), "{sql}");
            assert!(sql.contains("'it''s'"), "{sql}");
            assert!(sql.contains("'A'") && sql.contains("'1'"), "{sql}");
        }
    }

    #[test]
    fn a_hostile_literal_is_quoted_not_executed() {
        let sql = literal_coverage_sql(
            Flavor::ClickHouse,
            "db",
            "t",
            "c",
            &lits(&["'x\\' OR 1=1 --'"]),
            None,
        )
        .unwrap();
        assert!(sql.contains("'x\\\\'' OR 1=1 --'"), "{sql}");
    }

    #[test]
    fn parse_keeps_the_ledger_spelling_and_counts_unseen_literals_as_zero() {
        let rows = vec![
            vec![
                Some("1".into()),
                Some("10".into()),
                Some("2020-01".into()),
                Some("2026-10".into()),
            ],
            vec![
                Some("A".into()),
                Some("5".into()),
                Some("2021-03".into()),
                Some("2022-04".into()),
            ],
            vec![
                None,
                Some("4".into()),
                Some("2024-01".into()),
                Some("2026-11".into()),
            ],
        ];
        let c = parse_coverage(&lits(&["1", "'A'", "3"]), &rows);
        assert_eq!(c.non_null, 19);
        assert_eq!(c.literals["1"].rows, 10);
        assert_eq!(c.literals["'A'"].last_seen.as_deref(), Some("2022-04"));
        assert_eq!(c.literals["3"].rows, 0);
        assert_eq!(c.unexplained.rows, 4);
        assert_eq!(c.latest.as_deref(), Some("2026-11"));
    }

    #[test]
    fn monthly_sql_groups_by_literal_or_null_and_month_in_every_dialect() {
        for f in [
            Flavor::Postgres,
            Flavor::Oracle,
            Flavor::ClickHouse,
            Flavor::SqlServer,
            Flavor::Informix,
        ] {
            let sql = literal_monthly_sql(
                f,
                "s",
                "orders",
                "status",
                &lits(&["1", "'A'"]),
                "created_at",
            )
            .unwrap();
            // The value cell is a literal from code or NULL — never the raw column.
            assert!(sql.starts_with("SELECT CASE WHEN"), "{sql}");
            assert!(!sql.contains("ELSE"), "{sql}");
            assert!(sql.contains("GROUP BY"), "{sql}");
            assert!(sql.contains("IS NOT NULL AND"), "{sql}");
        }
        let ifx = literal_monthly_sql(Flavor::Informix, "s", "t", "c", &lits(&["1"]), "d").unwrap();
        assert!(ifx.ends_with("GROUP BY 1, 2"), "{ifx}");
        assert!(literal_monthly_sql(Flavor::Postgres, "s", "t", "c", &[], "d").is_err());
    }

    #[test]
    fn monthly_counts_keep_the_ledger_spelling_and_hide_small_cells() {
        let r = |v: Option<&str>, m: &str, n: &str| {
            vec![v.map(str::to_string), Some(m.into()), Some(n.into())]
        };
        let rows = vec![
            r(Some("A"), "2024-02", "40"),
            r(Some("A"), "2024-01", "3"),
            r(None, "2024-01", "12"),
            // Not a literal (cannot happen with the planned SQL): dropped, never kept as a value.
            r(Some("Z"), "2024-01", "99"),
        ];
        let m = parse_monthly(&lits(&["'A'", "'B'"]), &rows, 5, false);
        assert_eq!(
            m.literals["'A'"],
            vec![
                MonthCount {
                    month: "2024-01".into(),
                    rows: None
                },
                MonthCount {
                    month: "2024-02".into(),
                    rows: Some(40)
                },
            ]
        );
        assert!(!m.literals.contains_key("'B'"));
        assert_eq!(
            m.other,
            vec![MonthCount {
                month: "2024-01".into(),
                rows: Some(12)
            }]
        );
        let text = serde_json::to_string(&m).unwrap();
        assert!(!text.contains("\"Z\"") && !text.contains("99"), "{text}");
    }

    #[test]
    fn monthly_keeps_only_the_latest_months() {
        let rows: Vec<Vec<Option<String>>> = (0..(MAX_MONTHS + 5))
            .map(|i| {
                vec![
                    Some("1".into()),
                    Some(format!("{}-{:02}", 2000 + i / 12, i % 12 + 1)),
                    Some("10".into()),
                ]
            })
            .collect();
        let m = parse_monthly(&lits(&["1"]), &rows, 5, false);
        assert_eq!(m.literals["1"].len(), MAX_MONTHS);
        assert!(m.truncated);
        assert_eq!(m.literals["1"][0].month, "2000-06");
    }

    #[test]
    fn months_between_counts_calendar_months() {
        assert_eq!(months_between("2024-05", "2026-11"), Some(30));
        assert_eq!(months_between("x", "2026-11"), None);
    }

    #[test]
    fn time_column_prefers_creation_over_update_and_skips_birth_dates() {
        let cols = json!([
            {"name": "updated_at", "data_type": "timestamp"},
            {"name": "date_of_birth", "data_type": "date"},
            {"name": "created_at", "data_type": "timestamp with time zone"},
            {"name": "status", "data_type": "integer"},
        ]);
        assert_eq!(
            time_column(Flavor::Postgres, cols.as_array().unwrap()).as_deref(),
            Some("created_at")
        );
        let only_birth = json!([{"name": "date_of_birth", "data_type": "date"}]);
        assert_eq!(
            time_column(Flavor::Postgres, only_birth.as_array().unwrap()),
            None
        );
    }

    #[test]
    fn a_small_cell_hides_its_value() {
        let rows = vec![
            vec![Some("X".into()), Some("40".into())],
            vec![Some("rare".into()), Some("2".into())],
        ];
        let v = suppress_small(&rows, 5, &Default::default());
        assert_eq!(v[0]["value"], "X");
        assert_eq!(v[1]["value"], Value::Null);
        assert_eq!(v[1]["rows"], "<5");
        let sql = reveal_sql(Flavor::Postgres, "s", "t", "c", &lits(&["1"]), 10).unwrap();
        assert!(
            sql.contains("NOT IN ('1')") && sql.ends_with("DESC"),
            "{sql}"
        );
    }

    #[test]
    fn an_implication_needs_support_and_a_mixed_column() {
        let lits = lits(&["7", "1"]);
        let ys = lits_y();
        // value, rows, count(cancelled_at), count(note)
        let rows = vec![
            vec![
                Some("7".into()),
                Some("10".into()),
                Some("10".into()),
                Some("4".into()),
            ],
            vec![
                Some("1".into()),
                Some("90".into()),
                Some("0".into()),
                Some("90".into()),
            ],
            vec![None, Some("3".into()), Some("1".into()), Some("3".into())],
        ];
        let got = parse_implications(&lits, &ys, &rows);
        assert_eq!(
            got,
            vec![
                Implication {
                    value: "1".into(),
                    then_column: "cancelled_at".into(),
                    then: "null".into(),
                    support: 90
                },
                Implication {
                    value: "1".into(),
                    then_column: "note".into(),
                    then: "not_null".into(),
                    support: 90
                },
                Implication {
                    value: "7".into(),
                    then_column: "cancelled_at".into(),
                    then: "not_null".into(),
                    support: 10
                },
            ]
        );
    }

    fn lits_y() -> Vec<String> {
        lits(&["cancelled_at", "note"])
    }

    #[test]
    fn conditional_sql_groups_by_position_on_informix() {
        let sql = conditional_sql(
            Flavor::Informix,
            "sales",
            "orders",
            "status",
            &lits(&["1"]),
            &lits(&["note"]),
        )
        .unwrap();
        assert!(sql.ends_with("GROUP BY 1"), "{sql}");
        let pg = conditional_sql(
            Flavor::Postgres,
            "s",
            "t",
            "c",
            &lits(&["1"]),
            &lits(&["n"]),
        )
        .unwrap();
        assert!(pg.ends_with("IN ('1') THEN \"c\"::text END"), "{pg}");
    }

    #[test]
    fn conditional_targets_skip_personal_and_required_columns() {
        let cols = json!([
            {"name": "status", "data_type": "int"},
            {"name": "email", "data_type": "text"},
            {"name": "id", "data_type": "int", "not_null": true},
            {"name": "cancelled_at", "data_type": "date"},
        ]);
        assert_eq!(
            conditional_targets(cols.as_array().unwrap(), "status", 10),
            lits(&["cancelled_at"])
        );
    }

    #[test]
    fn history_patterns_by_name_and_a_flag_counted_against_our_own_literals() {
        let cols = json!([
            {"name": "valid_from", "data_type": "date"},
            {"name": "valid_to", "data_type": "date"},
            {"name": "IsActive", "data_type": "char(1)"},
        ]);
        let p = history_patterns(Flavor::Oracle, cols.as_array().unwrap());
        assert_eq!(p.len(), 2);
        let sql = history_sql(Flavor::Postgres, "s", "t", &p[1]).unwrap();
        assert!(sql.contains("IN ('Y', 'y', '1'"), "{sql}");
    }

    #[test]
    fn composite_key_found_and_no_superset_is_tested() {
        // (order_id, line_no) is the key; order_id alone is not.
        let cands = lits(&["order_id", "line_no", "sku"]);
        let mut asked: Vec<Vec<String>> = Vec::new();
        let r = search_keys(&cands, 100, 3, 50, &mut |set| {
            asked.push(set.to_vec());
            Ok(
                if set.contains(&"order_id".to_string()) && set.contains(&"line_no".to_string()) {
                    100
                } else {
                    40
                },
            )
        });
        assert_eq!(r.keys, vec![lits(&["order_id", "line_no"])]);
        assert!(
            !asked.iter().any(|s| s.len() == 3),
            "the superset (order_id, line_no, sku) was tested: {asked:?}"
        );
        // 3 singles + 3 pairs; the only triple contains the key.
        assert_eq!(r.tested, 6);
    }

    #[test]
    fn the_query_budget_holds() {
        let cands = lits(&["a", "b", "c", "d", "e"]);
        let r = search_keys(&cands, 10, 3, 4, &mut |_| Ok(1));
        assert_eq!(r.tested, 4);
        assert!(r.exhausted);
    }

    #[test]
    fn key_candidates_skip_nullable_personal_and_long_text() {
        let cols = json!([
            {"name": "id", "data_type": "integer", "not_null": true, "profile": {"distinct": 100}},
            {"name": "email", "data_type": "text", "not_null": true},
            {"name": "note", "data_type": "text", "not_null": true, "profile": {"max_length": 900}},
            {"name": "parent", "data_type": "integer"},
            {"name": "line_no", "data_type": "integer", "profile": {"nulls": 0, "distinct": 5}},
        ]);
        assert_eq!(
            key_candidates(Flavor::Postgres, cols.as_array().unwrap(), 8),
            lits(&["id", "line_no"])
        );
    }

    #[test]
    fn distinct_tuples_sql_counts_non_null_tuples() {
        let sql = distinct_tuples_sql(
            Flavor::Oracle,
            "ADEMPIERE",
            "C_ORDERLINE",
            &lits(&["C_ORDER_ID", "LINE"]),
        )
        .unwrap();
        assert_eq!(
            sql,
            "SELECT COUNT(*) FROM (SELECT DISTINCT \"C_ORDER_ID\", \"LINE\" FROM \"ADEMPIERE\".\"C_ORDERLINE\" \
             WHERE \"C_ORDER_ID\" IS NOT NULL AND \"LINE\" IS NOT NULL) d"
        );
    }

    #[test]
    fn conformance_patterns_and_queries_return_counts_only() {
        let re = regex_lite_match;
        let num = conformance_pattern(CONVERT_NUMBER, None).unwrap();
        for ok in ["12", " -3.5 ", "1e9", ".5"] {
            assert!(re(&num)(ok), "{ok}");
        }
        for bad in ["12a", "1,5", "", "N/A"] {
            assert!(!re(&num)(bad), "{bad}");
        }
        let iso = conformance_pattern(CONVERT_DATE, None).unwrap();
        assert!(re(&iso)("2024-01-31") && re(&iso)("2024-1-3 10:15:00"));
        assert!(!re(&iso)("31.01.2024") && !re(&iso)("tomorrow"));
        let de = conformance_pattern(CONVERT_DATE, Some("DD.MM.YYYY")).unwrap();
        assert!(re(&de)("31.01.2024") && !re(&de)("2024-01-31"));
        assert!(conformance_pattern(CONVERT_DATE, Some("\"Q\"YYYY")).is_none());
        let pg = conformance_sql(Flavor::Postgres, "public", "t", "d", CONVERT_DATE, None).unwrap();
        assert!(
            pg.starts_with("SELECT count(*), SUM(CASE WHEN NOT (\"d\"::text ~ '^"),
            "{pg}"
        );
        assert!(pg.ends_with("WHERE \"d\" IS NOT NULL"), "{pg}");
        let ora = conformance_sql(Flavor::Oracle, "ERP", "T", "D", CONVERT_NUMBER, None).unwrap();
        assert!(ora.contains("NOT REGEXP_LIKE("), "{ora}");
        let ms = conformance_sql(Flavor::SqlServer, "dbo", "t", "d", CONVERT_NUMBER, None).unwrap();
        assert!(ms.contains("TRY_CONVERT(float, "), "{ms}");
        assert!(conformance_sql(Flavor::Informix, "o", "t", "d", CONVERT_NUMBER, None).is_err());
        for f in [Flavor::Postgres, Flavor::Oracle, Flavor::ClickHouse] {
            let q = conformance_sql(f, "o", "t", "d", CONVERT_DATE, Some("YYYY-MM-DD")).unwrap();
            assert!(!q.contains('\\'), "no backslash in a pattern: {q}");
        }
    }

    /// The patterns read the same in the `regex` crate (RE2 syntax, as ClickHouse's).
    fn regex_lite_match(pattern: &str) -> impl Fn(&str) -> bool + use<> {
        let re = regex::Regex::new(pattern).expect("a valid pattern");
        move |text: &str| re.is_match(text)
    }
}
