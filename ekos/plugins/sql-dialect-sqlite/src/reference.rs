//! RFC 0275: SQLite's reference. `functions.txt` is read from the engine EKOS runs
//! (`pragma_function_list` of the bundled SQLite, plus the math functions of
//! <https://www.sqlite.org/lang_mathfunc.html>, which the benchmark registers); the test
//! `the_checked_in_function_list_is_the_engines` regenerates it with
//! `EKOS_DIALECT_REFERENCE_UPDATE=1`. Entries are our own words with the official page's URL.

use ekos_sql_dialect_sdk::{DialectReference, RefEntry};

const DATE: &str = "https://www.sqlite.org/lang_datefunc.html";
const CORE: &str = "https://www.sqlite.org/lang_corefunc.html";
const AGG: &str = "https://www.sqlite.org/lang_aggfunc.html";
const EXPR: &str = "https://www.sqlite.org/lang_expr.html";
const MATH: &str = "https://www.sqlite.org/lang_mathfunc.html";
const SELECT: &str = "https://www.sqlite.org/lang_select.html";

pub const ENTRIES: &[RefEntry] = &[
    RefEntry {
        id: "sqlite.date.part",
        topic: "date",
        write: "strftime('%Y', col) (also '%m', '%d', '%H'); CAST(strftime('%Y', col) AS INTEGER) for a number",
        meaning: "a part of a date stored as text; strftime returns text",
        instead_of: &[
            "year",
            "month",
            "day",
            "extract",
            "date_part",
            "datepart",
            "to_char",
            "date_format",
            "dayofweek",
            "weekday",
            "quarter",
        ],
        example: "SELECT strftime('%Y', '2024-05-01'), CAST(strftime('%m', '2024-05-01') AS INTEGER)",
        url: DATE,
    },
    RefEntry {
        id: "sqlite.date.diff",
        topic: "date",
        write: "julianday(b) - julianday(a)",
        meaning: "days between two dates (a real number); multiply by 24 for hours",
        instead_of: &[
            "datediff",
            "timestampdiff",
            "date_diff",
            "age",
            "months_between",
        ],
        example: "SELECT julianday('2024-05-11') - julianday('2024-05-01')",
        url: DATE,
    },
    RefEntry {
        id: "sqlite.date.now",
        topic: "date",
        write: "date('now') or datetime('now')",
        meaning: "today's date or the current time, UTC, as text",
        instead_of: &[
            "now",
            "curdate",
            "getdate",
            "sysdate",
            "today",
            "systimestamp",
        ],
        example: "SELECT date('now'), datetime('now')",
        url: DATE,
    },
    RefEntry {
        id: "sqlite.date.add",
        topic: "date",
        write: "date(col, '+1 month') (modifiers: '+N days', '-N years', 'start of month')",
        meaning: "date arithmetic through modifiers; there is no INTERVAL",
        instead_of: &[
            "date_add",
            "dateadd",
            "adddate",
            "date_sub",
            "subdate",
            "add_months",
            "keyword:interval",
        ],
        example: "SELECT date('2024-01-31', '+1 month'), date('2024-05-17', 'start of month')",
        url: DATE,
    },
    RefEntry {
        id: "sqlite.date.trunc",
        topic: "date",
        write: "strftime('%Y-%m', col) or date(col, 'start of month')",
        meaning: "a date cut to its month or year, as text",
        instead_of: &["date_trunc", "trunc_date"],
        example: "SELECT strftime('%Y-%m', '2024-05-17'), date('2024-05-17', 'start of year')",
        url: DATE,
    },
    RefEntry {
        id: "sqlite.division.real",
        topic: "division",
        write: "CAST(x AS REAL) / y, or 100.0 * x / y for a percentage",
        meaning: "/ between two integers truncates (7 / 2 = 3); make one side real first",
        instead_of: &[],
        example: "SELECT 7 / 2, CAST(7 AS REAL) / 2, 100.0 * 1 / 3",
        url: EXPR,
    },
    RefEntry {
        id: "sqlite.string.position",
        topic: "string",
        write: "instr(s, sub)",
        meaning: "1-based position of sub in s, 0 when absent",
        instead_of: &["locate", "charindex", "position", "strpos"],
        example: "SELECT instr('alpha,beta', ',')",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.string.slice",
        topic: "string",
        write: "substr(s, start, length); substr(s, -n) for the last n characters",
        meaning: "part of a text, 1-based; a negative start counts from the end",
        instead_of: &["left", "right", "mid"],
        example: "SELECT substr('2024-05-01', 1, 4), substr('2024-05-01', -2)",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.string.case",
        topic: "string",
        write: "lower(s), upper(s); a = b COLLATE NOCASE for a case-blind match",
        meaning: "= compares case; LIKE ignores ASCII case",
        instead_of: &["lcase", "ucase", "keyword:ilike"],
        example: "SELECT lower('ABC'), 'abc' = 'ABC' COLLATE NOCASE",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.string.length",
        topic: "string",
        write: "length(s)",
        meaning: "characters in a text (bytes for a blob)",
        instead_of: &["len", "char_length", "character_length", "datalength"],
        example: "SELECT length('héllo')",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.string.pad",
        topic: "string",
        write: "substr('0000' || s, -4)",
        meaning: "left-pad by concatenating and taking the tail; there is no lpad",
        instead_of: &["lpad", "rpad"],
        example: "SELECT substr('0000' || 7, -4)",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.null.coalesce",
        topic: "null",
        write: "coalesce(a, b) or ifnull(a, b)",
        meaning: "the first non-NULL argument",
        instead_of: &["isnull", "nvl", "nvl2"],
        example: "SELECT coalesce(NULL, 1), ifnull(NULL, 2)",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.cond.iif",
        topic: "conditional",
        write: "iif(cond, a, b) or CASE WHEN cond THEN a ELSE b END",
        meaning: "a value chosen by a condition",
        instead_of: &["decode"],
        example: "SELECT iif(1 > 0, 'yes', 'no')",
        url: CORE,
    },
    RefEntry {
        id: "sqlite.cast.types",
        topic: "cast",
        write: "CAST(x AS INTEGER | REAL | TEXT); dates stay text in the stored format",
        meaning: "conversion; text that does not start with a number converts to 0",
        instead_of: &[
            "to_number",
            "to_date",
            "to_timestamp",
            "convert",
            "str_to_date",
            "parse_date",
        ],
        example: "SELECT CAST('12.5' AS REAL), CAST(3.9 AS INTEGER), CAST(5 AS TEXT)",
        url: EXPR,
    },
    RefEntry {
        id: "sqlite.agg.concat",
        topic: "aggregate",
        write: "group_concat(x, ',')",
        meaning: "the group's values joined into one text",
        instead_of: &["listagg", "array_agg", "collect_list"],
        example: "SELECT group_concat(v, ',') FROM (SELECT 'a' AS v UNION ALL SELECT 'b')",
        url: AGG,
    },
    RefEntry {
        id: "sqlite.agg.median",
        topic: "aggregate",
        write: "SELECT x FROM t ORDER BY x LIMIT 1 OFFSET (SELECT (COUNT(*) - 1) / 2 FROM t)",
        meaning: "a median by ordering; there is no median or percentile aggregate",
        instead_of: &[
            "median",
            "percentile_cont",
            "percentile_disc",
            "approx_percentile",
        ],
        example: "WITH t(x) AS (VALUES (1), (5), (3)) SELECT x FROM t ORDER BY x LIMIT 1 OFFSET (SELECT (COUNT(*) - 1) / 2 FROM t)",
        url: SELECT,
    },
    RefEntry {
        id: "sqlite.agg.stddev",
        topic: "aggregate",
        write: "sqrt(avg(x * x) - avg(x) * avg(x))",
        meaning: "population standard deviation from averages; there is no stddev aggregate",
        instead_of: &[
            "stddev",
            "stdev",
            "stddev_pop",
            "stddev_samp",
            "variance",
            "var_pop",
            "var_samp",
        ],
        example: "WITH t(x) AS (VALUES (2.0), (4.0)) SELECT sqrt(avg(x * x) - avg(x) * avg(x)) FROM t",
        url: MATH,
    },
    RefEntry {
        id: "sqlite.null.order",
        topic: "null",
        write: "ORDER BY col DESC NULLS LAST, or WHERE col IS NOT NULL before ORDER BY … LIMIT",
        meaning: "NULL is the smallest value: first ascending, last descending",
        instead_of: &[],
        example: "WITH t(x) AS (VALUES (NULL), (2)) SELECT x FROM t ORDER BY x ASC NULLS LAST LIMIT 1",
        url: SELECT,
    },
];

pub const REFERENCE: DialectReference = DialectReference {
    engine: "SQLite",
    version: VERSION,
    functions: include_str!("../reference/functions.txt"),
    entries: ENTRIES,
};

/// The SQLite version `functions.txt` was read from; the test keeps it equal to the file's header.
pub const VERSION: &str = "3.54";
