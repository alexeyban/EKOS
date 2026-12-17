//! A MySQL script split into statements the way the `mysql` client reads it.
//!
//! A script cannot be split on `;` alone: `DELIMITER $$` (a client command, not SQL) changes the
//! terminator for the statements after it, so a stored program whose body holds `;` is one
//! statement. The terminator is only recognised in code — never inside a string, a backtick name or
//! a comment — while an executable comment's content (`/*!50003 … */`) is code.
//!
//! [`same_length`] gives the text a SQL grammar can read with every offset kept: `DELIMITER` lines
//! blanked, each custom terminator written as `;`, executable-comment markers blanked.

use crate::lex::{Flavor, NonCode, blank, non_code};

/// One statement: `[start, end)` in the script, its terminator excluded. `code` is the first byte
/// of code (after leading whitespace and comments).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unit {
    pub start: usize,
    pub code: usize,
    pub end: usize,
}

impl Unit {
    /// The statement's text, from its first byte of code.
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.code..self.end]
    }
}

/// What [`read`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    pub units: Vec<Unit>,
    /// `[start, end)` of each `DELIMITER` line.
    pub delimiter_lines: Vec<(usize, usize)>,
    /// `[start, end)` of each custom terminator that ended a statement (`$$`, `//`, `;;`).
    pub custom_terminators: Vec<(usize, usize)>,
    /// `[start, end)` of each other client command line (`source file`), which is not SQL.
    pub client_commands: Vec<(usize, usize)>,
}

/// Whether `DELIMITER` (any case) starts at `i`, followed by a space or a tab.
fn delimiter_command_at(b: &[u8], i: usize) -> bool {
    b.len() > i + 9
        && b[i..i + 9].eq_ignore_ascii_case(b"DELIMITER")
        && matches!(b[i + 9], b' ' | b'\t')
}

/// Whether the `mysql` client command `source <file>` or `\. <file>` starts at `i`: it reads
/// another file, and is not SQL.
fn source_command_at(b: &[u8], i: usize) -> bool {
    (b.len() > i + 6
        && b[i..i + 6].eq_ignore_ascii_case(b"SOURCE")
        && matches!(b[i + 6], b' ' | b'\t'))
        || b[i..].starts_with(b"\\. ")
}

/// Split `src` into statements.
pub fn read(src: &str, flavor: Flavor) -> Script {
    let mut r = Reader {
        src,
        b: src.as_bytes(),
        flavor,
        script: Script::default(),
        delim: b";".to_vec(),
        i: 0,
        unit_start: 0,
        code: None,
        in_exec: false,
        line_start: true,
    };
    while r.i < r.b.len() {
        r.step();
    }
    if let Some(code) = r.code {
        r.script.units.push(Unit {
            start: r.unit_start,
            code,
            end: r.b.len(),
        });
    }
    r.script
}

/// [`read`]'s state: where it is, the terminator in force, the statement being read.
struct Reader<'a> {
    src: &'a str,
    b: &'a [u8],
    flavor: Flavor,
    script: Script,
    delim: Vec<u8>,
    i: usize,
    unit_start: usize,
    /// The first byte of code of the statement being read.
    code: Option<usize>,
    in_exec: bool,
    line_start: bool,
}

impl Reader<'_> {
    fn step(&mut self) {
        let c = self.b[self.i];
        if c.is_ascii_whitespace() {
            self.line_start |= c == b'\n';
            self.i += 1;
            return;
        }
        // An installer's `-- VMYSQL…` marker is whitespace: the statement behind it is code.
        if std::mem::take(&mut self.line_start)
            && !self.in_exec
            && let Some(end) = mysql_directive_at(self.b, self.i)
        {
            self.i = end;
            return;
        }
        if self.client_command() {
            return;
        }
        if !self.in_exec && self.b[self.i..].starts_with(&self.delim) {
            self.terminate();
            return;
        }
        self.code_or_skip(c);
    }

    /// A `DELIMITER` or `source` line at a statement's start: recorded, and `true`.
    fn client_command(&mut self) -> bool {
        if self.code.is_some() || self.in_exec {
            return false;
        }
        let delimiter = delimiter_command_at(self.b, self.i);
        if !delimiter && !source_command_at(self.b, self.i) {
            return false;
        }
        let end = (self.i..self.b.len())
            .find(|&j| self.b[j] == b'\n')
            .unwrap_or(self.b.len());
        if delimiter {
            let new = self.src[self.i + 9..end]
                .split_whitespace()
                .next()
                .unwrap_or(";");
            self.delim = new.as_bytes().to_vec();
            self.script.delimiter_lines.push((self.i, end));
        } else {
            self.script.client_commands.push((self.i, end));
        }
        self.i = end;
        self.unit_start = end;
        true
    }

    /// The terminator at `i` ends the statement being read.
    fn terminate(&mut self) {
        if let Some(code) = self.code.take() {
            self.script.units.push(Unit {
                start: self.unit_start,
                code,
                end: self.i,
            });
        }
        if self.delim != b";" {
            self.script
                .custom_terminators
                .push((self.i, self.i + self.delim.len()));
        }
        self.i += self.delim.len();
        self.unit_start = self.i;
    }

    /// A string, comment or executable-comment marker skipped; or one byte of code.
    fn code_or_skip(&mut self, c: u8) {
        match non_code(self.b, self.i, self.flavor, self.in_exec) {
            Some(NonCode::ExecOpen(end)) => {
                self.in_exec = true;
                self.code.get_or_insert(self.i);
                self.i = end;
            }
            Some(NonCode::Skip(end)) => {
                if self.in_exec && c == b'*' {
                    self.in_exec = false;
                } else if matches!(c, b'\'' | b'"' | b'`') {
                    self.code.get_or_insert(self.i);
                }
                self.i = end;
            }
            None => {
                self.code.get_or_insert(self.i);
                // A custom terminator may also end a statement inside an executable comment
                // (`mysqldump` writes `/*!50003 CREATE … END */;;`).
                if self.in_exec && self.delim != b";" && self.b[self.i..].starts_with(&self.delim) {
                    self.terminate();
                } else {
                    self.i += 1;
                }
            }
        }
    }
}

