//! MySQL and MariaDB tokens with byte spans.
//!
//! Quoting follows MySQL's default `sql_mode`: `'…'` and `"…"` are strings, in which a backslash
//! escapes the next character and a doubled quote is an escaped one; `` `…` `` is a name, with a
//! doubled backtick inside. Comments are `#` to the end of the line, `-- ` only when the two dashes
//! are followed by whitespace or the end of input (`--1` is an expression), and `/* … */`, which
//! does **not** nest.
//!
//! An *executable comment* `/*! … */` or `/*!50100 … */` is SQL for MySQL: its markers are skipped
//! and its content is tokenised. `/*M! … */` is the same for MariaDB only; under MySQL it is a
//! comment. Comments are not tokens: their bytes are skipped, so a token's span always cites the
//! text as written.

/// Which server's reading of the text: they differ only in `/*M! … */`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Flavor {
    #[default]
    MySql,
    MariaDb,
}

impl Flavor {
    /// The flavour a dialect name selects: `mariadb` is MariaDB, anything else MySQL.
    pub fn of(dialect: &str) -> Self {
        if dialect.eq_ignore_ascii_case("mariadb") {
            Self::MariaDb
        } else {
            Self::MySql
        }
    }
}

/// What a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A keyword or an unquoted name: `SELECT`, `film_id`, `$x`.
    Word,
    /// `` `name` ``.
    Quoted,
    /// `'text'` or `"text"`.
    Str,
    /// `42`, `1.5e3`, `0x1F`.
    Number,
    /// A user or system variable: `@total`, `@'a b'`, `@@session.sql_mode`.
    Var,
    /// A two- or three-character operator: `:=`, `<=>`, `<=`, `>=`, `<>`, `!=`, `||`, `&&`, `->`,
    /// `->>`, `<<`, `>>`.
    Op,
    /// One punctuation character.
    Punct,
}

/// One token: its kind and its byte range `[start, end)` in the lexed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tok {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

impl Tok {
    /// The token's text.
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    /// Whether this is the word `w`, case-insensitively.
    pub fn is(&self, src: &str, w: &str) -> bool {
        self.kind == Kind::Word && self.text(src).eq_ignore_ascii_case(w)
    }

    /// Whether this is the punctuation character `c`.
    pub fn is_punct(&self, src: &str, c: u8) -> bool {
        self.kind == Kind::Punct && src.as_bytes()[self.start] == c
    }

    /// Whether this is the operator `op`.
    pub fn is_op(&self, src: &str, op: &str) -> bool {
        self.kind == Kind::Op && self.text(src) == op
    }

    /// A name as MySQL compares it: backticks removed (` `` ` → `` ` ``).
    pub fn name(&self, src: &str) -> String {
        let t = self.text(src);
        match self.kind {
            Kind::Quoted => t[1..t.len().saturating_sub(1).max(1)].replace("``", "`"),
            _ => t.to_string(),
        }
    }

    /// A string literal's value: quotes removed, doubled quotes and backslash escapes resolved.
    pub fn string_value(&self, src: &str) -> String {
        unquote(self.text(src))
    }
}

/// The value of a quoted string as written (`'it''s'`, `"a\nb"`).
pub fn unquote(t: &str) -> String {
    let mut chars = t.chars();
    let Some(q) = chars.next() else {
        return String::new();
    };
    let body: Vec<char> = chars.collect();
    let body = if body.last() == Some(&q) {
        &body[..body.len() - 1]
    } else {
        &body[..]
    };
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        if c == '\\' && i + 1 < body.len() {
            out.push(match body[i + 1] {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                'Z' => '\u{1a}',
                other => other,
            });
            i += 2;
        } else if c == q && body.get(i + 1) == Some(&q) {
            out.push(q);
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// True for a byte that may continue an unquoted MySQL name.
pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || b >= 0x80
}

/// What starts at a byte that is not code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonCode {
    /// A string, a backtick name or a comment, ending just before this index.
    Skip(usize),
    /// The opening marker of an executable comment, ending just before this index: what follows
    /// is code, up to the matching `*/`.
    ExecOpen(usize),
}

