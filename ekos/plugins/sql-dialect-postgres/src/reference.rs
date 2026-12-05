//! RFC 0275: PostgreSQL's reference. `reference/functions-14.txt` is the distinct `pg_proc`
//! names of `pg_catalog` read from a PostgreSQL 14 server (BIRD-CRITIC runs 14.12); the live test
//! `the_checked_in_function_list_is_the_servers` compares it and, with
//! `EKOS_DIALECT_REFERENCE_UPDATE=1`, rewrites it. Entries are our own words with the official
//! page's URL (<https://www.postgresql.org/docs/14/>).

use ekos_sql_dialect_sdk::{DialectReference, RefEntry};

const DATETIME: &str = "https://www.postgresql.org/docs/14/functions-datetime.html";
const STRING: &str = "https://www.postgresql.org/docs/14/functions-string.html";
const COND: &str = "https://www.postgresql.org/docs/14/functions-conditional.html";
const AGG: &str = "https://www.postgresql.org/docs/14/functions-aggregate.html";
const FORMAT: &str = "https://www.postgresql.org/docs/14/functions-formatting.html";
const UPDATE: &str = "https://www.postgresql.org/docs/14/sql-update.html";
const JSON: &str = "https://www.postgresql.org/docs/14/functions-json.html";
const MATH: &str = "https://www.postgresql.org/docs/14/functions-math.html";
const WINDOW: &str = "https://www.postgresql.org/docs/14/functions-window.html";
const SUBQUERY: &str = "https://www.postgresql.org/docs/14/functions-subquery.html";
const SELECT: &str = "https://www.postgresql.org/docs/14/sql-select.html";

