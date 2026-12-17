//! RFC 0277: the queries `ekos profile run` reads a live table's conventions with (RFC 0276: blanks
//! of spaces, values standing for "missing", numbers or times stored as text, rows of two kinds,
//! rows per value). Pure SQL builders and parsers, per [`Flavor`]; `ekos-sqlgen::conventions`
//! decides what the counts mean.
//!
//! What leaves the database:
//! - counts;
//! - placeholder candidates, which the query itself restricts to one to three printable ASCII
//!   characters with no letter or digit, or one of six words for nothing;
//! - the values of a column with two to four distinct values of at most three characters (a code
//!   column such as `rtype` `'D'` / `'S'`), only to read its kinds of rows; never for a column whose
//!   name classifies it as personal data.
//!
//! Twins (two tables holding the same values) are proposed by `overlap`'s salted signatures and
//! checked by [`shared_values_sql`], which returns counts only.
//!
//! Text formats and placeholders need a regular-expression match, which PostgreSQL, Oracle,
//! ClickHouse and DuckDB have; SQL Server and Informix get counts, rows per value and kinds of rows.
//! Blank-of-spaces counts are left out for SQL Server and Informix, whose comparisons pad with
//! spaces, so a blank and a text of spaces cannot be told apart.

use crate::profile::{Family, Flavor, family, ident, table_ref};
use ekos_common::pii;
use serde_json::Value;

/// Most text columns read per table.
pub const MAX_COLUMNS: usize = 60;
/// Most other columns counted for a grain column.
pub const MAX_GRAIN_OTHERS: usize = 40;
/// Longest value (in characters) a grain column may hold.
pub const GRAIN_MAX_LENGTH: i64 = 3;

/// Anchored patterns, written for PostgreSQL's, Oracle's and RE2's (ClickHouse, DuckDB) syntax
/// alike: no backslash, so no string escaping differs between them.
const INTEGER: &str = "^-?[0-9]+$";
const DECIMAL: &str = "^-?[0-9]+([.][0-9]+)?$";
const YEAR: &str = "^(18[0-9][0-9]|19[0-9][0-9]|20[0-9][0-9]|2100)$";
const YEAR_MONTH: &str = "^(18|19|20)[0-9][0-9](0[1-9]|1[0-2])$";
const TIME: &str = "^[0-9]+:(.*:)?[0-9][0-9]([.][0-9]+)?$";
const LEADING_ZERO: &str = "^0[^.]";
/// Starts with four digits: a date or a year (`2010-02-22`, `1993`), never a twin's evidence.
const DATE_LIKE: &str = "^[0-9][0-9][0-9][0-9]";
const PRINTABLE: &str = "^[ -~]+$";
const LETTER_DIGIT_OR_SIGN: &str = "[[:alnum:]+]";
/// Words for nothing, as `ekos_sqlgen::conventions::is_placeholder` lists them.
const NOTHING: &str = "'n/a', 'na', 'none', 'null', 'unknown', 'nan'";

/// The engine matches regular expressions (formats and placeholders are read).
pub fn reads_patterns(flavor: Flavor) -> bool {
    matches!(
        flavor,
        Flavor::Postgres | Flavor::Oracle | Flavor::ClickHouse | Flavor::DuckDb | Flavor::MySql
    )
}

fn regex(flavor: Flavor, x: &str, pattern: &str) -> String {
    match flavor {
        Flavor::Postgres => format!("{x} ~ '{pattern}'"),
        Flavor::ClickHouse => format!("match({x}, '{pattern}')"),
        Flavor::DuckDb => format!("regexp_matches({x}, '{pattern}')"),
        // MariaDB has no `REGEXP_LIKE`; both servers take the operator.
        Flavor::MySql => format!("{x} REGEXP '{pattern}'"),
        _ => format!("REGEXP_LIKE({x}, '{pattern}')"),
    }
}

/// The column as text (a PostgreSQL `uuid`, a ClickHouse `Enum8`, a DuckDB `UUID`).
fn as_text(flavor: Flavor, col: &str) -> String {
    match flavor {
        Flavor::Postgres => format!("{col}::text"),
        Flavor::ClickHouse => format!("toString({col})"),
        Flavor::DuckDb => format!("CAST({col} AS VARCHAR)"),
        _ => col.to_string(),
    }
}