/// What opens at `i`, if it is not plain code. `in_exec` says an executable comment is open, in
/// which case `*/` closes it (and is reported as `Skip`). Unterminated constructs end at the end of
/// input, so a caller always makes progress.
pub fn non_code(b: &[u8], i: usize, flavor: Flavor, in_exec: bool) -> Option<NonCode> {
    match b[i] {
        b'\'' => Some(NonCode::Skip(quoted_end(b, i + 1, b'\''))),
        b'"' => Some(NonCode::Skip(quoted_end(b, i + 1, b'"'))),
        b'`' => Some(NonCode::Skip(backtick_end(b, i + 1))),
        b'#' => Some(NonCode::Skip(line_end(b, i))),
        b'-' if is_dash_comment(b, i) => Some(NonCode::Skip(line_end(b, i))),
        b'*' if in_exec && b.get(i + 1) == Some(&b'/') => Some(NonCode::Skip(i + 2)),
        b'/' if b.get(i + 1) == Some(&b'*') => Some(block_or_exec(b, i, flavor)),
        _ => None,
    }
}

/// `--` followed by whitespace, a control character or the end of input; or `--` opening a line
/// and followed by a letter (`--Dictionary of …`). The server reads the latter as code, but
/// scripts are run by installers and clients that drop such lines (Dolibarr's `run_sql` drops
/// every line starting with `--`), and a line that starts `--word` is never a statement.
fn is_dash_comment(b: &[u8], i: usize) -> bool {
    if b.get(i + 1) != Some(&b'-') {
        return false;
    }
    match b.get(i + 2) {
        None => true,
        Some(c) if c.is_ascii_whitespace() || *c < 0x20 => true,
        Some(c) if c.is_ascii_alphabetic() || *c == b'-' || *c == b'=' => b[..i]
            .iter()
            .rev()
            .take_while(|x| **x != b'\n')
            .all(u8::is_ascii_whitespace),
        _ => false,
    }
}

/// `/*` at `i`: an executable comment's opening marker, or a whole ordinary comment.
fn block_or_exec(b: &[u8], i: usize, flavor: Flavor) -> NonCode {
    let digits = |from: usize| {
        let mut j = from;
        while j < b.len() && j - from < 6 && b[j].is_ascii_digit() {
            j += 1;
        }
        j
    };
    match (b.get(i + 2), b.get(i + 3)) {
        (Some(b'!'), _) => NonCode::ExecOpen(digits(i + 3)),
        (Some(b'M'), Some(b'!')) if flavor == Flavor::MariaDb => NonCode::ExecOpen(digits(i + 4)),
        _ => {
            let mut j = i + 2;
            while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                j += 1;
            }
            NonCode::Skip((j + 2).min(b.len()))
        }
    }
}

/// Past the closing quote of a string whose body starts at `i`: a backslash escapes the next byte,
/// a doubled quote is an escaped one.
fn quoted_end(b: &[u8], mut i: usize, q: u8) -> usize {
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 2;
        } else if b[i] == q {
            if b.get(i + 1) == Some(&q) {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    b.len()
}

/// Past the closing backtick of a name whose body starts at `i` (no backslash escapes).
fn backtick_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        if b[i] == b'`' {
            if b.get(i + 1) == Some(&b'`') {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    b.len()
}

/// The index of the line break ending the line at `i` (or the end of input).
fn line_end(b: &[u8], i: usize) -> usize {
    (i..b.len()).find(|&j| b[j] == b'\n').unwrap_or(b.len())
}

const OPS: [&str; 13] = [
    "<=>", "->>", ":=", "<=", ">=", "<>", "!=", "||", "&&", "->", "<<", ">>", "==",
];

/// Every token of `src`, comments skipped and executable comments read as code.
pub fn tokens(src: &str, flavor: Flavor) -> Vec<Tok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut in_exec = false;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match non_code(b, i, flavor, in_exec) {
            Some(NonCode::ExecOpen(end)) => {
                in_exec = true;
                i = end;
                continue;
            }
            Some(NonCode::Skip(end)) => {
                if in_exec && c == b'*' {
                    in_exec = false;
                } else if matches!(c, b'\'' | b'"') {
                    out.push(Tok {
                        kind: Kind::Str,
                        start: i,
                        end,
                    });
                } else if c == b'`' {
                    out.push(Tok {
                        kind: Kind::Quoted,
                        start: i,
                        end,
                    });
                }
                i = end;
                continue;
            }
            None => {}
        }
        let (kind, end) = scan(b, i);
        out.push(Tok {
            kind,
            start: i,
            end,
        });
        i = end;
    }
    out
}