pub const ENTRIES: &[RefEntry] = &[
    RefEntry {
        id: "postgres.date.part",
        topic: "date",
        write: "extract(year FROM ts) or date_part('year', ts)",
        meaning: "a field of a date or timestamp as a number",
        instead_of: &[
            "year",
            "month",
            "day",
            "datepart",
            "dayofweek",
            "weekday",
            "quarter",
            "strftime",
        ],
        example: "SELECT extract(year FROM DATE '2024-05-01'), date_part('month', DATE '2024-05-01')",
        url: DATETIME,
    },
    RefEntry {
        id: "postgres.date.diff",
        topic: "date",
        write: "b::date - a::date (days, an integer); age(b, a) or extract(epoch FROM b - a) for other units",
        meaning: "the difference of two dates is a number of days; of two timestamps, an interval",
        instead_of: &[
            "datediff",
            "timestampdiff",
            "date_diff",
            "julianday",
            "months_between",
        ],
        example: "SELECT DATE '2024-05-11' - DATE '2024-05-01', extract(epoch FROM TIMESTAMP '2024-05-02' - TIMESTAMP '2024-05-01')",
        url: DATETIME,
    },
    RefEntry {
        id: "postgres.date.add",
        topic: "date",
        write: "ts + interval '1 month', d + 7 (days), d + n * interval '1 day', make_interval(days => n)",
        meaning: "date arithmetic with intervals; date + integer adds days, date + bigint does not exist",
        instead_of: &[
            "date_add",
            "dateadd",
            "adddate",
            "date_sub",
            "subdate",
            "add_months",
        ],
        example: "SELECT DATE '2024-01-31' + interval '1 month', DATE '2024-01-01' + 7, DATE '2024-01-01' + 3::bigint * interval '1 day'",
        url: DATETIME,
    },
    RefEntry {
        id: "postgres.date.format",
        topic: "date",
        write: "to_char(ts, 'YYYY-MM-DD'); to_date(text, 'YYYY-MM-DD'); to_timestamp(text, fmt)",
        meaning: "dates to text and back by a template",
        instead_of: &["date_format", "str_to_date", "format_date", "parse_date"],
        example: "SELECT to_char(DATE '2024-05-01', 'YYYY-MM'), to_date('2024-05-01', 'YYYY-MM-DD')",
        url: FORMAT,
    },
    RefEntry {
        id: "postgres.date.now",
        topic: "date",
        write: "now(), current_date, current_timestamp",
        meaning: "the transaction's start time; current_date has no parentheses",
        instead_of: &[
            "curdate",
            "getdate",
            "sysdate",
            "today",
            "systimestamp",
            "unix_timestamp",
        ],
        example: "SELECT now(), current_date, extract(epoch FROM now())",
        url: DATETIME,
    },
    RefEntry {
        id: "postgres.date.epoch",
        topic: "date",
        write: "to_timestamp(seconds); extract(epoch FROM ts)",
        meaning: "Unix seconds to a timestamp with time zone and back",
        instead_of: &["from_unixtime"],
        example: "SELECT to_timestamp(0), extract(epoch FROM TIMESTAMP '1970-01-02')",
        url: DATETIME,
    },
    RefEntry {
        id: "postgres.string.position",
        topic: "string",
        write: "strpos(s, sub) or position(sub IN s)",
        meaning: "1-based position of sub in s, 0 when absent",
        instead_of: &["instr", "locate", "charindex"],
        example: "SELECT strpos('alpha,beta', ','), position(',' IN 'alpha,beta')",
        url: STRING,
    },
    RefEntry {
        id: "postgres.string.split",
        topic: "string",
        write: "split_part(s, ',', n); string_to_array(s, ','); regexp_split_to_table(s, ',')",
        meaning: "the n-th field of a delimited text, or all fields",
        instead_of: &["substring_index", "split", "string_split"],
        example: "SELECT split_part('a,b,c', ',', 2), string_to_array('a,b', ',')",
        url: STRING,
    },
    RefEntry {
        id: "postgres.string.length",
        topic: "string",
        write: "length(s) or char_length(s); octet_length(s) for bytes",
        meaning: "characters in a text",
        instead_of: &["len", "datalength"],
        example: "SELECT length('héllo'), octet_length('héllo')",
        url: STRING,
    },
    RefEntry {
        id: "postgres.string.case",
        topic: "string",
        write: "lower(s), upper(s); col ILIKE 'x%' for a case-blind match",
        meaning: "= and LIKE compare case",
        instead_of: &["lcase", "ucase"],
        example: "SELECT lower('ABC'), 'ABC' ILIKE 'a%'",
        url: STRING,
    },
    RefEntry {
        id: "postgres.null.coalesce",
        topic: "null",
        write: "coalesce(a, b); nullif(a, b)",
        meaning: "the first non-NULL argument; NULL when two values are equal",
        instead_of: &["ifnull", "isnull", "nvl", "nvl2"],
        example: "SELECT coalesce(NULL, 1), nullif(1, 1)",
        url: COND,
    },
    RefEntry {
        id: "postgres.cond.case",
        topic: "conditional",
        write: "CASE WHEN cond THEN a ELSE b END",
        meaning: "a value chosen by a condition; there is no if() or iif()",
        instead_of: &["if", "iif"],
        example: "SELECT CASE WHEN 1 > 0 THEN 'yes' ELSE 'no' END",
        url: COND,
    },
    RefEntry {
        id: "postgres.agg.concat",
        topic: "aggregate",
        write: "string_agg(x::text, ',' ORDER BY x); array_agg(x)",
        meaning: "the group's values joined into one text, or an array",
        instead_of: &["group_concat", "listagg", "collect_list"],
        example: "SELECT string_agg(v, ',' ORDER BY v) FROM (VALUES ('b'), ('a')) t(v)",
        url: AGG,
    },
    RefEntry {
        id: "postgres.agg.median",
        topic: "aggregate",
        write: "percentile_cont(0.5) WITHIN GROUP (ORDER BY x)",
        meaning: "a median or other percentile as an ordered-set aggregate",
        instead_of: &["median", "approx_percentile", "percentile"],
        example: "SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY x) FROM (VALUES (1), (5), (3)) t(x)",
        url: AGG,
    },
    RefEntry {
        id: "postgres.agg.jsonb",
        topic: "json",
        write: "max(col->>'key') or max((col->>'key')::numeric)",
        meaning: "jsonb has no ordering aggregates: take a field as text (->>) and cast it first",
        instead_of: &["json_extract", "json_value", "json_unquote"],
        example: "SELECT max((j->>'h')::numeric) FROM (VALUES ('{\"h\": 2}'::jsonb), ('{\"h\": 5}'::jsonb)) t(j)",
        url: JSON,
    },
    RefEntry {
        id: "postgres.update.from",
        topic: "update",
        write: "UPDATE t SET c = s.c FROM s WHERE s.id = t.id",
        meaning: "an update reading another table names it in FROM; UPDATE … JOIN is not PostgreSQL",
        instead_of: &[],
        example: "UPDATE ekos_ref_t SET c = s.c FROM (VALUES (1, 'x')) AS s(id, c) WHERE s.id = ekos_ref_t.id",
        url: UPDATE,
    },
    RefEntry {
        id: "postgres.math.division",
        topic: "division",
        write: "x::numeric / y, or 100.0 * x / y; round(v::numeric, 2)",
        meaning: "/ between two integers truncates; round(x, n) needs numeric, not double precision",
        instead_of: &["truncate"],
        example: "SELECT 7 / 2, 7::numeric / 2, round((2.0 / 3)::numeric, 2)",
        url: MATH,
    },
    // RFC 0276: query shapes (topic `pattern`), chosen per question by `ekos_sqlgen::patterns`.
    RefEntry {
        id: "postgres.pattern.ties",
        topic: "pattern",
        write: "WHERE x = (SELECT max(x) FROM …), RANK() OVER (ORDER BY x DESC) = 1, or FETCH FIRST 1 ROWS WITH TIES",
        meaning: "every row sharing the top value; LIMIT 1 keeps only one of them",
        instead_of: &[],
        example: "SELECT n FROM (VALUES ('a', 3), ('b', 3), ('c', 1)) t(n, x) ORDER BY x DESC FETCH FIRST 1 ROWS WITH TIES",
        url: SELECT,
    },
    RefEntry {
        id: "postgres.pattern.second",
        topic: "pattern",
        write: "WHERE x = (SELECT max(x) FROM t WHERE x < (SELECT max(x) FROM t)), or DENSE_RANK() OVER (ORDER BY x DESC) = 2",
        meaning: "the second highest value is the best one strictly below the highest; every row holding it",
        instead_of: &[],
        example: "SELECT n FROM (SELECT n, dense_rank() OVER (ORDER BY x DESC) AS r FROM (VALUES ('a', 3), ('b', 2), ('c', 2)) t(n, x)) s WHERE r = 2",
        url: WINDOW,
    },
    RefEntry {
        id: "postgres.pattern.cohort",
        topic: "pattern",
        write: "FROM cohort c LEFT JOIN facts f ON … GROUP BY c.id, then coalesce(cnt, 0); divide by count(DISTINCT c.id)",
        meaning: "an average or share over a cohort counts every member, also those with no matching rows",
        instead_of: &[],
        example: "SELECT 1.0 * count(f.cid) / count(DISTINCT c.id) FROM (VALUES (1), (2)) c(id) LEFT JOIN (VALUES (1), (1)) f(cid) ON f.cid = c.id",
        url: SELECT,
    },
    RefEntry {
        id: "postgres.pattern.ratio",
        topic: "pattern",
        write: "100.0 * count(*) FILTER (WHERE cond) / NULLIF(count(*), 0)",
        meaning: "a percentage as numeric, NULL instead of a division error when the group is empty",
        instead_of: &[],
        example: "SELECT 100.0 * count(*) FILTER (WHERE x > 1) / NULLIF(count(*), 0) FROM (VALUES (1), (2), (3)) t(x)",
        url: AGG,
    },
    RefEntry {
        id: "postgres.pattern.absent",
        topic: "pattern",
        write: "WHERE NOT EXISTS (SELECT 1 FROM t o WHERE o.key = t.key AND o.period = …)",
        meaning: "rows whose key does not appear in another period or set; NOT IN is empty when the list holds a NULL",
        instead_of: &[],
        example: "SELECT name FROM (VALUES ('A', 2000), ('A', 2017), ('B', 2017)) r(name, y) WHERE y = 2017 AND NOT EXISTS (SELECT 1 FROM (VALUES ('A', 2000)) o(name, y) WHERE o.name = r.name)",
        url: SUBQUERY,
    },
    RefEntry {
        id: "postgres.pattern.unpivot",
        topic: "pattern",
        write: "FROM t CROSS JOIN LATERAL (VALUES (c_1), (c_2), …) u(v)",
        meaning: "numbered columns of one kind turned into rows, so a value can be joined or counted once per row",
        instead_of: &[],
        example: "SELECT id, v FROM (VALUES (1, 7, 8)) t(id, p_1, p_2) CROSS JOIN LATERAL (VALUES (p_1), (p_2)) u(v)",
        url: SELECT,
    },
];

pub const REFERENCE: DialectReference = DialectReference {
    engine: "PostgreSQL",
    version: VERSION,
    functions: include_str!("../reference/functions-14.txt"),
    entries: ENTRIES,
};

/// The major version `functions-14.txt` was read from.
pub const VERSION: &str = "14";
