//! RFC 0275: SQLite's reference against the engine EKOS runs (the bundled SQLite).

use ekos_plugin_sql_dialect_sqlite::reference::{ENTRIES, REFERENCE, VERSION};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;

/// <https://www.sqlite.org/lang_mathfunc.html>: built when SQLite is compiled with math
/// functions; the benchmark registers them where the bundled build lacks them.
const MATH: &[&str] = &[
    "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "ceil", "ceiling", "cos", "cosh",
    "degrees", "exp", "floor", "ln", "log", "log10", "log2", "mod", "pi", "pow", "power",
    "radians", "sin", "sinh", "sqrt", "tan", "tanh", "trunc",
];

fn engine() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    let has_sqrt: bool = conn
        .query_row(
            "SELECT count(*) FROM pragma_function_list WHERE name = 'sqrt'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        > 0;
    if !has_sqrt {
        conn.create_scalar_function("sqrt", 1, FunctionFlags::SQLITE_UTF8, |ctx| {
            Ok(ctx.get::<f64>(0)?.sqrt())
        })
        .unwrap();
    }
    conn
}

fn function_list(conn: &Connection) -> (String, String) {
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap();
    let mut stmt = conn
        .prepare("SELECT DISTINCT lower(name) FROM pragma_function_list")
        .unwrap();
    let mut names: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names.extend(MATH.iter().map(ToString::to_string));
    names.sort();
    names.dedup();
    let mut text = format!(
        "# SQLite {version}: pragma_function_list of the bundled engine, plus the math functions \
         of https://www.sqlite.org/lang_mathfunc.html. Generated; see src/reference.rs.\n"
    );
    for n in names {
        text.push_str(&n);
        text.push('\n');
    }
    (version, text)
}

#[test]
fn the_checked_in_function_list_is_the_engines() {
    let (version, text) = function_list(&Connection::open_in_memory().unwrap());
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/reference/functions.txt");
    if std::env::var_os("EKOS_DIALECT_REFERENCE_UPDATE").is_some() {
        std::fs::write(path, &text).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        text,
        "regenerate with EKOS_DIALECT_REFERENCE_UPDATE=1"
    );
    let major_minor: Vec<&str> = version.split('.').take(2).collect();
    assert_eq!(
        VERSION,
        major_minor.join("."),
        "VERSION names the engine's version"
    );
}

#[test]
fn no_entry_replaces_a_function_the_engine_has() {
    for e in ENTRIES {
        for w in e.instead_of.iter().filter(|w| !w.starts_with("keyword:")) {
            assert!(
                !REFERENCE.has_function(w),
                "{}: SQLite has {w}(), so it is not a borrowed form",
                e.id
            );
        }
    }
}

#[test]
fn every_example_runs_on_the_engine() {
    let conn = engine();
    for e in ENTRIES {
        let mut stmt = conn
            .prepare(e.example)
            .unwrap_or_else(|err| panic!("{}: {err}", e.id));
        let mut rows = stmt.query([]).unwrap();
        assert!(rows.next().unwrap().is_some(), "{}: no row", e.id);
    }
}

#[test]
fn every_entry_cites_the_official_documentation_and_is_unique() {
    let mut ids = std::collections::BTreeSet::new();
    for e in ENTRIES {
        assert!(e.url.starts_with("https://www.sqlite.org/"), "{}", e.id);
        assert!(e.id.starts_with("sqlite."), "{}", e.id);
        assert!(ids.insert(e.id), "duplicate {}", e.id);
        for w in e.instead_of {
            assert_eq!(*w, w.to_lowercase(), "{}: lower case", e.id);
        }
    }
}
