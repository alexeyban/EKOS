//! RFC 0324: the PHP corpus — Dolibarr 24.0.4 (`deploy/fixtures/mysql/corpus.sh` pins it), read the
//! way `ekos recover` reads it: every `.php` file outside `vendor/`, compiled as one project. Gated:
//! `EKOS_PHP_CORPUS` names Dolibarr's checkout (the directory holding `htdocs/`). The counts are
//! asserted so they cannot move silently.
use ekos_kir::{ObjectKind, RelationshipKind};
use ekos_recovery::php_analyzer::{Parsed, PhpStats, compile};
use ekos_recovery::php_syntax::parse;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus() -> Option<PathBuf> {
    std::env::var_os("EKOS_PHP_CORPUS").map(PathBuf::from)
}

fn read_tree(root: &PathBuf) -> Vec<Parsed> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.file_name() != "vendor")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "php"))
        .map(|e| {
            let path = e
                .path()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let source = String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()).into_owned();
            let file = parse(&path, &source);
            Parsed {
                path,
                project: None,
                source,
                file,
            }
        })
        .collect()
}

fn summary(s: &PhpStats) -> BTreeMap<&'static str, usize> {
    BTreeMap::from([
        ("files", s.files),
        ("parse_errors", s.parse_errors),
        ("classes", s.classes),
        ("methods", s.methods),
        ("functions", s.functions),
        ("scripts", s.scripts),
        ("sql_sites", s.sql_sites),
        ("sql_sites_truncated", s.sql_sites_truncated),
        ("sql_statements", s.sql_statements),
        ("sql_parsed", s.sql_parsed),
        ("sql_partial", s.sql_partial),
        ("sql_unparsed", s.sql_unparsed),
        ("includes", s.includes),
        ("includes_resolved", s.includes_resolved),
        ("supertypes_resolved", s.supertypes_resolved),
        ("supertypes_external", s.supertypes_external),
        ("model_tables", s.model_tables),
        ("model_columns", s.model_columns),
        ("models_without_table", s.models_without_table),
    ])
}

#[test]
fn dolibarr_compiles_with_the_counts_recorded_in_rfc_0324() {
    let Some(root) = corpus() else {
        eprintln!("EKOS_PHP_CORPUS not set: skipped");
        return;
    };
    let (graph, stats) = compile(read_tree(&root), &BTreeMap::new());
    let got = summary(&stats);
    // Table names the SQL of methods and scripts names, after folding.
    let mut named = std::collections::BTreeSet::new();
    let mut described = 0;
    let mut symbols = 0;
    for o in &graph.objects {
        if o.kind == ObjectKind::Custom("PhpSymbol".into()) {
            symbols += 1;
            described += usize::from(o.properties.contains_key("description"));
            for key in ["reads", "writes"] {
                for t in o
                    .properties
                    .get(key)
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    named.insert(t.as_str().unwrap_or_default().to_ascii_lowercase());
                }
            }
        }
    }
    let includes = graph
        .relationships
        .iter()
        .filter(|r| r.kind == RelationshipKind::DependsOn)
        .count();
    eprintln!(
        "{got:#?}\nsymbols {symbols}, described {described}, distinct tables named {}, include edges {includes}\nconstants {:?}",
        named.len(),
        stats.constants
    );
    let want: BTreeMap<&str, usize> = BTreeMap::from(EXPECTED);
    assert_eq!(got, want);
    assert_eq!(stats.constants["MAIN_DB_PREFIX"], "llx_ (define)");
    assert!(
        named
            .iter()
            .all(|t| t.starts_with("llx_") || !t.contains("ekos_expr"))
    );
}

/// Measured on Dolibarr 24.0.4 (RFC 0324 §5).
const EXPECTED: [(&str, usize); 19] = [
    ("sql_sites", 4684),
    ("sql_sites_truncated", 399),
    ("files", 4343),
    ("parse_errors", 0),
    ("classes", 3066),
    ("methods", 21647),
    ("functions", 1610),
    ("scripts", 516),
    ("sql_statements", 7451),
    ("sql_parsed", 336),
    ("sql_partial", 6853),
    ("sql_unparsed", 262),
    ("includes", 15264),
    ("includes_resolved", 13402),
    ("supertypes_resolved", 3106),
    ("supertypes_external", 179),
    ("model_tables", 94),
    ("model_columns", 1964),
    ("models_without_table", 0),
];

#[test]
#[ignore = "diagnostic: EKOS_PHP_CORPUS=… cargo test --test php_corpus -- --ignored --nocapture"]
fn list_unparsed() {
    let Some(root) = corpus() else { return };
    let (graph, _) = compile(read_tree(&root), &BTreeMap::new());
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in &graph.objects {
        for st in o
            .properties
            .get("sql")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            if st["status"] == "unparsed" {
                let e = st["error"].as_str().unwrap_or_default();
                let key: String = e
                    .split(" at Line")
                    .next()
                    .unwrap_or(e)
                    .chars()
                    .take(70)
                    .collect();
                let text = st["text"].as_str().unwrap_or_default();
                // The 70 characters before the column the parser stopped at.
                let col: usize = e
                    .rsplit("Column: ")
                    .next()
                    .and_then(|c| c.trim().parse().ok())
                    .unwrap_or(1);
                let chars: Vec<char> = text.chars().collect();
                let end = col.min(chars.len());
                let shown: String = chars[end.saturating_sub(70)..(end + 25).min(chars.len())]
                    .iter()
                    .collect();
                by.entry(key).or_default().push(shown);
            }
        }
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by_key(|(_, x)| std::cmp::Reverse(x.len()));
    for (k, x) in v.iter().take(14) {
        eprintln!("{:4} {k}", x.len());
        for t in x.iter().take(4) {
            eprintln!("       …{t}");
        }
    }
}