/// One code token at `i`.
fn scan(b: &[u8], i: usize) -> (Kind, usize) {
    let c = b[i];
    if c == b'@' {
        return (Kind::Var, variable_end(b, i));
    }
    if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
        return number(b, i);
    }
    if is_word_byte(c) {
        return (Kind::Word, while_from(b, i, word_byte));
    }
    if let Some(op) = OPS.iter().find(|op| b[i..].starts_with(op.as_bytes())) {
        return (Kind::Op, i + op.len());
    }
    // One character, whole (a multi-byte character outside a name is still one token).
    let len = (2..=4)
        .rev()
        .find_map(|n| std::str::from_utf8(&b[i..(i + n).min(b.len())]).ok())
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    (Kind::Punct, i + len)
}

/// The first index at or after `from` where `keep` fails.
fn while_from(b: &[u8], from: usize, keep: impl Fn(&u8) -> bool) -> usize {
    (from..b.len()).find(|&j| !keep(&b[j])).unwrap_or(b.len())
}

/// [`is_word_byte`] by reference, for [`while_from`].
fn word_byte(b: &u8) -> bool {
    is_word_byte(*b)
}

/// Past `@name`, `@@scope.name`, `@'quoted'` or `` @`quoted` `` at `i`.
fn variable_end(b: &[u8], i: usize) -> usize {
    let j = if b.get(i + 1) == Some(&b'@') {
        i + 2
    } else {
        i + 1
    };
    match b.get(j) {
        Some(q @ (b'\'' | b'"')) => quoted_end(b, j + 1, *q),
        Some(b'`') => backtick_end(b, j + 1),
        _ => while_from(b, j, |x| word_byte(x) || *x == b'.'),
    }
}

/// A number at `i` (`42`, `1.5e3`, `0x1F`, `0b101`), or a name that starts with digits
/// (`1st_quarter`, which MySQL allows).
fn number(b: &[u8], i: usize) -> (Kind, usize) {
    let mut j = if b[i] == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X' | b'b' | b'B')) {
        while_from(b, i + 2, u8::is_ascii_alphanumeric)
    } else {
        let mantissa = while_from(b, i, |x| x.is_ascii_digit() || *x == b'.');
        let exponent = matches!(b.get(mantissa), Some(b'e' | b'E'))
            && b.get(mantissa + 1)
                .is_some_and(|d| d.is_ascii_digit() || matches!(d, b'+' | b'-'));
        if exponent {
            while_from(b, mantissa + 2, u8::is_ascii_digit)
        } else {
            mantissa
        }
    };
    if j < b.len() && is_word_byte(b[j]) && !b[i..j].contains(&b'.') {
        j = while_from(b, j, word_byte);
        return (Kind::Word, j);
    }
    (Kind::Number, j)
}

/// `src` with every comment blanked (line breaks kept) and executable-comment markers blanked
/// (their content kept), byte for byte the same length: every offset and line downstream is the
/// file's own. Strings and names are untouched.
pub fn mask_comments(src: &str, flavor: Flavor) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    let mut in_exec = false;
    while i < b.len() {
        match non_code(b, i, flavor, in_exec) {
            Some(NonCode::ExecOpen(end)) => {
                in_exec = true;
                blank(&mut out, i, end);
                i = end;
            }
            Some(NonCode::Skip(end)) => {
                let c = b[i];
                if in_exec && c == b'*' {
                    in_exec = false;
                    blank(&mut out, i, end);
                } else if matches!(c, b'#' | b'-' | b'/') {
                    blank(&mut out, i, end);
                }
                i = end;
            }
            None => i += 1,
        }
    }
    String::from_utf8(out).expect("only ASCII bytes and whole characters are blanked")
}