fn trim(flavor: Flavor, x: &str) -> String {
    match flavor {
        Flavor::SqlServer => format!("LTRIM(RTRIM({x}))"),
        _ => format!("TRIM({x})"),
    }
}

fn length(flavor: Flavor, x: &str) -> String {
    match flavor {
        Flavor::ClickHouse => format!("lengthUTF8({x})"),
        Flavor::SqlServer => format!("LEN({x})"),
        // `LENGTH` counts bytes in MySQL.
        Flavor::MySql => format!("CHAR_LENGTH({x})"),
        _ => format!("LENGTH({x})"),
    }
}

fn count(flavor: Flavor, x: &str) -> String {
    match (flavor, x) {
        (Flavor::ClickHouse, "*") => "count()".into(),
        (Flavor::SqlServer, _) => format!("COUNT_BIG({x})"),
        _ => format!("COUNT({x})"),
    }
}

fn count_if(flavor: Flavor, cond: &str) -> String {
    count(flavor, &format!("CASE WHEN {cond} THEN 1 END"))
}

/// `(empty, spaces)` counts of a text expression, or `None` where they cannot be told apart.
fn blank_counts(flavor: Flavor, x: &str) -> Option<(String, String)> {
    match flavor {
        // MySQL's PAD SPACE collations compare `'   '` equal to `''`, as SQL Server does.
        Flavor::SqlServer | Flavor::Informix | Flavor::MySql => None,
        // An empty string is NULL in Oracle.
        Flavor::Oracle => Some((
            "0".into(),
            count_if(flavor, &format!("{x} IS NOT NULL AND TRIM({x}) IS NULL")),
        )),
        _ => Some((
            count_if(flavor, &format!("{x} = ''")),
            count_if(flavor, &format!("{x} <> '' AND {} = ''", trim(flavor, x))),
        )),
    }
}

/// The text columns of a table a profile reads: `(name, quoted)`, at most [`MAX_COLUMNS`].
pub fn text_columns(flavor: Flavor, columns: &[Value]) -> Vec<(String, String)> {
    columns
        .iter()
        .filter_map(|c| {
            let name = c["name"].as_str()?;
            let ty = c["data_type"].as_str().unwrap_or_default();
            (family(flavor, ty) == Family::Text)
                .then(|| ident(flavor, name).ok().map(|q| (name.to_string(), q)))
                .flatten()
        })
        .take(MAX_COLUMNS)
        .collect()
}

/// One query: the table's rows, then per column its non-null count, distinct count, empty and
/// blank-of-spaces counts and longest value.
pub fn counts_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    columns: &[(String, String)],
) -> Result<String, String> {
    let mut select = vec![count(flavor, "*")];
    for (_, col) in columns {
        let x = as_text(flavor, col);
        let (empty, spaces) = blank_counts(flavor, &x).unwrap_or(("0".into(), "0".into()));
        select.push(count(flavor, col));
        select.push(count(flavor, &format!("DISTINCT {x}")));
        select.push(empty);
        select.push(spaces);
        select.push(format!("MAX({})", length(flavor, &x)));
    }
    Ok(format!(
        "SELECT {} FROM {}",
        select.join(", "),
        table_ref(flavor, owner, table)?
    ))
}

/// One column's counts from [`counts_sql`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ColumnCounts {
    pub non_null: u64,
    pub distinct: u64,
    pub empty: u64,
    pub blank_spaces: u64,
    /// `None` when every value is NULL.
    pub max_length: Option<i64>,
}

fn int(cell: Option<&Option<String>>) -> Option<i64> {
    cell?
        .as_deref()?
        .trim()
        .parse::<f64>()
        .ok()
        .map(|f| f as i64)
}

/// `(rows, per column)` from [`counts_sql`]'s one row; `None` when it is not that row.
pub fn parse_counts(n_columns: usize, row: &[Option<String>]) -> Option<(u64, Vec<ColumnCounts>)> {
    if row.len() != 1 + 5 * n_columns {
        return None;
    }
    let rows = int(row.first())?.max(0) as u64;
    let n = |i: usize| int(row.get(i)).unwrap_or(0).max(0) as u64;
    let cols = (0..n_columns)
        .map(|c| {
            let at = 1 + 5 * c;
            ColumnCounts {
                non_null: n(at),
                distinct: n(at + 1),
                empty: n(at + 2),
                blank_spaces: n(at + 3),
                max_length: int(row.get(at + 4)),
            }
        })
        .collect();
    Some((rows, cols))
}

