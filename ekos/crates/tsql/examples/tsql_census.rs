//! Reads every `.sql` file under a directory and prints what the T-SQL front end recovered:
//! routines per fidelity and every unrecovered statement with its reason.
//!
//! `cargo run -p ekos-tsql --example tsql_census -- <dir> [-v]`
use ekos_plpgsql::{Fidelity, ProcStmt};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory");
    let verbose = args.next().is_some_and(|a| a == "-v");
    let (mut routines, mut complete, mut partial, mut signature, mut statements) = (0, 0, 0, 0, 0);
    let mut skipped = Vec::new();
    for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
        let entry = entry.unwrap();
        if entry.path().extension().is_none_or(|e| e != "sql") {
            continue;
        }
        let src = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned();
        let s = ekos_tsql::read_script(&src);
        skipped.extend(
            s.skipped
                .iter()
                .map(|k| format!("{}: {k}", entry.path().display())),
        );
        for r in &s.routines {
            routines += 1;
            match r.ir.fidelity() {
                Fidelity::Statements => complete += 1,
                Fidelity::Partial { .. } => partial += 1,
                Fidelity::Signature => signature += 1,
            }
            let text = &src[r.offset..r.offset + r.len];
            for st in &r.ir.body {
                st.walk(&mut |x| {
                    statements += 1;
                    if let ProcStmt::Unrecovered { reason, span, .. } = x {
                        println!(
                            "GAP {} {}: {reason}: {}",
                            entry.path().display(),
                            r.ir.signature.name,
                            text[span.start..span.end]
                                .chars()
                                .take(120)
                                .collect::<String>()
                                .replace('\n', " ")
                        );
                    }
                    if verbose {
                        println!("  {} {:?}", r.ir.signature.name, x);
                    }
                });
            }
        }
    }
    for s in &skipped {
        println!("SKIPPED {s}");
    }
    println!(
        "routines {routines}: statements {complete}, partial {partial}, signature {signature}; {statements} statements; {} skipped",
        skipped.len()
    );
}
