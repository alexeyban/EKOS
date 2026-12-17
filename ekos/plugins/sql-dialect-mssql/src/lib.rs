//! MSSQL (T-SQL) `SqlDialectParser` (RFC 0039, extending RFC 0031's pattern).
//!
//! Wraps `sqlparser::dialect::MsSqlDialect` — already available in the pinned
//! `sqlparser = "0.53"` dependency, zero new dependency, and already used internally by
//! `sql_transform_analyzer.rs`'s private `dialect_for` before this crate existed. Written as
//! part of RFC 0039's unification of `SqlAnalyzerPass`/`SqlTransformAnalyzerPass` onto one
//! resolved `SqlDialectParser`: MSSQL was reachable *only* through the private `dialect_for`,
//! never through the shared dialect registry (`sql_dialect_registry.rs`'s
//! `build_dialect_registry()` had no `"mssql"` entry at all) — unifying both passes on the
//! registry without adding this crate first would have silently broken existing `dialect =
//! "mssql"` workspace configs.
//!
//! Registered under three keys in the registry (`"mssql"`, `"tsql"`, `"synapse"`), preserving
//! the exact alias set `sql_transform_analyzer.rs`'s old private `dialect_for` recognized.
//!
//! RFC 0321: [`SqlDialectParser::preprocess`] reads the file as `sqlcmd` does — batches split at
//! `GO` lines — and hands `sqlparser` only what it can hold: each `GO` line becomes `;`, `sqlcmd`
//! command lines and batches of session options (`SET ANSI_NULLS ON`, `USE db`) are blanked, and
//! a batch defining a procedure, function or trigger is blanked because `ekos-tsql` reads it
//! (`TSqlAnalyzerPass`, statement by statement). Line breaks are kept everywhere, so a line number
//! in the preprocessed text is the file's own — the rule RFC 0210 set for Oracle.

use ekos_sql_dialect_sdk::{DialectFacts, RowLimit, SqlDialectParser};
use sqlparser::dialect::{Dialect, MsSqlDialect};

pub struct MsSqlDialectParser {
    name: &'static str,
}

impl MsSqlDialectParser {
    pub const fn new(name: &'static str) -> Self {
        Self { name }
    }
}

impl SqlDialectParser for MsSqlDialectParser {
    fn name(&self) -> &str {
        self.name
    }

    fn sqlparser_dialect(&self) -> Box<dyn Dialect + Send + Sync> {
        Box::new(MsSqlDialect {})
    }

    fn preprocess(&self, sql: &str) -> String {
        preprocess(sql)
    }

    /// RFC 0242/0243: the engine behaviour the text-to-SQL checks consult.
    fn facts(&self) -> DialectFacts {
        DialectFacts {
            integer_division: true,
            nulls_first_ascending: true,
            like_case_insensitive: true,
            row_limit: RowLimit::TopOrFetch,
            identifier_quote: Some('['),
            ..DialectFacts::GENERIC
        }
    }

    /// RFC 0243: how to write correct SQL for this engine.
    fn generation_notes(&self) -> &'static [&'static str] {
        &[
            "Limit rows with SELECT TOP (n) …, or ORDER BY … OFFSET 0 ROWS FETCH NEXT n ROWS ONLY; there is no LIMIT.",
            "/ between two integers truncates: multiply by 1.0 or CAST(x AS DECIMAL(18, 4)) first.",
            "Concatenate with + or CONCAT(), which treats NULL as empty.",
            "Comparison follows the collation, usually case-insensitive; there is no ILIKE.",
            "Quote names with [brackets] or double quotes.",
            "Dates: CAST('2024-01-31' AS date), YEAR(col), DATEADD(day, n, d), DATEDIFF(day, a, b), FORMAT(col, 'yyyy-MM').",
            "NULL sorts first in ascending order.",
            "A condition is not a value: write CASE WHEN … THEN 1 ELSE 0 END to count or select it.",
        ]
    }
}

/// Whether a batch defines a procedure, function or trigger (`ekos-tsql` reads those).
fn defines_routine(batch: &str) -> bool {
    let toks = ekos_tsql::lex::tokens(batch);
    let word = |i: usize| {
        toks.get(i)
            .map(|t| t.text(batch).to_ascii_uppercase())
            .unwrap_or_default()
    };
    let routine = |i: usize| {
        matches!(
            word(i).as_str(),
            "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER"
        )
    };
    match word(0).as_str() {
        "CREATE" if word(1) == "OR" && word(2) == "ALTER" => routine(3),
        "CREATE" | "ALTER" => routine(1),
        _ => false,
    }
}

