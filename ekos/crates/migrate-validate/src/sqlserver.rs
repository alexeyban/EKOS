//! RFC 0322 — SQL Server's canonical form (RFC 0155), so reconciliation and tiers V1–V3 compare a
//! SQL Server source with its Iceberg bronze through Trino.
//!
//! An in-tree [`CanonDialect`] passed as `Dialect::Registered(&SQLSERVER)`, the RFC 0255 seam
//! DuckDB uses (RFC 0259): no change to the [`crate::Dialect`] enum.
//!
//! **Every canonical value is UTF-8 `varchar`** with a binary collation
//! (`Latin1_General_100_BIN2_UTF8`, SQL Server 2019 and later): `HASHBYTES` hashes the value's
//! bytes, so an `nvarchar` (UTF-16) would hash differently from Trino's UTF-8, and SQL Server's
//! usual case-insensitive collation would order V2's `min` / `max` differently from Trino's code
//! point order. The separator is `CHAR(31)`, a `varchar`, so a row string stays UTF-8.
//!
//! A `datetime` holds 1/300 s ticks; read through JDBC, as Trino reads it, `.997` is `.997`, while
//! `CAST(datetime AS datetime2(6))` gives `.996667` since SQL Server 2016. The timestamp rule
//! therefore converts a `datetime` / `smalldatetime` (told apart at run time by
//! `SQL_VARIANT_PROPERTY`) to `datetime2(3)` first.
//!
//! Proven by the conformance kit ([`crate::conformance::run`]) against SQL Server 2022 in
//! `ekos-plugin-sqlserver`'s live suite (`EKOS_SQLSERVER_LIVE=1`). The literals are
//! [`SqlServerLiterals`], hand-written.

use crate::conformance::{BUCKET_ROWS, Literals};
use crate::dialect::{CanonDialect, ColumnRule, Dialect};

/// SQL Server's canonical-form rules.
pub struct SqlServerCanon;

/// The one instance: `Dialect::Registered(&SQLSERVER)`.
pub static SQLSERVER: SqlServerCanon = SqlServerCanon;

/// The dialect value for SQL Server.
pub fn dialect() -> Dialect {
    Dialect::Registered(&SQLSERVER)
}

/// The collation that makes a `varchar` UTF-8 and compares it byte by byte.
pub const UTF8_BIN: &str = "Latin1_General_100_BIN2_UTF8";

/// `e` as UTF-8 `varchar(max)` with the binary collation.
fn utf8(e: &str) -> String {
    format!("CAST(({e}) COLLATE {UTF8_BIN} AS VARCHAR(MAX))")
}

/// A `datetime2(6)` of a date-time expression; a `datetime` / `smalldatetime` through
/// `datetime2(3)`, as JDBC (and so Trino) reads it.
fn datetime2_6(c: &str) -> String {
    format!(
        "CAST(CASE WHEN SQL_VARIANT_PROPERTY({c}, 'BaseType') IN ('datetime', 'smalldatetime') \
         THEN CAST({c} AS DATETIME2(3)) ELSE CAST({c} AS DATETIME2(7)) END AS DATETIME2(6))"
    )
}

/// `HH:MM:SS` (`head`, a `CONVERT` style) and six fraction digits of the `datetime2(6)` or
/// `time(6)` expression `t`.
fn with_micros(head: String, t: &str) -> String {
    format!("{head} + N'.' + RIGHT(N'000000' + CAST(DATEPART(MICROSECOND, {t}) AS NVARCHAR(6)), 6)")
}

impl CanonDialect for SqlServerCanon {
    fn name(&self) -> &str {
        "sqlserver"
    }