/// Spaces over `[start, end)`, line breaks kept. A multi-byte character becomes as many spaces as
/// it has bytes, so the result stays valid UTF-8 and the same length.
pub fn blank(out: &mut [u8], start: usize, end: usize) {
    for c in &mut out[start..end] {
        if *c != b'\n' && *c != b'\r' {
            *c = b' ';
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, flavor: Flavor) -> Vec<&str> {
        tokens(src, flavor).iter().map(|t| t.text(src)).collect()
    }

    #[test]
    fn strings_take_backslash_and_doubled_quote_escapes() {
        let src = r#"SELECT 'it''s', 'a\'b', "say \"hi\"" FROM t"#;
        let toks = tokens(src, Flavor::MySql);
        let strs: Vec<_> = toks.iter().filter(|t| t.kind == Kind::Str).collect();
        assert_eq!(strs.len(), 3);
        assert_eq!(strs[0].string_value(src), "it's");
        assert_eq!(strs[1].string_value(src), "a'b");
        assert_eq!(strs[2].string_value(src), "say \"hi\"");
    }

    #[test]
    fn backtick_names_and_comment_forms() {
        let src = "SELECT `a``b` # c\n, x -- d\n, y --1\n/* e */ FROM t";
        assert_eq!(
            texts(src, Flavor::MySql),
            [
                "SELECT", "`a``b`", ",", "x", ",", "y", "-", "-", "1", "FROM", "t"
            ]
        );
        assert_eq!(tokens(src, Flavor::MySql)[1].name(src), "a`b");
    }

    #[test]
    fn executable_comments_are_code_and_mariadb_ones_only_for_mariadb() {
        let src = "CREATE TABLE t (a int) /*!50100 ENGINE=InnoDB */ /*M!100100 PAGE_CHECKSUM=1 */;";
        let my = texts(src, Flavor::MySql);
        assert!(my.contains(&"ENGINE") && !my.contains(&"PAGE_CHECKSUM"));
        let maria = texts(src, Flavor::MariaDb);
        assert!(maria.contains(&"ENGINE") && maria.contains(&"PAGE_CHECKSUM"));
    }

    #[test]
    fn variables_and_operators() {
        let src = "SET @a := @@session.sql_mode, @`b c` = 1 <=> 2";
        let toks = tokens(src, Flavor::MySql);
        let kinds: Vec<_> = toks.iter().map(|t| (t.kind, t.text(src))).collect();
        assert!(kinds.contains(&(Kind::Var, "@a")));
        assert!(kinds.contains(&(Kind::Op, ":=")));
        assert!(kinds.contains(&(Kind::Var, "@@session.sql_mode")));
        assert!(kinds.contains(&(Kind::Var, "@`b c`")));
        assert!(kinds.contains(&(Kind::Op, "<=>")));
    }

    #[test]
    fn a_dash_dash_word_line_is_a_comment_but_minus_minus_one_is_code() {
        let src = "--Dictionary of types\nSELECT 1\n--1";
        assert_eq!(texts(src, Flavor::MySql), ["SELECT", "1", "-", "-", "1"]);
    }

    #[test]
    fn mask_keeps_length_lines_and_executable_content() {
        let src = "a /*!40101 SET x=1 */; # é\nb -- c\n/* d\ne */ 'f -- g'";
        let m = mask_comments(src, Flavor::MySql);
        assert_eq!(m.len(), src.len());
        assert_eq!(m.matches('\n').count(), src.matches('\n').count());
        assert!(m.contains("SET x=1"));
        assert!(!m.contains("/*!") && !m.contains("*/") && !m.contains('é'));
        assert!(m.contains("'f -- g'"));
    }
}