/// Whether a statement of a batch is handed to `sqlparser`: tables and views (also when an `IF`
/// guards them), and top-level data statements. Session options, variables, `EXEC`, indexes,
/// types and sequences are not.
fn kept(piece: &ekos_tsql::Piece, text: &str) -> bool {
    let second = text
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_ascii_uppercase();
    match piece.head.as_str() {
        "CREATE" => matches!(second.as_str(), "TABLE" | "VIEW" | "OR"),
        // Not `ALTER TABLE t [NO]CHECK CONSTRAINT …` / `ENABLE | DISABLE TRIGGER …`: switches.
        "ALTER" => {
            let upper = text.to_ascii_uppercase();
            second == "TABLE"
                && !upper.contains("CHECK CONSTRAINT")
                && !upper.contains(" TRIGGER ")
                && !upper.contains(" SWITCH ")
        }
        "UPDATE" if second == "STATISTICS" => false,
        "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "SELECT" | "WITH" | "TRUNCATE" => !piece.nested,
        _ => false,
    }
}

/// `src`'s line breaks only.
fn blank(out: &mut String, src: &str) {
    out.extend(src.chars().filter(|c| *c == '\n'));
}

/// RFC 0321: a T-SQL script as `sqlparser` can read it (see the crate documentation).
pub fn preprocess(sql: &str) -> String {
    let script = ekos_tsql::script::read(sql);
    let mut out = String::with_capacity(sql.len());
    for batch in &script.batches {
        // `sqlcmd` lines are not T-SQL: blanked before the batch is read.
        let mut text = String::with_capacity(batch.end - batch.start);
        let mut at = batch.start;
        for c in script
            .commands
            .iter()
            .filter(|c| c.start >= batch.start && c.end <= batch.end)
        {
            text.push_str(&sql[at..c.start]);
            at = c.end;
        }
        text.push_str(&sql[at..batch.end]);
        if defines_routine(&text) {
            blank(&mut out, &text);
        } else {
            let mut at = 0;
            for piece in ekos_tsql::batch_sql(&text) {
                let stmt = &text[piece.start..piece.end];
                if piece.start < at || !kept(&piece, stmt) {
                    continue;
                }
                blank(&mut out, &text[at..piece.start]);
                out.push_str(&ekos_tsql::ddl::rewrite(stmt));
                out.push(';');
                at = piece.end;
            }
            blank(&mut out, &text[at..]);
        }
        if let Some(sep) = batch.separator
            && sql.as_bytes().get(sep.end) == Some(&b'\n')
        {
            // The `GO` line's break, which the separator range leaves out.
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlparser::parser::Parser;

    #[test]
    fn name_reports_the_configured_alias() {
        assert_eq!(MsSqlDialectParser::new("mssql").name(), "mssql");
        assert_eq!(MsSqlDialectParser::new("tsql").name(), "tsql");
        assert_eq!(MsSqlDialectParser::new("synapse").name(), "synapse");
    }

    /// RFC 0321: every form here failed under `MsSqlDialect` (sqlparser 0.53) as written; after
    /// `preprocess` each parses. Measured clause by clause on 2026-12-17.
    #[test]
    fn every_scripted_ddl_form_parses_after_preprocess() {
        let forms = [
            "CREATE TABLE t (a int IDENTITY (1, 1) NOT FOR REPLICATION NOT NULL)",
            "CREATE TABLE t (a uniqueidentifier ROWGUIDCOL NOT NULL)",
            "CREATE TABLE t (a int, b AS (a + 1))",
            "CREATE TABLE t (a int, b AS (a + 1) PERSISTED NOT NULL)",
            "CREATE TABLE t (a int, b AS ISNULL(a, 0))",
            "CREATE TABLE t (a int, CONSTRAINT [PK_t] PRIMARY KEY CLUSTERED ([a] ASC))",
            "CREATE TABLE t (a int) ON [PRIMARY]",
            "CREATE TABLE t (a int) ON [PRIMARY] TEXTIMAGE_ON [PRIMARY]",
            "CREATE TABLE t (a int NOT NULL CONSTRAINT [PK] PRIMARY KEY CLUSTERED)",
            "CREATE TABLE t (a int SPARSE NULL)",
            "CREATE TABLE t (a int DEFAULT (NEXT VALUE FOR [s].[q]))",
            "CREATE TABLE t (a datetime2(7) GENERATED ALWAYS AS ROW START NOT NULL, b datetime2(7) GENERATED ALWAYS AS ROW END NOT NULL, PERIOD FOR SYSTEM_TIME (a, b)) WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = [x].[t_Archive]))",
            "CREATE TABLE t (a int, b xml(CONTENT [x].[y]) NULL)",
            "CREATE TABLE t (a int, b [XML]([x].[y]) NULL)",
            "CREATE TABLE t (a varbinary(max), b [varbinary](MAX))",
            "CREATE TABLE t (a nvarchar(20) MASKED WITH (FUNCTION = 'default()') NULL)",
            "CREATE TABLE t (a int, CONSTRAINT [CK] CHECK (a > 0),\n)",
            "ALTER TABLE [x] WITH CHECK ADD CONSTRAINT [FK] FOREIGN KEY([a]) REFERENCES [y] ([a])",
            "ALTER TABLE [x] ADD CONSTRAINT [PK] PRIMARY KEY CLUSTERED ([a] ASC)",
            "ALTER TABLE [p] ADD CONSTRAINT [FK_a] FOREIGN KEY ([a]) REFERENCES [x] ([a]), CONSTRAINT [FK_b] FOREIGN KEY ([b]) REFERENCES [y] ([b])",
            "CREATE VIEW v WITH SCHEMABINDING AS SELECT a FROM dbo.t",
            "insert titles values ('PC8888', $20.00)",
        ];
        for form in forms {
            let out = preprocess(form);
            assert!(
                Parser::parse_sql(&MsSqlDialect {}, &out).is_ok(),
                "{form}\n  became {out}\n  {:?}",
                Parser::parse_sql(&MsSqlDialect {}, &out).err()
            );
        }
    }

    #[test]
    fn plain_sql_is_unchanged() {
        let sql = "SELECT * FROM t;";
        assert_eq!(MsSqlDialectParser::new("mssql").preprocess(sql), sql);
    }

    /// Statements without semicolons are separated, and what `sqlparser` cannot hold is left out.
    #[test]
    fn statements_are_separated_and_procedural_code_left_out() {
        let src = "set nocount on\nset dateformat mdy\nif exists (select * from sysobjects where name = 't') drop table t\nCREATE TABLE t (a int NOT NULL) ON [PRIMARY]\nIF OBJECT_ID('u') IS NULL\nBEGIN\n  CREATE TABLE u (b int)\nEND\nDECLARE @x int = 1\nINSERT t VALUES (1)\nCHECKPOINT\n";
        let out = preprocess(src);
        assert_eq!(out.lines().count(), src.lines().count(), "{out}");
        let parsed = Parser::parse_sql(&MsSqlDialect {}, &out).expect(&out);
        assert_eq!(parsed.len(), 3, "{parsed:?}");
    }

    /// RFC 0321: batches become statements `sqlparser` reads; routines are left to `ekos-tsql`;
    /// every line keeps its number.
    #[test]
    fn a_script_becomes_statements_with_its_line_numbers() {
        let src = "\u{feff}SET ANSI_NULLS ON\r\nGO\r\n:setvar X 1\r\nCREATE TABLE [dbo].[T] ([id] int NOT NULL)\r\nGO\r\nCREATE PROCEDURE p AS\r\nIF 1 = 1 SELECT 1\r\nGO\r\nCREATE VIEW v AS SELECT id FROM dbo.T\r\nGO\r\n";
        let out = MsSqlDialectParser::new("mssql").preprocess(src);
        assert_eq!(out.lines().count(), src.lines().count(), "{out:?}");
        let line = |s: &str, n: usize| {
            s.lines()
                .nth(n)
                .unwrap_or_default()
                .trim()
                .trim_end_matches(';')
                .to_string()
        };
        assert_eq!(line(&out, 3), line(src, 3), "the table keeps its line");
        assert_eq!(line(&out, 8), line(src, 8), "the view keeps its line");
        assert!(
            !out.contains("PROCEDURE") && !out.contains("ANSI_NULLS") && !out.contains("setvar")
        );
        let parsed = Parser::parse_sql(&MsSqlDialect {}, &out).expect("parses");
        assert_eq!(parsed.len(), 2, "{parsed:?}");
    }

    #[test]
    fn mssql_dialect_parses_create_procedure_with_begin_end_body() {
        let sql = "CREATE PROCEDURE load_active AS BEGIN \
                    SELECT id FROM customers WHERE status = 'active' \
                    END";
        let dialect = MsSqlDialectParser::new("mssql").sqlparser_dialect();
        assert!(
            Parser::parse_sql(&*dialect, sql).is_ok(),
            "MsSqlDialect is expected to parse a CREATE PROCEDURE ... AS BEGIN ... END body"
        );
    }
}
