//! RFC 0323 §2.7 / RFC 0243: every fact the `mysql` dialect states, and the generation notes'
//! claims, checked against live servers. Gated: `EKOS_MYSQL_LIVE=1`, with the servers of
//! `docker-compose.mysql.yml` (`EKOS_MYSQL_LIVE_URL`, `EKOS_MARIADB_LIVE_URL` override them).
use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;
use ekos_sql_dialect_sdk::{RowLimit, SqlDialectParser};
use mysql::prelude::Queryable;
use mysql::{Conn, Opts};

/// The fixture's root password (`docker-compose.mysql.yml`), from the environment: a
/// password is never written in the source.
fn root_password() -> String {
    std::env::var("EKOS_MYSQL_ROOT_PW").unwrap_or_else(|_| {
        panic!("set EKOS_MYSQL_ROOT_PW (or EKOS_MYSQL_LIVE_URL / EKOS_MARIADB_LIVE_URL)")
    })
}

fn servers() -> Vec<(&'static str, String)> {
    let url = |var: &str, port: u16| {
        std::env::var(var)
            .unwrap_or_else(|_| format!("mysql://root:{}@127.0.0.1:{port}", root_password()))
    };
    vec![
        ("mysql", url("EKOS_MYSQL_LIVE_URL", 53306)),
        ("mariadb", url("EKOS_MARIADB_LIVE_URL", 53307)),
    ]
}

fn one(c: &mut Conn, sql: &str) -> Option<String> {
    let v: Option<mysql::Value> = c.query_first(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
    match v? {
        mysql::Value::NULL => None,
        mysql::Value::Bytes(b) => Some(String::from_utf8_lossy(&b).into_owned()),
        mysql::Value::Int(i) => Some(i.to_string()),
        mysql::Value::UInt(u) => Some(u.to_string()),
        other => Some(format!("{other:?}")),
    }
}

#[test]
fn the_stated_facts_hold_on_both_servers() {
    if std::env::var("EKOS_MYSQL_LIVE").ok().as_deref() != Some("1") {
        eprintln!("EKOS_MYSQL_LIVE not set: skipped");
        return;
    }
    let f = MySqlDialectParser::MYSQL.facts();
    for (label, url) in servers() {
        let mut c = Conn::new(Opts::from_url(&url).unwrap()).unwrap();
        // `/` is decimal division; `DIV` is integer division.
        assert_eq!(
            f.integer_division,
            one(&mut c, "SELECT 7 / 2").as_deref() == Some("3"),
            "{label}"
        );
        assert_eq!(
            one(&mut c, "SELECT 7 DIV 2").as_deref(),
            Some("3"),
            "{label}"
        );
        // NULL first in ascending order.
        let first = one(
            &mut c,
            "SELECT x FROM (SELECT NULL AS x UNION ALL SELECT 1) t ORDER BY x LIMIT 1",
        );
        assert_eq!(f.nulls_first_ascending, first.is_none(), "{label}");
        // LIKE follows the (default, case-insensitive) collation; there is no ILIKE.
        assert_eq!(
            f.like_case_insensitive,
            one(&mut c, "SELECT 'ABC' LIKE 'abc'").as_deref() == Some("1"),
            "{label}"
        );
        assert_eq!(
            f.has_ilike,
            c.query_drop("SELECT 'a' ILIKE 'A'").is_ok(),
            "{label}"
        );
        // LIMIT n.
        assert_eq!(f.row_limit, RowLimit::Limit);
        assert!(c.query_drop("SELECT 1 LIMIT 1").is_ok(), "{label}");
        // "text" is a string; `name` is an identifier.
        assert_eq!(
            f.double_quote_is_string,
            one(&mut c, "SELECT \"text\"").as_deref() == Some("text"),
            "{label}"
        );
        assert!(f.backtick_identifiers);
        assert_eq!(
            one(&mut c, "SELECT `x y` FROM (SELECT 1 AS `x y`) t").as_deref(),
            Some("1"),
            "{label}"
        );
        // Generation notes: `||` is OR in the default mode; CONCAT concatenates; no FULL OUTER JOIN.
        assert_eq!(
            one(&mut c, "SELECT 'a' || 'b'").as_deref(),
            Some("0"),
            "{label}: || is OR"
        );
        assert_eq!(
            one(&mut c, "SELECT CONCAT('a', 'b')").as_deref(),
            Some("ab"),
            "{label}"
        );
        assert!(
            c.query_drop(
                "SELECT * FROM (SELECT 1 AS a) x FULL OUTER JOIN (SELECT 1 AS a) y ON x.a = y.a"
            )
            .is_err(),
            "{label}: no FULL OUTER JOIN"
        );
        assert_eq!(
            one(&mut c, "SELECT DATE_FORMAT(DATE('2024-01-31'), '%Y-%m')").as_deref(),
            Some("2024-01"),
            "{label}"
        );
        assert_eq!(
            one(&mut c, "SELECT DATEDIFF('2024-02-01', '2024-01-31')").as_deref(),
            Some("1"),
            "{label}"
        );
    }
}