    fn canon_body(&self, expr: &str, rule: ColumnRule) -> String {
        let c = expr;
        let body = match rule {
            // T-SQL string literals take a backslash literally.
            ColumnRule::Text | ColumnRule::Char | ColumnRule::Inet => {
                format!(
                    "REPLACE(REPLACE(CAST({c} AS NVARCHAR(MAX)), N'\\', N'\\\\'), NCHAR(31), N'\\x1f')"
                )
            }
            ColumnRule::Bool => format!("(CASE WHEN {c} = 1 THEN 't' ELSE 'f' END)"),
            ColumnRule::Int => format!("CAST({c} AS NVARCHAR(40))"),
            // A decimal renders at its own scale with a leading `0`, no exponent, and no
            // negative zero (the type cannot hold one).
            ColumnRule::Decimal(s) => {
                format!("CAST(CAST({c} AS DECIMAL(38, {s})) AS NVARCHAR(50))")
            }
            ColumnRule::TimestampUtc => {
                let t = format!("CAST(SWITCHOFFSET({c}, '+00:00') AS DATETIME2(6))");
                with_micros(format!("CONVERT(NVARCHAR(19), {t}, 126)"), &t)
            }
            ColumnRule::TimestampNaive => {
                let t = datetime2_6(c);
                with_micros(format!("CONVERT(NVARCHAR(19), {t}, 126)"), &t)
            }
            ColumnRule::Date => format!("CONVERT(NVARCHAR(10), CAST({c} AS DATE), 23)"),
            ColumnRule::Time => {
                let t = format!("CAST({c} AS TIME(6))");
                with_micros(format!("CONVERT(NVARCHAR(8), {t}, 108)"), &t)
            }
            ColumnRule::Uuid => format!("LOWER(CONVERT(NVARCHAR(36), {c}))"),
            ColumnRule::Bytes => {
                format!("LOWER(CONVERT(NVARCHAR(MAX), CAST({c} AS VARBINARY(MAX)), 2))")
            }
        };
        utf8(&body)
    }

    /// `HASHBYTES` of the text's UTF-8 bytes, as lowercase hex.
    fn hash_hex_expr(&self, text_expr: &str) -> String {
        format!(
            "LOWER(CONVERT(VARCHAR(64), HASHBYTES('SHA2_256', {}), 2))",
            utf8(text_expr)
        )
    }

    /// Fifteen hex digits behind a `0` are eight bytes, read big-endian as a positive `BIGINT`.
    fn prefix60_expr(&self, hash_expr: &str) -> String {
        format!("CONVERT(BIGINT, CONVERT(VARBINARY(8), '0' + LEFT({hash_expr}, 15), 2))")
    }

    fn quote_ident(&self, name: &str) -> String {
        format!("[{}]", name.replace(']', "]]"))
    }

    fn separator(&self) -> String {
        "CHAR(31)".into()
    }

    /// T-SQL concatenates with `+`; there is no `||`.
    fn join_text(&self, exprs: &[String]) -> String {
        exprs.join(&format!(" + {} + ", self.separator()))
    }

    fn column_digest_expr(&self, column_expr: &str) -> String {
        format!("LEFT({}, 16)", self.hash_hex_expr(column_expr))
    }

    /// The exact sum, as text: the driver renders a scale-0 `decimal` as `….0`.
    fn exact_sum(&self, prefix: &str) -> String {
        format!("CAST(SUM(CAST({prefix} AS DECIMAL(38, 0))) AS VARCHAR(40))")
    }

    fn modulo(&self, a: &str, n: u32) -> String {
        format!("({a} % {n})")
    }

    /// The canonical form is UTF-8 `varchar`: its data length is its byte length.
    fn byte_length(&self, expr: &str) -> String {
        format!("DATALENGTH({})", utf8(expr))
    }
}

/// SQL Server typed literals for the conformance kit, hand-written (never generated by the rules
/// under test).
pub struct SqlServerLiterals;

impl Literals for SqlServerLiterals {
    fn dialect(&self) -> Dialect {
        dialect()
    }

    fn literal(&self, case: &str) -> Option<String> {
        sqlserver_literal(case).map(str::to_string)
    }

    fn unmapped(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "interval_months_and_days",
                "SQL Server has no interval type",
            ),
            ("array_with_null_element", "SQL Server has no array type"),
            ("array_nested", "SQL Server has no array type"),
            ("array_empty", "SQL Server has no array type"),
        ]
    }

    fn text(&self, text: &str) -> Option<String> {
        Some(format!("N'{}'", text.replace('\'', "''")).replace('\u{1f}', "' + NCHAR(31) + N'"))
    }

    fn bucket_rows(&self) -> (String, &'static str, &'static str) {
        (
            format!(
                "(SELECT n AS id, CASE WHEN n % 7 = 0 THEN 'seven' ELSE 'other' END AS txt FROM \
                 (SELECT TOP ({BUCKET_ROWS}) CAST(ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS \
                 BIGINT) AS n FROM sys.all_objects a CROSS JOIN sys.all_objects b) g) t"
            ),
            "id",
            "txt",
        )
    }
}

