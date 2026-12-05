//! RFC 0277 (follow-up of RFC 0275): MySQL's reference. `reference/functions-8.4.txt` is the
//! function names a MySQL 8.4 server lists in its own help tables (`mysql.help_topic`, the
//! function and comparison categories); the live test `the_checked_in_function_list_is_the_servers`
//! compares it and, with `EKOS_DIALECT_REFERENCE_UPDATE=1`, rewrites it.
//!
//! MySQL's documentation is Oracle's copyright: the entries are our own words, and each cites the
//! official page by URL (<https://dev.mysql.com/doc/refman/8.4/en/>). Nothing is copied from it.

use ekos_sql_dialect_sdk::{DialectReference, RefEntry};

const DATETIME: &str = "https://dev.mysql.com/doc/refman/8.4/en/date-and-time-functions.html";
const STRING: &str = "https://dev.mysql.com/doc/refman/8.4/en/string-functions.html";
const COMPARE: &str = "https://dev.mysql.com/doc/refman/8.4/en/string-comparison-functions.html";
const FLOW: &str = "https://dev.mysql.com/doc/refman/8.4/en/flow-control-functions.html";
const AGG: &str = "https://dev.mysql.com/doc/refman/8.4/en/aggregate-functions.html";
const CAST: &str = "https://dev.mysql.com/doc/refman/8.4/en/cast-functions.html";
const ARITH: &str = "https://dev.mysql.com/doc/refman/8.4/en/arithmetic-functions.html";
const MATH: &str = "https://dev.mysql.com/doc/refman/8.4/en/mathematical-functions.html";
const JSON: &str = "https://dev.mysql.com/doc/refman/8.4/en/json-search-functions.html";
const REGEXP: &str = "https://dev.mysql.com/doc/refman/8.4/en/regexp.html";
const JOIN: &str = "https://dev.mysql.com/doc/refman/8.4/en/join.html";
const WINDOW: &str = "https://dev.mysql.com/doc/refman/8.4/en/window-function-descriptions.html";
const EXISTS: &str =
    "https://dev.mysql.com/doc/refman/8.4/en/exists-and-not-exists-subqueries.html";
const UNION: &str = "https://dev.mysql.com/doc/refman/8.4/en/union.html";

