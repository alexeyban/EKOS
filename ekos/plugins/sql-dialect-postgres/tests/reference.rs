//! RFC 0275: PostgreSQL's reference. Offline: entries are consistent with the checked-in
//! function list and every example parses. Live (`EKOS_DIALECT_REFERENCE_PG_URL`, a PostgreSQL 14
//! server): the list is the server's and every example runs, inside a rolled-back transaction.

use ekos_plugin_sql_dialect_postgres::PostgresDialectParser;
use ekos_plugin_sql_dialect_postgres::reference::{ENTRIES, REFERENCE};
use ekos_sql_dialect_sdk::SqlDialectParser;
use sqlparser::parser::Parser;

#[test]
fn no_entry_replaces_a_function_the_engine_has() {
    for e in ENTRIES {
        for w in e.instead_of.iter().filter(|w| !w.starts_with("keyword:")) {
            assert!(
                !REFERENCE.has_function(w),
                "{}: PostgreSQL 14 has {w}(), so it is not a borrowed form",
                e.id
            );
        }
    }
}

#[test]
fn every_example_parses_and_cites_the_v14_documentation() {
    let dialect = PostgresDialectParser.sqlparser_dialect();
    let mut ids = std::collections::BTreeSet::new();
    for e in ENTRIES {
        assert!(ids.insert(e.id), "duplicate {}", e.id);
        assert!(
            e.url.starts_with("https://www.postgresql.org/docs/14/"),
            "{}",
            e.id
        );
        Parser::parse_sql(&*dialect, e.example).unwrap_or_else(|err| panic!("{}: {err}", e.id));
    }
    assert!(REFERENCE.has_function("date_part") && !REFERENCE.has_function("datediff"));
}

#[test]
fn the_checked_in_function_list_is_the_servers() {
    let Ok(url) = std::env::var("EKOS_DIALECT_REFERENCE_PG_URL") else {
        eprintln!("skipped: set EKOS_DIALECT_REFERENCE_PG_URL to a PostgreSQL 14 server");
        return;
    };
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let version: String = client.query_one("SHOW server_version", &[]).unwrap().get(0);
    assert!(
        version.starts_with("14."),
        "a PostgreSQL 14 server, got {version}"
    );
    let rows = client
        .query(
            "SELECT DISTINCT lower(proname) FROM pg_proc p JOIN pg_namespace n \
             ON n.oid = p.pronamespace WHERE n.nspname = 'pg_catalog' ORDER BY 1",
            &[],
        )
        .unwrap();
    let mut text = format!(
        "# PostgreSQL {version}: distinct pg_proc names in pg_catalog. Generated; see src/reference.rs.\n"
    );
    for r in rows {
        text.push_str(r.get::<_, &str>(0));
        text.push('\n');
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/reference/functions-14.txt");
    if std::env::var_os("EKOS_DIALECT_REFERENCE_UPDATE").is_some() {
        std::fs::write(path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(path).unwrap();
    let names = |t: &str| {
        t.lines()
            .filter(|l| !l.starts_with('#'))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&on_disk),
        names(&text),
        "regenerate with EKOS_DIALECT_REFERENCE_UPDATE=1"
    );

    let mut tx = client.transaction().unwrap();
    tx.batch_execute(
        "CREATE TEMP TABLE ekos_ref_t (id int, c text); INSERT INTO ekos_ref_t VALUES (1, 'a')",
    )
    .unwrap();
    for e in ENTRIES {
        tx.batch_execute(&format!("SAVEPOINT s; {}; RELEASE SAVEPOINT s", e.example))
            .unwrap_or_else(|err| panic!("{}: {err}", e.id));
    }
    tx.rollback().unwrap();
}