fn sqlserver_literal(name: &str) -> Option<&'static str> {
    Some(match name {
        "null" => "CAST(NULL AS NVARCHAR(10))",
        "empty_string" => "CAST(N'' AS NVARCHAR(10))",
        // T-SQL literals take a backslash literally.
        "literal_backslash_n" => "N'\\N'",
        "double_backslash" => "N'\\\\'",
        "embedded_unit_separator" => "(N'a' + NCHAR(31) + N'b')",
        "non_ascii" => "N'Ünïcödé'",
        "emoji" => "N'🦀'",
        "newline" => "(N'a' + NCHAR(10) + N'b')",
        // An `nchar(5)` keeps its padding, in SQL Server and in bronze.
        "char_trailing_spaces" => "CAST(N'ab' AS NCHAR(5))",
        "bool_true" => "CAST(1 AS BIT)",
        "bool_false" => "CAST(0 AS BIT)",
        "int_zero" => "CAST(0 AS BIGINT)",
        "int_negative" => "CAST(-42 AS BIGINT)",
        "int_max" => "CAST(9223372036854775807 AS BIGINT)",
        "decimal_trailing_zeros" => "CAST('1.50' AS DECIMAL(18, 2))",
        "decimal_widened" => "CAST('1' AS DECIMAL(18, 0))",
        "decimal_leading_zero" => "CAST('0.05' AS DECIMAL(18, 2))",
        "decimal_negative" => "CAST('-1.50' AS DECIMAL(18, 2))",
        "decimal_negative_zero" => "CAST('-0.00' AS DECIMAL(18, 2))",
        "decimal_large" => "CAST('1234567890123456789012.34' AS DECIMAL(38, 2))",
        "timestamp_utc_whole_second" => {
            "CAST('2026-09-24 12:30:00.000000 +00:00' AS DATETIMEOFFSET(6))"
        }
        "timestamp_utc_microseconds" => {
            "CAST('2026-09-24 14:30:00.123456 +02:00' AS DATETIMEOFFSET(6))"
        }
        "timestamp_naive" => "CAST('1999-12-31 23:59:59.999999' AS DATETIME2(6))",
        "date_pre_1900" => "CAST('1850-06-15' AS DATE)",
        "date_epoch" => "CAST('1970-01-01' AS DATE)",
        "time_microseconds" => "CAST('01:02:03.000004' AS TIME(6))",
        "uuid_uppercase_input" => {
            "CAST('A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11' AS UNIQUEIDENTIFIER)"
        }
        "bytes" => "0x000FFF",
        "bytes_empty" => "CAST(0x AS VARBINARY(10))",
        // `inet` has no SQL Server type; an address is text.
        "inet_v4" => "N'192.168.0.1/32'",
        "inet_v6" => "N'2001:db8::1/128'",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformance::coverage;
    use crate::dialect::{bucket_checksum_query, canon_expr, row_hash_expr};

    #[test]
    fn sqlserver_is_a_registered_dialect() {
        let d = dialect();
        assert_eq!(d.name(), "sqlserver");
        assert_eq!(d, Dialect::Registered(&SQLSERVER));
        assert!(!d.digest_columns());
    }

    #[test]
    fn the_literal_table_is_complete() {
        assert!(
            coverage(&SqlServerLiterals).is_empty(),
            "{:?}",
            coverage(&SqlServerLiterals)
        );
        let mapped = crate::fixtures::cases()
            .iter()
            .filter(|(n, _, _)| SqlServerLiterals.literal(n).is_some())
            .count();
        assert_eq!(mapped, 31);
    }

    #[test]
    fn the_rules_render_in_t_sql() {
        let d = dialect();
        let dec = canon_expr(d, "c", ColumnRule::Decimal(2));
        assert!(
            dec.starts_with("(CASE WHEN [c] IS NULL THEN '\\N' ELSE CAST(("),
            "{dec}"
        );
        assert!(
            dec.contains("COLLATE Latin1_General_100_BIN2_UTF8 AS VARCHAR(MAX))"),
            "{dec}"
        );
        let ts = canon_expr(d, "ts", ColumnRule::TimestampNaive);
        assert!(
            ts.contains("SQL_VARIANT_PROPERTY([ts], 'BaseType')"),
            "{ts}"
        );
        assert!(
            row_hash_expr(d, &["a".into(), "b".into()])
                .contains("HASHBYTES('SHA2_256', CAST((a + CHAR(31) + b) COLLATE")
        );
        let q = bucket_checksum_query(d, "t", "pk", &["a".into()], 16);
        assert!(q.contains("% 16) AS bucket"), "{q}");
        assert!(q.contains("GROUP BY bucket ORDER BY bucket"), "{q}");
    }
}
