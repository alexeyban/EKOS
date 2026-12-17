//! Reads every `.sql` file under a directory and prints what the MySQL stored-program reader
//! recovered: routines per fidelity and every unrecovered statement with its reason (RFC 0323).
//!
//! `cargo run -p ekos-mysqlpsm --example mysql_psm_census -- <dir> [mysql|mariadb] [-v]`
use ekos_mysqlpsm::{Flavor, Routine, RoutineKind, read_script};
use ekos_plpgsql::{Fidelity, ProcStmt};

/// What the census counted.
#[derive(Default)]
struct Census {
    routines: usize,
    complete: usize,
    partial: usize,
    signature: usize,
    statements: usize,
    kinds: [usize; 4],
    skipped: Vec<String>,
}

impl Census {
    fn add(&mut self, path: &str, src: &str, r: &Routine, verbose: bool) {
        self.routines += 1;
        self.kinds[match r.kind {
            RoutineKind::Procedure => 0,
            RoutineKind::Function => 1,
            RoutineKind::Trigger => 2,
            RoutineKind::Event => 3,
        }] += 1;
        match r.ir.fidelity() {
            Fidelity::Statements => self.complete += 1,
            Fidelity::Partial { .. } => self.partial += 1,
            Fidelity::Signature => self.signature += 1,
        }
        let text = &src[r.offset..r.offset + r.len];
        for st in &r.ir.body {
            st.walk(&mut |x| {
                self.statements += 1;
                if let ProcStmt::Unrecovered { reason, span, .. } = x {
                    let raw: String = text[span.start..span.end].chars().take(120).collect();
                    println!(
                        "GAP {path} {}: {reason}: {}",
                        r.ir.signature.name,
                        raw.replace('\n', " ")
                    );
                }
                if verbose {
                    println!("  {} {x:?}", r.ir.signature.name);
                }
            });
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let flavor = Flavor::of(&args.next().unwrap_or_default());
    let verbose = args.next().is_some_and(|a| a == "-v");
    let mut c = Census::default();
    let files = walkdir::WalkDir::new(&dir)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "sql"));
    for entry in files {
        let path = entry.path().display().to_string();
        let src = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned();
        let s = read_script(&src, flavor);
        c.skipped
            .extend(s.skipped.iter().map(|k| format!("{path}: {k}")));
        for r in &s.routines {
            c.add(&path, &src, r, verbose);
        }
    }
    for s in &c.skipped {
        println!("SKIPPED {s}");
    }
    println!(
        "routines {} (procedures {}, functions {}, triggers {}, events {}): statements {}, partial {}, signature {}; {} statements; {} skipped",
        c.routines,
        c.kinds[0],
        c.kinds[1],
        c.kinds[2],
        c.kinds[3],
        c.complete,
        c.partial,
        c.signature,
        c.statements,
        c.skipped.len()
    );
}
