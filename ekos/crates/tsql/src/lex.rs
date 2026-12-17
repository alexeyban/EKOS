//! T-SQL tokens with byte spans.
//!
//! Quoting follows SQL Server: `'…'` with `''` as an escaped quote (a backslash is an ordinary
//! character), `N'…'` the same, `[…]` with `]]` as an escaped bracket, `"…"` with `""`. Block
//! comments **nest** (`/* a /* b */ c */` is one comment), unlike Oracle's. Comments are not
//! tokens; their bytes are simply skipped, so a token's span always cites the text as written.

/// What a token is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A keyword or an unquoted name: `SELECT`, `dbo`, `@id`, `@@ROWCOUNT`, `#tmp`.
    Word,
    /// `[name]` or `"name"`.
    Quoted,
    /// `'text'` or `N'text'`.
    Str,
    /// `42`, `1.5e3`, `0x1F`, `$12.50`.
    Number,
    /// One punctuation character: `( ) , ; . = + - * / < > ! % & | ^ ~ :`.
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

    /// A name as T-SQL compares it: brackets and quotes removed (`]]` → `]`).
    pub fn name(&self, src: &str) -> String {
        let t = self.text(src);
        match self.kind {
            Kind::Quoted if t.starts_with('[') => {
                t[1..t.len().saturating_sub(1).max(1)].replace("]]", "]")
            }
            Kind::Quoted => t[1..t.len().saturating_sub(1).max(1)].replace("\"\"", "\""),
            _ => t.to_string(),
        }
    }
}

/// True for a byte that may continue an unquoted T-SQL name.
pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'@' | b'#' | b'$') || b >= 0x80
}

/// The index just past the string, bracketed name, quoted name or comment opening at `i`, or
/// `None` when `b[i]` opens none. Unterminated constructs end at the end of input, so a caller
/// always makes progress.
pub fn skip_non_code(b: &[u8], i: usize) -> Option<usize> {
    match b[i] {
        b'\'' => Some(quoted_end(b, i + 1, b'\'')),
        b'"' => Some(quoted_end(b, i + 1, b'"')),
        b'[' => Some(quoted_end(b, i + 1, b']')),
        b'-' if b.get(i + 1) == Some(&b'-') => Some(line_end(b, i)),
        b'/' if b.get(i + 1) == Some(&b'*') => Some(block_comment_end(b, i)),
        _ => None,
    }
}

/// Past the closing `close` of a construct whose body starts at `i`; a doubled `close` is an
/// escaped one.
fn quoted_end(b: &[u8], mut i: usize, close: u8) -> usize {
    while i < b.len() {
        if b[i] == close {
            if b.get(i + 1) == Some(&close) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    b.len()
}

/// The index of the line break ending the line at `i` (not past it), or the end of input.
pub fn line_end(b: &[u8], i: usize) -> usize {
    b[i..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| i + p)
}

/// Past the `*/` closing the block comment opening at `i`, counting nested `/*`.
fn block_comment_end(b: &[u8], i: usize) -> usize {
    let mut depth = 0usize;
    let mut j = i;
    while j + 1 < b.len() {
        if b[j] == b'/' && b[j + 1] == b'*' {
            depth += 1;
            j += 2;
        } else if b[j] == b'*' && b[j + 1] == b'/' {
            depth -= 1;
            j += 2;
            if depth == 0 {
                return j;
            }
        } else {
            j += 1;
        }
    }
    b.len()
}

/// Every token of `src`, comments and whitespace skipped.
pub fn tokens(src: &str) -> Vec<Tok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if let Some(next) = skip_space(b, i) {
            i = next;
            continue;
        }
        let (kind, end) = token_at(src, i);
        if let Some(kind) = kind {
            out.push(Tok {
                kind,
                start: i,
                end,
            });
        }
        i = end;
    }
    out
}

/// Past whitespace or a byte-order mark at `i`, or `None`.
fn skip_space(b: &[u8], i: usize) -> Option<usize> {
    if b[i].is_ascii_whitespace() {
        Some(i + 1)
    } else if b[i] == 0xEF && b.get(i + 1..i + 3) == Some(&[0xBB, 0xBF]) {
        Some(i + 3)
    } else {
        None
    }
}