/// The distinct non-blank trimmed values of one column, counted per format: `values, integer,
/// decimal, year, year_month, time, leading_zero, date_like`. `None` where the engine has no pattern match.
pub fn formats_sql(flavor: Flavor, owner: &str, table: &str, col: &str) -> Option<String> {
    if !reads_patterns(flavor) {
        return None;
    }
    let v = "v";
    let sums: Vec<String> = [
        INTEGER,
        DECIMAL,
        YEAR,
        YEAR_MONTH,
        TIME,
        LEADING_ZERO,
        DATE_LIKE,
    ]
    .iter()
    .map(|p| format!("SUM(CASE WHEN {} THEN 1 ELSE 0 END)", regex(flavor, v, p)))
    .collect();
    let non_blank = match flavor {
        Flavor::Oracle => "v IS NOT NULL",
        _ => "v <> ''",
    };
    Some(format!(
        "SELECT {}, {} FROM (SELECT DISTINCT {} AS v FROM {} WHERE {col} IS NOT NULL) d WHERE {non_blank}",
        count(flavor, "*"),
        sums.join(", "),
        trim(flavor, &as_text(flavor, col)),
        table_ref(flavor, owner, table).ok()?,
    ))
}

/// `[values, integer, decimal, year, year_month, time, leading_zero, date_like]` from
/// [`formats_sql`].
pub fn parse_formats(row: &[Option<String>]) -> Option<[u64; 8]> {
    if row.len() != 8 {
        return None;
    }
    let mut out = [0u64; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = int(row.get(i)).unwrap_or(0).max(0) as u64;
    }
    Some(out)
}

/// Values of one column that may stand for "missing", with their rows: the query returns only one
/// to three printable ASCII characters with no letter, digit or `+`, or a word for nothing. `None`
/// where the engine has no pattern match.
pub fn placeholders_sql(flavor: Flavor, owner: &str, table: &str, col: &str) -> Option<String> {
    if !reads_patterns(flavor) {
        return None;
    }
    let v = "v";
    Some(format!(
        "SELECT v, {} FROM (SELECT {} AS v FROM {} WHERE {col} IS NOT NULL) d \
         WHERE ({} BETWEEN 1 AND 3 AND {} AND NOT {}) OR LOWER(v) IN ({NOTHING}) GROUP BY v",
        count(flavor, "*"),
        trim(flavor, &as_text(flavor, col)),
        table_ref(flavor, owner, table).ok()?,
        length(flavor, v),
        regex(flavor, v, PRINTABLE),
        regex(flavor, v, LETTER_DIGIT_OR_SIGN),
    ))
}

/// `(value, rows)` pairs from a two-column query; rows that are not a text and a count are
/// skipped.
pub fn parse_value_counts(rows: &[Vec<Option<String>>]) -> Vec<(String, u64)> {
    rows.iter()
        .filter_map(|r| {
            let v = r.first()?.clone()?;
            Some((v, int(r.get(1))?.max(0) as u64))
        })
        .collect()
}

/// Whether a column may be read as a grain column: two to four values, each at most
/// [`GRAIN_MAX_LENGTH`] characters, and a name that is not personal data.
pub fn may_be_grain(name: &str, c: &ColumnCounts) -> bool {
    (2..=4).contains(&c.distinct)
        && c.max_length.is_some_and(|l| l <= GRAIN_MAX_LENGTH)
        && pii::classify_name(name).is_none()
}

/// Per value of a grain column (`col`, quoted): its rows and each of `others`' filled rows.
/// `others`: `(name, data_type)` of the table's other columns, at most [`MAX_GRAIN_OTHERS`].
pub fn grain_sql(
    flavor: Flavor,
    owner: &str,
    table: &str,
    col: &str,
    others: &[(String, String)],
) -> Result<String, String> {
    let x = as_text(flavor, col);
    let mut select = vec![x.clone(), count(flavor, "*")];
    for (name, ty) in others.iter().take(MAX_GRAIN_OTHERS) {
        let o = ident(flavor, name)?;
        // A LOB or other type `COUNT` refuses is counted through `IS NOT NULL`.
        select.push(match family(flavor, ty) {
            Family::Other | Family::Uncountable => count_if(flavor, &format!("{o} IS NOT NULL")),
            _ => count(flavor, &o),
        });
    }
    Ok(format!(
        "SELECT {} FROM {} WHERE {col} IS NOT NULL AND {} <= {GRAIN_MAX_LENGTH} GROUP BY {x}",
        select.join(", "),
        table_ref(flavor, owner, table)?,
        length(flavor, &x),
    ))
}