pub const ENTRIES: &[RefEntry] = &[
    RefEntry {
        id: "mysql.date.part",
        topic: "date",
        write: "YEAR(d), MONTH(d), DAY(d), or EXTRACT(YEAR FROM d)",
        meaning: "a field of a date or datetime as a number",
        instead_of: &["strftime", "date_part", "datepart"],
        example: "SELECT YEAR('2024-05-01'), EXTRACT(MONTH FROM DATE '2024-05-01')",
        url: DATETIME,
    },
    RefEntry {
        id: "mysql.date.diff",
        topic: "date",
        write: "DATEDIFF(later, earlier) in days; TIMESTAMPDIFF(MONTH, earlier, later) for another unit",
        meaning: "the distance between two dates; DATEDIFF takes the later date first and ignores the time of day",
        instead_of: &["julianday", "date_diff", "age", "months_between"],
        example: "SELECT DATEDIFF('2024-05-11', '2024-05-01'), TIMESTAMPDIFF(MONTH, '2024-01-15', '2024-05-01')",
        url: DATETIME,
    },
    RefEntry {
        id: "mysql.date.add",
        topic: "date",
        write: "DATE_ADD(d, INTERVAL 1 MONTH), d + INTERVAL 7 DAY, d - INTERVAL n DAY",
        meaning: "date arithmetic with a unit keyword after INTERVAL (no quotes around the amount and unit)",
        instead_of: &["dateadd", "add_months"],
        example: "SELECT DATE_ADD('2024-01-31', INTERVAL 1 MONTH), DATE '2024-01-01' + INTERVAL 7 DAY",
        url: DATETIME,
    },
    RefEntry {
        id: "mysql.date.format",
        topic: "date",
        write: "DATE_FORMAT(d, '%Y-%m-%d'); STR_TO_DATE(text, '%d/%m/%Y')",
        meaning: "dates to text and back by a %-template (%Y year, %m month, %d day, %H hour, %i minute)",
        instead_of: &[
            "to_char",
            "to_date",
            "to_timestamp",
            "format_date",
            "parse_date",
        ],
        example: "SELECT DATE_FORMAT('2024-05-01', '%Y-%m'), STR_TO_DATE('01/05/2024', '%d/%m/%Y')",
        url: DATETIME,
    },
    RefEntry {
        id: "mysql.date.trunc",
        topic: "date",
        write: "DATE(ts) for the day; DATE_FORMAT(d, '%Y-%m-01') for the month's first day",
        meaning: "a date cut down to a coarser unit",
        instead_of: &["date_trunc"],
        example: "SELECT DATE('2024-05-17 10:30:00'), DATE_FORMAT('2024-05-17', '%Y-%m-01')",
        url: DATETIME,
    },
    RefEntry {
        id: "mysql.string.concat",
        topic: "string",
        write: "CONCAT(a, b, …) or CONCAT_WS(', ', a, b)",
        meaning: "text joined end to end; a || b means a OR b in the default SQL mode, and CONCAT is NULL when any part is",
        instead_of: &[],
        example: "SELECT CONCAT('a', '-', 'b'), CONCAT_WS(', ', 'x', NULL, 'y')",
        url: STRING,
    },
    RefEntry {
        id: "mysql.string.position",
        topic: "string",
        write: "LOCATE(part, s) or INSTR(s, part); SUBSTRING_INDEX(s, ',', 1) for the text before the first comma",
        meaning: "where a part occurs (1-based, 0 when absent), and a field of a delimited text",
        instead_of: &["charindex", "strpos", "split_part"],
        example: "SELECT LOCATE('b', 'abc'), INSTR('abc', 'c'), SUBSTRING_INDEX('a,b,c', ',', 2)",
        url: STRING,
    },
    RefEntry {
        id: "mysql.string.length",
        topic: "string",
        write: "CHAR_LENGTH(s)",
        meaning: "the length in characters; LENGTH(s) counts bytes, so it differs for accented text",
        instead_of: &["len"],
        example: "SELECT CHAR_LENGTH('café'), LENGTH('café')",
        url: STRING,
    },
    RefEntry {
        id: "mysql.string.ilike",
        topic: "string",
        write: "a LIKE b (case-insensitive under the usual _ci collations), or LOWER(a) LIKE LOWER(b) to be sure",
        meaning: "a pattern match that ignores case; there is no ILIKE",
        instead_of: &["keyword:ilike"],
        example: "SELECT 'Apple' LIKE 'ap%', LOWER('Apple') LIKE LOWER('AP%')",
        url: COMPARE,
    },
    RefEntry {
        id: "mysql.aggregate.string",
        topic: "aggregate",
        write: "GROUP_CONCAT(x ORDER BY x SEPARATOR ', ')",
        meaning: "a group's values as one text; the result is cut at group_concat_max_len (1024 bytes by default)",
        instead_of: &["string_agg", "listagg", "array_agg"],
        example: "SELECT GROUP_CONCAT(x ORDER BY x SEPARATOR ', ') FROM (SELECT 'b' AS x UNION ALL SELECT 'a') t",
        url: AGG,
    },
    RefEntry {
        id: "mysql.null.default",
        topic: "null",
        write: "IFNULL(a, b) or COALESCE(a, b, …)",
        meaning: "the first value that is not NULL; ISNULL(x) takes one argument and returns 1 or 0",
        instead_of: &["nvl", "nvl2"],
        example: "SELECT IFNULL(NULL, 'x'), COALESCE(NULL, NULL, 3), ISNULL(NULL)",
        url: FLOW,
    },
    RefEntry {
        id: "mysql.cond.if",
        topic: "conditional",
        write: "IF(cond, a, b) or CASE WHEN cond THEN a ELSE b END",
        meaning: "a value chosen by a condition; a comparison is itself 1 or 0, so SUM(x > 1) counts rows",
        instead_of: &["iif", "decode"],
        example: "SELECT IF(2 > 1, 'yes', 'no'), SUM(x > 1) FROM (SELECT 1 AS x UNION ALL SELECT 2) t",
        url: FLOW,
    },
    RefEntry {
        id: "mysql.cast.types",
        topic: "cast",
        write: "CAST(x AS SIGNED), CAST(x AS DECIMAL(10,2)), CAST(x AS DOUBLE), CAST(x AS CHAR), CAST(x AS DATE)",
        meaning: "conversion; CAST accepts SIGNED / UNSIGNED, not INT or INTEGER, and CHAR, not TEXT or VARCHAR",
        instead_of: &["to_number", "try_cast"],
        example: "SELECT CAST('12' AS SIGNED), CAST('1.5' AS DECIMAL(10,2)), CAST(3 AS CHAR), CAST('2024-05-01' AS DATE)",
        url: CAST,
    },
    RefEntry {
        id: "mysql.division.integer",
        topic: "division",
        write: "a / b gives a decimal; a DIV b drops the fraction; TRUNCATE(x, 0)",
        meaning: "division never truncates; division by zero gives NULL",
        instead_of: &["trunc"],
        example: "SELECT 7 / 2, 7 DIV 2, TRUNCATE(7.9, 0), 1 / 0",
        url: ARITH,
    },
    RefEntry {
        id: "mysql.round.half",
        topic: "round",
        write: "ROUND(CAST(x AS DECIMAL(20,6)), 2)",
        meaning: "ROUND takes halves away from zero for exact numbers; for a DOUBLE it follows the C library (usually to the even neighbour)",
        instead_of: &[],
        example: "SELECT ROUND(2.5), ROUND(CAST(2.5E0 AS DECIMAL(20,6)), 0)",
        url: MATH,
    },
    RefEntry {
        id: "mysql.regexp.match",
        topic: "string",
        write: "REGEXP_LIKE(s, 'pattern') or s REGEXP 'pattern'",
        meaning: "a regular-expression test (ICU syntax, case-insensitive under a _ci collation)",
        instead_of: &["regexp_matches"],
        example: "SELECT REGEXP_LIKE('abc123', '[0-9]+$'), 'abc' REGEXP '^a'",
        url: REGEXP,
    },
    RefEntry {
        id: "mysql.json.extract",
        topic: "json",
        write: "doc->>'$.a.b' (text), JSON_UNQUOTE(JSON_EXTRACT(doc, '$.a')), JSON_VALUE(doc, '$.a')",
        meaning: "a member of a JSON document by a $-path; JSON_EXTRACT alone keeps the quotes of a string",
        instead_of: &[
            "json_extract_path",
            "json_extract_path_text",
            "jsonb_extract_path_text",
        ],
        example: "SELECT JSON_UNQUOTE(JSON_EXTRACT('{\"a\": \"x\"}', '$.a')), JSON_VALUE('{\"a\": 2}', '$.a')",
        url: JSON,
    },
    RefEntry {
        id: "mysql.join.full",
        topic: "join",
        write: "SELECT … FROM a LEFT JOIN b ON … UNION SELECT … FROM a RIGHT JOIN b ON …",
        meaning: "there is no FULL OUTER JOIN; the union of the two one-sided joins gives it",
        instead_of: &[],
        example: "SELECT a.k, b.k FROM (SELECT 1 AS k) a LEFT JOIN (SELECT 2 AS k) b ON a.k = b.k UNION SELECT a.k, b.k FROM (SELECT 1 AS k) a RIGHT JOIN (SELECT 2 AS k) b ON a.k = b.k",
        url: JOIN,
    },
    // Query shapes (topic `pattern`), chosen per question by `ekos_sqlgen::patterns` (RFC 0276).
    RefEntry {
        id: "mysql.pattern.ties",
        topic: "pattern",
        write: "WHERE x = (SELECT MAX(x) FROM …), or RANK() OVER (ORDER BY x DESC) = 1 in a derived table",
        meaning: "every row sharing the top value; LIMIT 1 keeps only one of them, and MySQL has no WITH TIES",
        instead_of: &[],
        example: "SELECT n FROM (SELECT n, RANK() OVER (ORDER BY x DESC) AS r FROM (SELECT 'a' AS n, 3 AS x UNION ALL SELECT 'b', 3 UNION ALL SELECT 'c', 1) t) s WHERE r = 1",
        url: WINDOW,
    },
    RefEntry {
        id: "mysql.pattern.second",
        topic: "pattern",
        write: "WHERE x = (SELECT MAX(x) FROM t WHERE x < (SELECT MAX(x) FROM t)), or DENSE_RANK() OVER (ORDER BY x DESC) = 2",
        meaning: "the second highest value is the best one strictly below the highest; every row holding it",
        instead_of: &[],
        example: "SELECT n FROM (SELECT n, DENSE_RANK() OVER (ORDER BY x DESC) AS r FROM (SELECT 'a' AS n, 3 AS x UNION ALL SELECT 'b', 2 UNION ALL SELECT 'c', 2) t) s WHERE r = 2",
        url: WINDOW,
    },
    RefEntry {
        id: "mysql.pattern.cohort",
        topic: "pattern",
        write: "FROM cohort c LEFT JOIN facts f ON … GROUP BY c.id, then COALESCE(cnt, 0); divide by COUNT(DISTINCT c.id)",
        meaning: "an average or share over a cohort counts every member, also those with no matching rows",
        instead_of: &[],
        example: "SELECT 1.0 * COUNT(f.cid) / COUNT(DISTINCT c.id) FROM (SELECT 1 AS id UNION ALL SELECT 2) c LEFT JOIN (SELECT 1 AS cid UNION ALL SELECT 1) f ON f.cid = c.id",
        url: EXISTS,
    },
    RefEntry {
        id: "mysql.pattern.ratio",
        topic: "pattern",
        write: "100.0 * SUM(cond) / NULLIF(COUNT(*), 0)",
        meaning: "a percentage as a decimal; a condition counts as 1 or 0, and an empty group gives NULL",
        instead_of: &[],
        example: "SELECT 100.0 * SUM(x > 1) / NULLIF(COUNT(*), 0) FROM (SELECT 1 AS x UNION ALL SELECT 2 UNION ALL SELECT 3) t",
        url: AGG,
    },
    RefEntry {
        id: "mysql.pattern.absent",
        topic: "pattern",
        write: "WHERE NOT EXISTS (SELECT 1 FROM t o WHERE o.key = t.key AND o.period = …)",
        meaning: "rows whose key does not appear in another period or set; NOT IN is empty when the list holds a NULL",
        instead_of: &[],
        example: "SELECT name FROM (SELECT 'A' AS name, 2017 AS y UNION ALL SELECT 'B', 2017) r WHERE NOT EXISTS (SELECT 1 FROM (SELECT 'A' AS name, 2000 AS y) o WHERE o.name = r.name)",
        url: EXISTS,
    },
    RefEntry {
        id: "mysql.pattern.unpivot",
        topic: "pattern",
        write: "SELECT id, c_1 AS v FROM t UNION ALL SELECT id, c_2 FROM t UNION ALL …",
        meaning: "numbered columns of one kind turned into rows, so a value can be joined or counted once per row",
        instead_of: &[],
        example: "SELECT id, p_1 AS v FROM (SELECT 1 AS id, 7 AS p_1, 8 AS p_2) t UNION ALL SELECT id, p_2 FROM (SELECT 1 AS id, 7 AS p_1, 8 AS p_2) t",
        url: UNION,
    },
];

pub const REFERENCE: DialectReference = DialectReference {
    engine: "MySQL",
    version: VERSION,
    functions: include_str!("../reference/functions-8.4.txt"),
    entries: ENTRIES,
};

/// The version `functions-8.4.txt` was read from (the BIRD MySQL suite's server, RFC 0272).
pub const VERSION: &str = "8.4";
