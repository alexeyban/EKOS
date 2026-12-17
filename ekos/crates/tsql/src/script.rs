//! A T-SQL file as `sqlcmd` and SSMS read it: batches separated by `GO` lines.
//!
//! `GO` is not T-SQL. It is the client's batch separator, alone on its line (optionally with a
//! repeat count and a trailing `--` comment), and never inside a string or a comment — a `GO`
//! line inside a multi-line string is part of the string. `sqlcmd` commands (`:r file`,
//! `:setvar`, `:on error exit`) are also lines of their own and also not T-SQL.
//!
//! The server requires `CREATE PROCEDURE | FUNCTION | TRIGGER | VIEW` to be the first statement
//! of its batch, which is why scripts are written in batches and why a batch is the unit a routine
//! is read from.

use crate::lex::{line_end, skip_non_code};

/// A byte range `[start, end)` of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: usize,
    pub end: usize,
}

/// One batch: the text between two `GO` lines (or the file's ends), and the `GO` line ending it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub start: usize,
    pub end: usize,
    /// The `GO` line after the batch, its line break excluded; `None` for the file's last batch.
    pub separator: Option<Range>,
}

/// A script's batches and the `sqlcmd` command lines inside them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    pub batches: Vec<Batch>,
    /// `:r`, `:setvar` and other `sqlcmd` lines, line breaks excluded.
    pub commands: Vec<Range>,
}

/// Whether `line` (no line break) is a `GO` separator: `GO`, `GO 5`, `go -- done`, `GO;` is not.
fn is_go(line: &str) -> bool {
    let line = match line.find("--") {
        Some(at) => &line[..at],
        None => line,
    };
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(go), None, None) => go.eq_ignore_ascii_case("go"),
        (Some(go), Some(n), None) => {
            go.eq_ignore_ascii_case("go") && n.parse::<u32>().is_ok()
        }
        _ => false,
    }
}

/// The batches of `src`, and its `sqlcmd` lines.
pub fn read(src: &str) -> Script {
    let b = src.as_bytes();
    let mut script = Script::default();
    let mut batch_start = 0;
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        if line_start {
            line_start = false;
            let end = line_end(b, i);
            let line = src[i..end].trim_end_matches('\r');
            let content = line.trim_start_matches(['\u{feff}', ' ', '\t']);
            if is_go(content) {
                script.batches.push(Batch {
                    start: batch_start,
                    end: i,
                    separator: Some(Range { start: i, end }),
                });
                batch_start = (end + 1).min(b.len());
                i = batch_start;
                line_start = true;
                continue;
            }
            if content.starts_with(':') || content.starts_with("!!") {
                script.commands.push(Range { start: i, end });
                i = (end + 1).min(b.len());
                line_start = true;
                continue;
            }
        }
        if b[i] == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        match skip_non_code(b, i) {
            Some(end) => {
                // A construct spanning lines ends mid-line; the next line starts after its break.
                i = end;
                if i > 0 && b[i - 1] == b'\n' {
                    line_start = true;
                }
            }
            None => i += 1,
        }
    }
    script.batches.push(Batch {
        start: batch_start,
        end: b.len(),
        separator: None,
    });
    script
}

/// `src` with every byte offset unchanged and its batches separated by `;`: the byte-order mark
/// and `sqlcmd` lines become spaces, each `GO` line becomes `;` and spaces. For a reader that cites
/// byte offsets into the file and splits statements at `;` (RFC 0169's view reader).
pub fn same_length(src: &str) -> String {
    let script = read(src);
    let mut b = src.as_bytes().to_vec();
    let blank = |r: Range, b: &mut Vec<u8>, semicolon: bool| {
        for (k, byte) in b[r.start..r.end].iter_mut().enumerate() {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = if semicolon && k == 0 { b';' } else { b' ' };
            }
        }
    };
    if src.starts_with('\u{feff}') {
        blank(Range { start: 0, end: 3 }, &mut b, false);
    }
    for c in &script.commands {
        blank(*c, &mut b, false);
    }
    for batch in &script.batches {
        if let Some(sep) = batch.separator {
            blank(sep, &mut b, true);
        }
    }
    // Only ASCII bytes and whole characters (the mark, whole lines) were replaced.
    String::from_utf8(b).unwrap_or_else(|_| src.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_length_keeps_every_offset() {
        let src = "\u{feff}CREATE VIEW v AS SELECT 1\r\nGO\r\n:r x.sql\r\nCREATE VIEW w AS SELECT 2\r\ngo 2\r\n";
        let out = super::same_length(src);
        assert_eq!(out.len(), src.len());
        assert_eq!(out.find("CREATE VIEW w"), src.find("CREATE VIEW w"));
        assert_eq!(out.matches(';').count(), 2);
        assert!(out.starts_with("   CREATE VIEW v"));
    }

    use super::*;

    fn batch_texts(src: &str) -> Vec<&str> {
        read(src)
            .batches
            .iter()
            .map(|b| src[b.start..b.end].trim())
            .collect()
    }

    #[test]
    fn go_lines_separate_batches() {
        let src =
            "SET ANSI_NULLS ON\r\nGO\r\nCREATE PROC p AS SELECT 1\r\ngo 2 -- twice\r\nSELECT 2";
        assert_eq!(
            batch_texts(src),
            ["SET ANSI_NULLS ON", "CREATE PROC p AS SELECT 1", "SELECT 2"]
        );
        let s = read(src);
        assert_eq!(
            &src[s.batches[0].separator.unwrap().start..s.batches[0].separator.unwrap().end],
            "GO\r"
        );
        assert!(s.batches[2].separator.is_none());
    }

    #[test]
    fn go_inside_a_string_or_a_comment_is_text() {
        let src = "SELECT 'a\nGO\nb'\n/* x\nGO\n*/\nGO\nSELECT 3";
        assert_eq!(batch_texts(src).len(), 2, "{:?}", batch_texts(src));
        assert!(batch_texts(src)[0].contains("'a\nGO\nb'"));
    }

    #[test]
    fn a_word_starting_with_go_is_not_a_separator() {
        assert_eq!(batch_texts("SELECT 1\nGOTO x\nGO;\n").len(), 1);
    }

    #[test]
    fn sqlcmd_lines_are_found() {
        let src = ":setvar DB demo\nSELECT 1\n  :r .\\x.sql\nGO\n";
        let s = read(src);
        let lines: Vec<&str> = s.commands.iter().map(|r| &src[r.start..r.end]).collect();
        assert_eq!(lines, [":setvar DB demo", "  :r .\\x.sql"]);
    }
}