/// The token starting at `i` (`None` for a comment) and the index past it.
fn token_at(src: &str, i: usize) -> (Option<Kind>, usize) {
    let b = src.as_bytes();
    let c = b[i];
    // `N'…'` is one string token.
    if matches!(c, b'n' | b'N')
        && b.get(i + 1) == Some(&b'\'')
        && (i == 0 || !is_word_byte(b[i - 1]))
    {
        return (Some(Kind::Str), quoted_end(b, i + 2, b'\''));
    }
    if let Some(end) = skip_non_code(b, i) {
        let kind = match c {
            b'\'' => Some(Kind::Str),
            b'"' | b'[' => Some(Kind::Quoted),
            _ => None,
        };
        return (kind, end);
    }
    let digit_next = b.get(i + 1).is_some_and(u8::is_ascii_digit);
    if c.is_ascii_digit() || (matches!(c, b'.' | b'$') && digit_next) {
        return (Some(Kind::Number), number_end(b, i));
    }
    if is_word_byte(c) {
        let mut j = i;
        while j < b.len() && is_word_byte(b[j]) {
            j += 1;
        }
        return (Some(Kind::Word), j);
    }
    // One punctuation character; a multi-byte character outside a name is one token.
    (
        Some(Kind::Punct),
        i + src[i..].chars().next().map_or(1, char::len_utf8),
    )
}

/// Past the number at `i`: `42`, `1.5e-3`, `$12.50`, `0x1F`.
fn number_end(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    if b[i] == b'0' && matches!(b.get(j), Some(b'x' | b'X')) {
        j += 1;
        while j < b.len() && b[j].is_ascii_hexdigit() {
            j += 1;
        }
        return j;
    }
    while j < b.len() {
        let d = b[j];
        let exponent_sign = matches!(d, b'+' | b'-') && matches!(b[j - 1], b'e' | b'E');
        if d.is_ascii_digit() || d == b'.' || matches!(d, b'e' | b'E') || exponent_sign {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// `src` with every comment replaced by spaces (line breaks kept), the same length, so offsets
/// still index the original text.
pub fn mask_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        match skip_non_code(b, i) {
            Some(end) if matches!(b[i], b'-' | b'/') => {
                for o in &mut out[i..end] {
                    if *o != b'\n' && *o != b'\r' {
                        *o = b' ';
                    }
                }
                i = end;
            }
            Some(end) => i = end,
            None => i += 1,
        }
    }
    // Only ASCII bytes were replaced, and only inside comments, whole characters at a time.
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<&str> {
        tokens(src).iter().map(|t| t.text(src)).collect()
    }

    #[test]
    fn strings_names_and_variables_are_single_tokens() {
        let src =
            "SELECT N'it''s', [a]]b], \"q\"\"x\", @id, @@ROWCOUNT, #t, 0x1F, 1.5e-3 FROM dbo.t";
        assert_eq!(
            texts(src),
            [
                "SELECT",
                "N'it''s'",
                ",",
                "[a]]b]",
                ",",
                "\"q\"\"x\"",
                ",",
                "@id",
                ",",
                "@@ROWCOUNT",
                ",",
                "#t",
                ",",
                "0x1F",
                ",",
                "1.5e-3",
                "FROM",
                "dbo",
                ".",
                "t"
            ]
        );
        let t = tokens(src);
        assert_eq!(t[3].name(src), "a]b");
        assert_eq!(t[5].name(src), "q\"x");
    }

    /// SQL Server's block comments nest; Oracle's do not (RFC 0210).
    #[test]
    fn block_comments_nest_and_line_comments_end_at_the_line() {
        let src = "a /* x /* y */ still comment */ b -- c\nd";
        assert_eq!(texts(src), ["a", "b", "d"]);
        let masked = mask_comments(src);
        assert_eq!(masked.len(), src.len());
        assert_eq!(texts(&masked), ["a", "b", "d"]);
    }

    #[test]
    fn a_byte_order_mark_is_not_a_token() {
        assert_eq!(
            texts("\u{feff}CREATE PROC p AS SELECT 1"),
            ["CREATE", "PROC", "p", "AS", "SELECT", "1"]
        );
    }

    #[test]
    fn a_backslash_does_not_escape_a_quote() {
        assert_eq!(texts(r"SELECT 'a\' , 2"), ["SELECT", r"'a\'", ",", "2"]);
    }
}
