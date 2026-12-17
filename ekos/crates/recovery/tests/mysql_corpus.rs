//! RFC 0323: the MySQL corpus — Dolibarr 24.0.4's install and migration scripts, Sakila and the
//! `mysqldump` set — read the way `ekos recover` reads it. Gated: `EKOS_MYSQL_CORPUS` names the
//! directory holding `dolibarr/` (Dolibarr's `htdocs/install/mysql`), `sakila/`, `dumps/` and
//! `employees/` (see `deploy/fixtures/mysql/corpus.sh`). The counts are asserted so they cannot
//! move silently.
use ekos_recovery::SqlDialectParser;
use ekos_recovery::mysql_analyzer::recover_mysql;
use ekos_recovery::schema_history::recover_schema_history;
use ekos_recovery::sql_analyzer::parse_ddl_structural_report;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn corpus() -> Option<PathBuf> {
    std::env::var_os("EKOS_MYSQL_CORPUS").map(PathBuf::from)
}

fn sql_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .follow_links(true)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "sql"))
        .map(walkdir::DirEntry::into_path)
        .collect();
    out.sort();
    out
}

fn read(p: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Ddl {
    files: usize,
    statements: usize,
    skipped: usize,
    tables: usize,
}

fn ddl(dir: &Path) -> (Ddl, Vec<String>) {
    let d = ekos_plugin_sql_dialect_mysql::MySqlDialectParser::MYSQL;
    let mut out = Ddl::default();
    let mut gaps = vec![];
    for p in sql_files(dir) {
        let src = read(&p);
        let (graph, report) = parse_ddl_structural_report(
            &d.preprocess(&src),
            &p.display().to_string(),
            &*d.sqlparser_dialect(),
        );
        out.files += 1;
        out.statements += report.statements;
        out.skipped += report.skipped.len();
        out.tables += graph
            .objects
            .iter()
            .filter(|o| o.kind == ekos_kir::ObjectKind::Table)
            .count();
        gaps.extend(
            report
                .skipped
                .iter()
                .map(|s| format!("{}:{}: {}", p.display(), s.line, s.head)),
        );
    }
    (out, gaps)
}

#[test]
fn dolibarr_scripts_parse_and_migrations_become_history() {
    let Some(root) = corpus() else {
        eprintln!("EKOS_MYSQL_CORPUS not set: skipped");
        return;
    };
    let dolibarr = root.join("dolibarr");
    let (tables, gaps) = ddl(&dolibarr.join("tables"));
    println!("tables/: {tables:?}");
    assert!(gaps.is_empty(), "{gaps:#?}");
    let (migrations, gaps) = ddl(&dolibarr.join("migration"));
    println!("migration/: {migrations:?}");
    assert!(gaps.is_empty(), "{gaps:#?}");

    let (mut sets, mut changes, mut unrecognized, mut data) = (0, 0, 0, 0);
    let mut ops: BTreeMap<String, usize> = BTreeMap::new();
    for p in sql_files(&dolibarr.join("migration")) {
        let rel = format!(
            "htdocs/install/mysql/migration/{}",
            p.file_name().unwrap().to_string_lossy()
        );
        let (_, s) = recover_schema_history(&rel, &read(&p), "mysql", None);
        sets += s.change_sets;
        changes += s.changes;
        unrecognized += s.unrecognized;
        data += s.data_statements;
        for (k, v) in s.by_operation {
            *ops.entry(k).or_default() += v;
        }
    }
    println!(
        "history: {sets} change sets, {changes} changes, {unrecognized} unrecognised, {data} data statements; {ops:?}"
    );
    assert_eq!(sets, 30, "every version-pair script; repair.sql is not one");
}

#[test]
fn sakila_and_dumps_read_whole() {
    let Some(root) = corpus() else {
        eprintln!("EKOS_MYSQL_CORPUS not set: skipped");
        return;
    };
    for dir in ["sakila", "dumps"] {
        let (d, gaps) = ddl(&root.join(dir));
        println!("{dir}: {d:?}");
        assert!(gaps.is_empty(), "{gaps:#?}");
        let (mut routines, mut complete, mut triggers) = (0, 0, 0);
        for p in sql_files(&root.join(dir)) {
            let (_, s) = recover_mysql(
                &p.display().to_string(),
                &read(&p),
                ekos_mysqlpsm::Flavor::MySql,
                None,
            );
            routines += s.routines.routines;
            complete += s.routines.complete;
            triggers += s.triggers;
        }
        println!("{dir}: {routines} routines, {complete} complete, {triggers} triggers");
        assert_eq!(routines, complete, "every routine at statement fidelity");
    }
}

#[test]
#[ignore]
fn list_unrecognised() {
    let root = corpus().unwrap();
    for p in sql_files(&root.join("dolibarr/migration")) {
        let src = ekos_mysqlpsm::script::same_length(&read(&p), ekos_mysqlpsm::Flavor::MySql);
        for u in ekos_mysqlpsm::script::read(&read(&p), ekos_mysqlpsm::Flavor::MySql).units {
            let t = &src[u.code..u.end];
            if let ekos_recovery::schema_history::Classified::Changes(_, n) =
                ekos_recovery::schema_history::classify(t)
                && n > 0
            {
                println!(
                    "UNREC {}",
                    t.split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(150)
                        .collect::<String>()
                );
            }
        }
    }
}
