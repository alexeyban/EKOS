//! MySQL and MariaDB `SqlDialectParser` (RFC 0031, RFC 0323).
//!
//! Wraps `sqlparser::dialect::MySqlDialect`. RFC 0323 brought it to the standard of the Oracle
//! dialect: [`preprocess`] reads the script with `ekos-mysqlpsm` the way the `mysql` client does
//! (`DELIMITER`, executable comments `/*!50100 … */`, backticks, `#` and `-- ` comments), blanks
//! each stored program — `ekos-mysqlpsm` reads those into the procedural IR — and rewrites the DDL
//! forms the grammar lacks, one statement at a time and line for line, so every line number
//! downstream is the file's own. The forms and why each is there: `ekos_mysqlpsm::ddl`.
//!
//! Registered as `mysql` and `mariadb`; they differ only in `/*M! … */` comments, which MariaDB
//! executes and MySQL ignores.

use ekos_sql_dialect_sdk::{DialectFacts, DialectReference, RowLimit, SqlDialectParser};

pub mod reference;
use ekos_mysqlpsm::Flavor;
use sqlparser::dialect::{Dialect, MySqlDialect};

/// The dialect, under one of its two names.
pub struct MySqlDialectParser {
    name: &'static str,
}

impl MySqlDialectParser {
    /// `mysql`.
    pub const MYSQL: Self = Self { name: "mysql" };
    /// `mariadb`.
    pub const MARIADB: Self = Self { name: "mariadb" };

    fn flavor(&self) -> Flavor {
        Flavor::of(self.name)
    }
}

impl SqlDialectParser for MySqlDialectParser {
    fn name(&self) -> &str {
        self.name
    }

    fn sqlparser_dialect(&self) -> Box<dyn Dialect + Send + Sync> {
        Box::new(MySqlDialect {})
    }

    fn preprocess(&self, sql: &str) -> String {
        preprocess(sql, self.flavor())
    }

    /// RFC 0242/0243: the engine behaviour the text-to-SQL checks consult.
    fn facts(&self) -> DialectFacts {
        DialectFacts {
            nulls_first_ascending: true,
            like_case_insensitive: true,
            row_limit: RowLimit::Limit,
            identifier_quote: Some('`'),
            double_quote_is_string: true,
            backtick_identifiers: true,
            ..DialectFacts::GENERIC
        }
    }

    /// RFC 0243: how to write correct SQL for this engine.
    fn generation_notes(&self) -> &'static [&'static str] {
        &[
            "Limit rows with LIMIT n.",
            "/ always gives a decimal; DIV is integer division.",
            "Concatenate with CONCAT(a, b): || means OR in the default mode.",
            "Comparison follows the column's collation, usually case-insensitive; there is no ILIKE.",
            "Quote names with backticks; \"text\" is a string literal in the default mode, not a name.",
            "Dates: DATE('2024-01-31'), YEAR(col), DATE_FORMAT(col, '%Y-%m'), DATEDIFF(a, b) in days.",
            "NULL sorts first in ascending order.",
            "There is no FULL OUTER JOIN: UNION a LEFT JOIN and a RIGHT JOIN.",
        ]
    }

    /// RFC 0277: MySQL 8.4's functions and the sourced forms to write instead of borrowed ones.
    fn reference(&self) -> Option<&'static DialectReference> {
        Some(&reference::REFERENCE)
    }
}

/// The line breaks of `src`, and nothing else.
fn blank(out: &mut String, src: &str) {
    out.extend(src.chars().filter(|c| *c == '\n'));
}

/// RFC 0323: a MySQL script as `sqlparser` can read it (see the crate documentation).
pub fn preprocess(sql: &str, flavor: Flavor) -> String {
    let script = ekos_mysqlpsm::script::read(sql, flavor);
    let text = ekos_mysqlpsm::script::same_length(sql, flavor);
    let mut out = String::with_capacity(sql.len());
    let mut at = 0;
    for u in &script.units {
        blank(&mut out, &text[at..u.code]);
        let stmt = &text[u.code..u.end];
        if ekos_mysqlpsm::defines_routine(stmt, flavor)
            || ekos_mysqlpsm::ddl::is_dump_control(stmt, flavor)
        {
            blank(&mut out, stmt);
        } else {
            out.push_str(&ekos_mysqlpsm::ddl::rewrite(stmt, flavor));
            out.push(';');
        }
        at = u.end;
        // The terminator: `;` was written above; a longer custom one keeps only its line breaks.
        if text.as_bytes().get(at) == Some(&b';') {
            at += 1;
        }
    }
    blank(&mut out, &text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_mysql_and_mariadb() {
        assert_eq!(MySqlDialectParser::MYSQL.name(), "mysql");
        assert_eq!(MySqlDialectParser::MARIADB.name(), "mariadb");
    }

    #[test]
    fn preprocess_is_identity_for_plain_statements() {
        let sql = "CREATE TABLE t (id INT);\nSELECT * FROM t;\n";
        assert_eq!(MySqlDialectParser::MYSQL.preprocess(sql), sql);
    }

    #[test]
    fn preprocess_blanks_stored_programs_and_keeps_lines() {
        let sql = "\
DELIMITER $$
CREATE PROCEDURE p()
BEGIN
  SELECT 1$$
END$$
DELIMITER ;
";
        let out = MySqlDialectParser::MYSQL.preprocess(sql);
        assert!(
            !out.contains("DELIMITER") && !out.contains("PROCEDURE"),
            "{out}"
        );
        assert_eq!(out.lines().count(), sql.lines().count());
    }

    #[test]
    fn mysql_dialect_parses_hash_comment_that_generic_dialect_rejects() {
        use sqlparser::dialect::GenericDialect;
        use sqlparser::parser::Parser;

        let sql = "# a mysql-style comment\nCREATE TABLE t (id INT);";

        assert!(
            Parser::parse_sql(&GenericDialect {}, sql).is_err(),
            "GenericDialect is expected to reject a leading '#' comment"
        );

        let dialect = MySqlDialectParser::MYSQL.sqlparser_dialect();
        assert!(
            Parser::parse_sql(&*dialect, sql).is_ok(),
            "MySqlDialect is expected to accept a leading '#' comment"
        );
    }
}
