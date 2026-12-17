//! Prints a file as `preprocess` hands it to the grammar (RFC 0323), for inspecting a rewrite.
//!
//! `cargo run -p ekos-plugin-sql-dialect-mysql --example mysql_preprocess -- <file> [mysql|mariadb]`
use ekos_plugin_sql_dialect_mysql::{MySqlDialectParser, preprocess};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a file");
    let flavor = ekos_mysqlpsm::Flavor::of(&args.next().unwrap_or_default());
    let _ = MySqlDialectParser::MYSQL;
    let src = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
    print!("{}", preprocess(&src, flavor));
}