/// Whether a line opens with Dolibarr's installer directive `-- VMYSQL…` (`-- VMYSQL4.1 ALTER …`):
/// a statement the installer runs on MySQL only, written behind a comment marker so that other
/// engines skip it. Returns the marker's end.
fn mysql_directive_at(b: &[u8], i: usize) -> Option<usize> {
    let rest = &b[i..];
    let after = if rest.starts_with(b"-- ") {
        3
    } else if rest.starts_with(b"--") {
        2
    } else {
        return None;
    };
    if !rest[after..].starts_with(b"VMYSQL") {
        return None;
    }
    let mut j = i + after + 6;
    while j < b.len() && !b[j].is_ascii_whitespace() {
        j += 1;
    }
    Some(j)
}

/// Executable-comment markers and installer directives (at a line's first byte of code) blanked.
fn blank_markers(b: &[u8], out: &mut [u8], flavor: Flavor) {
    let mut i = 0;
    let mut in_exec = false;
    let mut line_start = true;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if line_start && !c.is_ascii_whitespace() {
            line_start = false;
            if let Some(end) = mysql_directive_at(b, i) {
                blank(out, i, end);
                i = end;
                continue;
            }
        }
        i = match non_code(b, i, flavor, in_exec) {
            Some(NonCode::ExecOpen(end)) => {
                in_exec = true;
                blank(out, i, end);
                end
            }
            Some(NonCode::Skip(end)) => {
                if in_exec && c == b'*' {
                    in_exec = false;
                    blank(out, i, end);
                }
                // A comment or string may span lines: what follows it is not a line's start.
                line_start = b[i..end].ends_with(b"\n");
                end
            }
            None => i + 1,
        };
    }
}

/// `src` as a SQL grammar can read it, byte for byte the same length: `DELIMITER` lines blanked,
/// each custom terminator replaced by `;` and spaces, executable-comment markers blanked (their
/// content kept), and an installer's `-- VMYSQL…` marker blanked so the statement behind it is code.
pub fn same_length(src: &str, flavor: Flavor) -> String {
    let script = read(src, flavor);
    let b = src.as_bytes();
    let mut out = b.to_vec();
    for &(s, e) in script.delimiter_lines.iter().chain(&script.client_commands) {
        blank(&mut out, s, e);
    }
    for &(s, e) in &script.custom_terminators {
        blank(&mut out, s, e);
        out[s] = b';';
    }
    blank_markers(b, &mut out, flavor);
    String::from_utf8(out).expect("only ASCII bytes and whole characters are replaced")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<&str> {
        read(src, Flavor::MySql)
            .units
            .iter()
            .map(|u| u.text(src).trim_end())
            .collect()
    }

    #[test]
    fn semicolons_in_strings_and_comments_do_not_split() {
        let src = "SELECT ';' # ;\n; -- x;\nSELECT `a;b`;";
        assert_eq!(
            texts(src),
            ["SELECT ';' # ;\n", "SELECT `a;b`"].map(str::trim_end)
        );
    }

    #[test]
    fn delimiter_makes_a_stored_program_one_statement() {
        let src = "DELIMITER $$\nCREATE PROCEDURE p()\nBEGIN\n  SELECT 1;\n  SELECT 2;\nEND $$\nDELIMITER ;\nSELECT 3;";
        let t = texts(src);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].starts_with("CREATE PROCEDURE") && t[0].ends_with("END"));
        assert_eq!(t[1], "SELECT 3");
    }

    #[test]
    fn mysqldump_trigger_inside_executable_comments() {
        let src = "DELIMITER ;;\n/*!50003 CREATE*/ /*!50017 DEFINER=`root`@`%`*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH ROW BEGIN\n SET NEW.x = 1;\nEND */;;\nDELIMITER ;\n";
        let s = read(src, Flavor::MySql);
        assert_eq!(s.units.len(), 1);
        let same = same_length(src, Flavor::MySql);
        assert_eq!(same.len(), src.len());
        assert!(same.contains("CREATE") && !same.contains("/*!") && !same.contains("DELIMITER"));
        assert!(same.contains("END   ;"), "{same}");
    }

    #[test]
    fn installer_directives_become_code() {
        let src = "-- VMYSQL4.1 ALTER TABLE t MODIFY a int;\n-- VPGSQL8.2 ALTER TABLE t ALTER COLUMN a TYPE int;\n";
        let same = same_length(src, Flavor::MySql);
        assert!(same.starts_with("             ALTER TABLE t MODIFY"));
        assert!(same.contains("-- VPGSQL8.2"));
        assert_eq!(read(&same, Flavor::MySql).units.len(), 1);
        let indented = same_length("  -- VMYSQL4.1 SELECT 1;\n", Flavor::MySql);
        assert!(
            indented.starts_with("               SELECT 1;"),
            "{indented:?}"
        );
        // Read from the text as written, too.
        let units = read(src, Flavor::MySql).units;
        assert_eq!(units.len(), 1);
        assert!(units[0].text(src).starts_with("ALTER TABLE t MODIFY"));
    }
}
