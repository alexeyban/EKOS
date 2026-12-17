//! RFC 0323 measurement: every `.sql` file under a directory, parsed the way `ekos recover` does
//! (the dialect's `preprocess`, the whole file, else one statement at a time — RFC 0176), with the
//! rejected statements grouped by cause.
//!
//! `cargo run -p ekos-plugin-sql-dialect-mysql --example mysql_census -- <dir> [-v]`
use ekos_plugin_sql_dialect_mysql::MySqlDialectParser;
use ekos_sql_dialect_sdk::{SqlDialectParser, lex};
use sqlparser::dialect::Dialect;
use sqlparser::parser::Parser;
use std::collections::BTreeMap;

const D: MySqlDialectParser = MySqlDialectParser::MYSQL;

/// What the census counted.
#[derive(Default)]
struct Census {
    files: usize,
    whole: usize,
    statements: usize,
    rejected: usize,
    /// `kind | error` → count and the first place it was seen.
    causes: BTreeMap<String, (usize, String)>,
    by_head: BTreeMap<String, usize>,
}

/// The first words that say what a statement is: `ALTER TABLE`, `CREATE TABLE`, `UPDATE`.
fn head_of(body: &str) -> String {
    let words: Vec<String> = body
        .split_whitespace()
        .take(2)
        .map(|w| w.to_ascii_uppercase())
        .collect();
    let take = if words.first().is_some_and(|w| w == "ALTER" || w == "CREATE") {
        2
    } else {
        1
    };
    words.into_iter().take(take).collect::<Vec<_>>().join(" ")
}

impl Census {
    fn file(&mut self, path: &str, raw: &str, dialect: &dyn Dialect, verbose: bool) {
        self.files += 1;
        let sql = D.preprocess(raw);
        let chars: Vec<char> = sql.chars().collect();
        let spans: Vec<_> = lex::statement_spans(&chars)
            .into_iter()
            .filter(|&(s, e)| {
                let from = lex::skip_trivia(&chars, s).min(e);
                !chars[from..e]
                    .iter()
                    .all(|c| c.is_whitespace() || *c == ';')
            })
            .collect();
        self.statements += spans.len();
        if Parser::parse_sql(dialect, &sql).is_ok() {
            self.whole += 1;
            return;
        }
        for (s, e) in spans {
            let text: String = chars[s..e].iter().collect();
            if let Err(err) = Parser::parse_sql(dialect, &text) {
                let from = lex::skip_trivia(&chars, s).min(e);
                let body: String = chars[from..e].iter().collect();
                let line = chars[..from].iter().filter(|c| **c == '\n').count() + 1;
                self.reject(&format!("{path}:{line}"), &body, &err.to_string(), verbose);
            }
        }
    }

    fn reject(&mut self, at: &str, body: &str, err: &str, verbose: bool) {
        self.rejected += 1;
        let head = head_of(body);
        *self.by_head.entry(head.clone()).or_default() += 1;
        let msg = err.split(" at Line").next().unwrap_or(err).to_string();
        self.causes
            .entry(format!("{head} | {msg}"))
            .or_insert((0, at.to_string()))
            .0 += 1;
        if verbose {
            let one: String = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect();
            println!("REJ {at}: {msg}: {one}");
        }
    }

    fn report(self) {
        let mut causes: Vec<_> = self.causes.into_iter().collect();
        causes.sort_by_key(|a| std::cmp::Reverse(a.1.0));
        for (k, (n, at)) in causes.iter().take(60) {
            println!("{n:6}  {k}   [e.g. {at}]");
        }
        println!("--- by statement kind");
        let mut heads: Vec<_> = self.by_head.into_iter().collect();
        heads.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (h, n) in heads {
            println!("{n:6}  {h}");
        }
        println!(
            "files {} (parsed whole {}); statements {}; rejected {} ({:.1}%)",
            self.files,
            self.whole,
            self.statements,
            self.rejected,
            100.0 * self.rejected as f64 / self.statements.max(1) as f64
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let verbose = args.next().is_some_and(|a| a == "-v");
    let dialect = D.sqlparser_dialect();
    let mut census = Census::default();
    let files = walkdir::WalkDir::new(&dir)
        .follow_links(true)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "sql"));
    for entry in files {
        let raw = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned();
        census.file(
            &entry.path().display().to_string(),
            &raw,
            &*dialect,
            verbose,
        );
    }
    census.report();
}
