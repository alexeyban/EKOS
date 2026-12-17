//! Prints each statement of the routines in one file: kind, depth and its first line.
//! `cargo run -p ekos-tsql --example tsql_show -- <file> [routine-name-substring]`
use ekos_plpgsql::ProcStmt;

fn show(s: &ProcStmt, text: &str, depth: usize) {
    let sp = s.span();
    let kind = format!("{s:?}");
    let kind = kind
        .split([' ', '{'])
        .next()
        .unwrap_or_default()
        .to_string();
    let extra = match s {
        ProcStmt::Sql { into: Some(i), .. } => format!(" into={i:?}"),
        ProcStmt::Raise { level, .. } => format!(" level={level}"),
        ProcStmt::Cursor { op, query, .. } => format!(" op={op:?} query={}", query.is_some()),
        _ => String::new(),
    };
    let src: String = text[sp.start..sp.end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    println!(
        "{}{kind}{extra}: {}",
        "  ".repeat(depth),
        src.chars().take(110).collect::<String>()
    );
    let kids = |v: &Vec<ProcStmt>, label: &str| {
        println!("{}  [{label}]", "  ".repeat(depth));
        for c in v {
            show(c, text, depth + 2);
        }
    };
    match s {
        ProcStmt::If {
            branches,
            else_branch,
            ..
        } => {
            for (c, b) in branches {
                kids(b, &format!("if {}", c.chars().take(60).collect::<String>()));
            }
            if let Some(e) = else_branch {
                kids(e, "else");
            }
        }
        ProcStmt::Loop { body, .. } => kids(body, "loop"),
        ProcStmt::Block {
            body, exception, ..
        } => {
            kids(body, "block");
            for h in exception {
                kids(&h.body, "catch");
            }
        }
        _ => {}
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("a file");
    let filter = args.next().unwrap_or_default().to_lowercase();
    let src = String::from_utf8_lossy(&std::fs::read(file).unwrap()).into_owned();
    for r in ekos_tsql::read_script(&src).routines {
        if !r.ir.signature.name.to_lowercase().contains(&filter) {
            continue;
        }
        let text = &src[r.offset..r.offset + r.len];
        println!(
            "== {} {:?} args={:?} returns={:?} trigger={:?} decls={}",
            r.ir.signature.name,
            r.ir.fidelity(),
            r.ir.signature.arguments,
            r.ir.signature.returns,
            r.trigger,
            r.ir.declarations.len()
        );
        for s in &r.ir.body {
            show(s, text, 1);
        }
    }
}
