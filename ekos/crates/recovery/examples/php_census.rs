//! RFC 0324: compile every `.php` file of a tree (outside `vendor/`) as one project and print what
//! the PHP pass counted. `cargo run --release -p ekos-recovery --example php_census -- <dir>`
use ekos_recovery::php_analyzer::{Parsed, compile};
use ekos_recovery::php_syntax::parse;
use std::collections::BTreeMap;

fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("directory"));
    let files: Vec<Parsed> = walkdir::WalkDir::new(&root)
        .into_iter()
        .filter_entry(|e| e.file_name() != "vendor")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "php"))
        .map(|e| {
            let path = e
                .path()
                .strip_prefix(&root)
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
        .collect();
    let (graph, stats) = compile(files, &BTreeMap::new());
    println!(
        "{stats:#?}\nobjects {}, relationships {}",
        graph.objects.len(),
        graph.relationships.len()
    );
}
