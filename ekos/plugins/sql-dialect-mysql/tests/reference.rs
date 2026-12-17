//! RFC 0277: MySQL's reference. Offline: entries are consistent with the checked-in function list
//! and every example parses. Live (`EKOS_DIALECT_REFERENCE_MYSQL_URL`, a MySQL 8.4 server): the
//! list is the server's and every example runs.

use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;
use ekos_plugin_sql_dialect_mysql::reference::{ENTRIES, REFERENCE};
use ekos_sql_dialect_sdk::SqlDialectParser;
use mysql::prelude::Queryable;
use sqlparser::parser::Parser;

/// The function names of the server's help tables, as `functions-8.4.txt` lists them.
const LIST_SQL: &str = "SELECT DISTINCT lower(n) FROM (SELECT TRIM(TRAILING '()' FROM \
    TRIM(TRAILING ' FUNCTION' FROM t.name)) AS n FROM mysql.help_topic t JOIN mysql.help_category c \
    USING (help_category_id) WHERE c.name LIKE '%Functions%' OR c.name IN ('Comparison Operators', \
    'Cast Functions and Operators')) x WHERE n REGEXP '^[A-Za-z_][A-Za-z0-9_]*$' ORDER BY 1";

#[test]
fn no_entry_replaces_a_function_the_engine_has() {
    for e in ENTRIES {
        for w in e.instead_of.iter().filter(|w| !w.starts_with("keyword:")) {
            assert!(
                !REFERENCE.has_function(w),
                "{}: MySQL 8.4 has {w}(), so it is not a borrowed form",
                e.id
            );
        }
    }
}

#[test]
fn every_example_parses_and_cites_the_8_4_manual() {
    let dialect = MySqlDialectParser::MYSQL.sqlparser_dialect();
    let mut ids = std::collections::BTreeSet::new();
    for e in ENTRIES {
        assert!(ids.insert(e.id), "duplicate {}", e.id);
        assert!(
            e.url
                .starts_with("https://dev.mysql.com/doc/refman/8.4/en/"),
            "{}",
            e.id
        );
        Parser::parse_sql(&*dialect, e.example).unwrap_or_else(|err| panic!("{}: {err}", e.id));
    }
    for f in ["datediff", "date_format", "group_concat", "ifnull", "if"] {
        assert!(REFERENCE.has_function(f), "{f}");
    }
    for f in ["strftime", "date_part", "string_agg", "nvl", "to_char"] {
        assert!(!REFERENCE.has_function(f), "{f}");
    }
    // The six query shapes RFC 0276 picks by suffix are all here.
    let shapes: Vec<&str> = REFERENCE
        .on_topic("pattern")
        .map(|e| e.id.rsplit('.').next().unwrap())
        .collect();
    assert_eq!(
        shapes,
        ["ties", "second", "cohort", "ratio", "absent", "unpivot"]
    );
}

#[test]
fn the_checked_in_function_list_is_the_servers() {
    let Ok(url) = std::env::var("EKOS_DIALECT_REFERENCE_MYSQL_URL") else {
        eprintln!("skipped: set EKOS_DIALECT_REFERENCE_MYSQL_URL to a MySQL 8.4 server");
        return;
    };
    let mut conn = mysql::Conn::new(mysql::Opts::from_url(&url).unwrap()).unwrap();
    let version: String = conn.query_first("SELECT VERSION()").unwrap().unwrap();
    assert!(
        version.starts_with("8.4."),
        "a MySQL 8.4 server, got {version}"
    );
    let names: Vec<String> = conn.query(LIST_SQL).unwrap();
    let mut text = format!(
        "# MySQL {version}: function names from the server's mysql.help_topic (function and comparison categories). Generated; see src/reference.rs.\n"
    );
    for n in &names {
        text.push_str(n);
        text.push('\n');
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/reference/functions-8.4.txt");
    if std::env::var_os("EKOS_DIALECT_REFERENCE_UPDATE").is_some() {
        std::fs::write(path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(path).unwrap();
    let listed: Vec<&str> = on_disk.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        listed,
        names.iter().map(String::as_str).collect::<Vec<_>>(),
        "regenerate with EKOS_DIALECT_REFERENCE_UPDATE=1"
    );
    for e in ENTRIES {
        conn.query_drop(e.example)
            .unwrap_or_else(|err| panic!("{}: {err}", e.id));
    }
}