/// One value of a grain column: the value, its rows, and each other column's filled rows.
pub type GrainCounts = (String, u64, Vec<(String, u64)>);

/// `(value, rows, [(other column, filled rows)])` from [`grain_sql`].
pub fn parse_grain(others: &[(String, String)], rows: &[Vec<Option<String>>]) -> Vec<GrainCounts> {
    let others: Vec<&String> = others.iter().take(MAX_GRAIN_OTHERS).map(|o| &o.0).collect();
    rows.iter()
        .filter(|r| r.len() == 2 + others.len())
        .filter_map(|r| {
            let v = r[0].clone()?;
            let n = int(r.get(1))?.max(0) as u64;
            let filled = others
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    (
                        (*name).clone(),
                        int(r.get(2 + i)).unwrap_or(0).max(0) as u64,
                    )
                })
                .collect();
            Some((v, n, filled))
        })
        .collect()
}

/// The exact check of two columns proposed as twins by their signatures: `small`'s distinct
/// non-blank values, and how many of them are among `large`'s. `(owner, table, quoted column)`.
pub fn shared_values_sql(
    flavor: Flavor,
    small: (&str, &str, &str),
    large: (&str, &str, &str),
) -> Result<String, String> {
    let side = |(owner, table, col): (&str, &str, &str)| -> Result<String, String> {
        let v = trim(flavor, &as_text(flavor, col));
        let non_blank = match flavor {
            Flavor::Oracle => format!("{v} IS NOT NULL"),
            _ => format!("{v} <> ''"),
        };
        Ok(format!(
            "SELECT DISTINCT {v} AS k FROM {} WHERE {col} IS NOT NULL AND {non_blank}",
            table_ref(flavor, owner, table)?
        ))
    };
    // A LEFT JOIN fills a missing row with the type's default in ClickHouse unless told not to.
    let settings = match flavor {
        Flavor::ClickHouse => " SETTINGS join_use_nulls = 1",
        _ => "",
    };
    Ok(format!(
        "SELECT {}, SUM(CASE WHEN p.k IS NULL THEN 0 ELSE 1 END) FROM ({}) c LEFT JOIN ({}) p \
         ON c.k = p.k{settings}",
        count(flavor, "*"),
        side(small)?,
        side(large)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cols() -> Vec<Value> {
        vec![
            json!({"name": "rtype", "data_type": "character varying"}),
            json!({"name": "sname", "data_type": "text"}),
            json!({"name": "enroll", "data_type": "integer"}),
            json!({"name": "doc", "data_type": "jsonb"}),
        ]
    }

    #[test]
    fn only_text_columns_are_read() {
        let t = text_columns(Flavor::Postgres, &cols());
        assert_eq!(
            t,
            vec![
                ("rtype".to_string(), "\"rtype\"".to_string()),
                ("sname".to_string(), "\"sname\"".to_string())
            ]
        );
    }

    #[test]
    fn counts_are_one_aggregate_row_per_table() {
        let t = text_columns(Flavor::Postgres, &cols());
        let sql = counts_sql(Flavor::Postgres, "public", "satscores", &t).unwrap();
        assert!(
            sql.starts_with("SELECT COUNT(*), COUNT(\"rtype\"), COUNT(DISTINCT \"rtype\"::text)")
        );
        assert!(sql.ends_with("FROM \"public\".\"satscores\""), "{sql}");
        assert!(sql.contains("TRIM(\"sname\"::text) = ''"));
        let oracle = counts_sql(Flavor::Oracle, "S", "T", &[("C".into(), "\"C\"".into())]).unwrap();
        assert!(oracle.contains("TRIM(\"C\") IS NULL"), "{oracle}");
        let mssql =
            counts_sql(Flavor::SqlServer, "dbo", "t", &[("c".into(), "[c]".into())]).unwrap();
        assert!(
            mssql.contains("COUNT_BIG(*)") && !mssql.contains("TRIM"),
            "{mssql}"
        );
        let row: Vec<Option<String>> = ["10", "9", "3", "1", "2", "1", "8", "8", "0", "0"]
            .iter()
            .map(|s| Some(s.to_string()))
            .chain([None])
            .collect();
        let (rows, c) = parse_counts(2, &row).unwrap();
        assert_eq!(rows, 10);
        assert_eq!(
            c[0],
            ColumnCounts {
                non_null: 9,
                distinct: 3,
                empty: 1,
                blank_spaces: 2,
                max_length: Some(1)
            }
        );
        assert_eq!(c[1].max_length, None);
        assert!(parse_counts(3, &row).is_none());
    }

    #[test]
    fn formats_and_placeholders_need_a_pattern_match() {
        for f in [
            Flavor::Postgres,
            Flavor::Oracle,
            Flavor::ClickHouse,
            Flavor::DuckDb,
        ] {
            let q = formats_sql(f, "s", "t", "\"c\"").unwrap();
            assert!(q.contains("SELECT DISTINCT") && !q.contains('\\'), "{q}");
            let p = placeholders_sql(f, "s", "t", "\"c\"").unwrap();
            assert!(p.contains("'n/a'") && p.contains("GROUP BY v"), "{p}");
        }
        assert!(formats_sql(Flavor::SqlServer, "s", "t", "[c]").is_none());
        assert!(placeholders_sql(Flavor::Informix, "s", "t", "\"c\"").is_none());
        assert!(
            formats_sql(Flavor::ClickHouse, "s", "t", "`c`")
                .unwrap()
                .contains("match(v, '^-?[0-9]+$')")
        );
        let row: Vec<Option<String>> = ["12", "10", "11", "0", "0", "1", "2", "0"]
            .iter()
            .map(|s| Some(s.to_string()))
            .collect();
        assert_eq!(parse_formats(&row), Some([12, 10, 11, 0, 0, 1, 2, 0]));
        let shared = shared_values_sql(
            Flavor::ClickHouse,
            ("s", "frpm", "`School Type`"),
            ("s", "schools", "`SOCType`"),
        )
        .unwrap();
        assert!(
            shared.contains("LEFT JOIN") && shared.ends_with("SETTINGS join_use_nulls = 1"),
            "{shared}"
        );
        assert_eq!(
            parse_value_counts(&[
                vec![Some("-".into()), Some("125".into())],
                vec![None, Some("3".into())]
            ]),
            vec![("-".to_string(), 125)]
        );
    }

    #[test]
    fn grain_reads_only_short_code_columns_and_counts_the_others() {
        let short = ColumnCounts {
            distinct: 2,
            max_length: Some(1),
            ..Default::default()
        };
        assert!(may_be_grain("rtype", &short));
        assert!(!may_be_grain(
            "rtype",
            &ColumnCounts {
                max_length: Some(12),
                ..short
            }
        ));
        assert!(!may_be_grain(
            "rtype",
            &ColumnCounts {
                distinct: 9,
                ..short
            }
        ));
        assert!(!may_be_grain("passport", &short), "personal data");
        let others = vec![
            ("sname".to_string(), "text".to_string()),
            ("doc".to_string(), "jsonb".to_string()),
        ];
        let sql = grain_sql(
            Flavor::Postgres,
            "public",
            "satscores",
            "\"rtype\"",
            &others,
        )
        .unwrap();
        assert!(
            sql.contains("COUNT(\"sname\")")
                && sql.contains("COUNT(CASE WHEN \"doc\" IS NOT NULL THEN 1 END)")
                && sql.contains("LENGTH(\"rtype\"::text) <= 3"),
            "{sql}"
        );
        let rows = vec![
            vec![
                Some("D".into()),
                Some("520".into()),
                Some("0".into()),
                Some("520".into()),
            ],
            vec![
                Some("S".into()),
                Some("1700".into()),
                Some("1690".into()),
                Some("0".into()),
            ],
        ];
        let g = parse_grain(&others, &rows);
        assert_eq!(g[0].0, "D");
        assert_eq!(g[0].2[0], ("sname".to_string(), 0));
        assert_eq!(g[1].2[0], ("sname".to_string(), 1690));
    }
}
