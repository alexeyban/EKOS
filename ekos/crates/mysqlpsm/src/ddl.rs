//! MySQL DDL: the rewrites `sqlparser` 0.53's `MySqlDialect` needs, and what a `CREATE TABLE`
//! states that its AST drops.
//!
//! [`rewrite`] is line-preserving and applied one statement at a time. Each rule exists because
//! the RFC 0323 corpus measured it (Dolibarr 24.0.4, Sakila, `mysqldump` output):
//!
//! | Form | Rewrite |
//! |---|---|
//! | `DOUBLE(24,8)`, `FLOAT(6,2)`, `REAL(p,s)` (deprecated precision and scale) | the `(p,s)` blanked; [`create_tables`] keeps the type as written |
//! | `ALTER TABLE t DROP {INDEX\|KEY\|FOREIGN KEY} name` | `DROP CONSTRAINT name` |
//! | installer placeholders `__ENCRYPT('x')__` (Dolibarr) | the markers blanked, the argument kept |
//! | `@v := expr` in a query; `SET @v := x` | the assignment blanked; `:=` as `=` |
//! | `CREATE ALGORITHM=… DEFINER=… SQL SECURITY … VIEW` | the clauses blanked |
//! | `DROP INDEX i ON t` | `ON t` blanked |
//! | index prefix lengths `KEY k (col(255))` | the `(255)` blanked |
//! | `ALTER TABLE … MODIFY c VARCHAR(20) COLLATE x` / `CHARACTER SET x` | the clause blanked |
//! | multi-table `UPDATE a, b SET …` | the comma written as `CROSS JOIN` |
//! | `SRID 0` on a spatial column, `BINARY` after a character type | blanked |
//! | `CREATE DATABASE x DEFAULT CHARACTER SET … DEFAULT ENCRYPTION='N'` | the options blanked |
//!
//! [`is_dump_control`] names the statements with no schema in them (`LOCK TABLES`,
//! `SET @@GLOBAL.GTID_PURGED=…`, `ALTER TABLE t DISABLE KEYS`), which the dialect blanks.

use crate::lex::{Flavor, Kind, Tok, tokens, unquote};

/// One replacement: `[start, end)` becomes `with`.
struct Edit {
    start: usize,
    end: usize,
    with: String,
}

fn apply(stmt: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| e.start);
    let mut out = String::with_capacity(stmt.len());
    let mut at = 0;
    for e in edits {
        if e.start < at {
            continue;
        }
        out.push_str(&stmt[at..e.start]);
        out.push_str(&e.with);
        at = e.end;
    }
    out.push_str(&stmt[at..]);
    out
}

/// Spaces for `[start, end)` of `s`, line breaks kept.
fn spaces(s: &str, start: usize, end: usize) -> String {
    s[start..end]
        .chars()
        .map(|c| if c == '\n' || c == '\r' { c } else { ' ' })
        .collect()
}

fn blank_edit(s: &str, start: usize, end: usize) -> Edit {
    // A multi-byte character becomes one space: the text stays line-preserving, not same-length.
    Edit {
        start,
        end,
        with: spaces(s, start, end),
    }
}

/// The index of the `)` closing the `(` at `open`.
fn closing(src: &str, toks: &[Tok], open: usize) -> usize {
    let mut depth = 0i32;
    for (j, t) in toks.iter().enumerate().skip(open) {
        if t.is_punct(src, b'(') {
            depth += 1;
        } else if t.is_punct(src, b')') {
            depth -= 1;
            if depth == 0 {
                return j;
            }
        }
    }
    toks.len().saturating_sub(1)
}

/// One statement and its tokens, for the rules.
struct St<'a> {
    s: &'a str,
    toks: &'a [Tok],
}

impl St<'_> {
    fn is(&self, k: usize, w: &str) -> bool {
        self.toks.get(k).is_some_and(|t| t.is(self.s, w))
    }

    fn punct(&self, k: usize, c: u8) -> bool {
        self.toks.get(k).is_some_and(|t| t.is_punct(self.s, c))
    }

    fn blank(&self, a: usize, b: usize) -> Edit {
        blank_edit(self.s, self.toks[a].start, self.toks[b].end)
    }

    fn replace(&self, a: usize, b: usize, with: &str) -> Edit {
        Edit {
            start: self.toks[a].start,
            end: self.toks[b].end,
            with: with.into(),
        }
    }
}

/// One statement rewritten so `sqlparser`'s `MySqlDialect` reads it, line breaks kept.
pub fn rewrite(stmt: &str, flavor: Flavor) -> String {
    let toks = tokens(stmt, flavor);
    let st = St {
        s: stmt,
        toks: &toks,
    };
    let (is_alter, is_set) = (st.is(0, "ALTER"), st.is(0, "SET"));
    let mut edits = vec![];
    for k in 0..toks.len() {
        edits.extend(float_precision(&st, k));
        if is_alter {
            edits.extend(drop_key(&st, k));
        }
        edits.extend(placeholder(&st, k));
        edits.extend(assignment(&st, k, is_set));
    }
    edits.extend(view_header(stmt, &toks));
    edits.extend(more_forms(&st));
    apply(stmt, edits)
}

/// `DOUBLE(24,8)`: precision and scale on a floating type, blanked.
fn float_precision(st: &St<'_>, k: usize) -> Option<Edit> {
    let floating = ["FLOAT", "DOUBLE", "REAL", "PRECISION"]
        .iter()
        .any(|w| st.is(k, w));
    if !floating || !st.punct(k + 1, b'(') {
        return None;
    }
    let close = closing(st.s, st.toks, k + 1);
    let commas = (k + 1..close).filter(|&j| st.punct(j, b',')).count();
    (commas == 1).then(|| st.blank(k + 1, close))
}

/// `ALTER TABLE t DROP INDEX x`, `DROP KEY x`, `DROP FOREIGN KEY x` as `DROP CONSTRAINT x`.
fn drop_key(st: &St<'_>, k: usize) -> Option<Edit> {
    if !st.is(k, "DROP") {
        return None;
    }
    if st.is(k + 1, "INDEX") || st.is(k + 1, "KEY") {
        return Some(st.replace(k + 1, k + 1, "CONSTRAINT"));
    }
    (st.is(k + 1, "FOREIGN") && st.is(k + 2, "KEY")).then(|| st.replace(k + 1, k + 2, "CONSTRAINT"))
}

/// `__ENCRYPT('x')__`: an installer's placeholder around a value, its markers blanked.
fn placeholder(st: &St<'_>, k: usize) -> Vec<Edit> {
    let t = &st.toks[k];
    let opens = t.kind == Kind::Word
        && t.text(st.s).starts_with("__")
        && t.text(st.s).len() > 2
        && st
            .toks
            .get(k + 1)
            .is_some_and(|n| n.is_punct(st.s, b'(') && n.start == t.end);
    if !opens {
        return vec![];
    }
    let close = closing(st.s, st.toks, k + 1);
    let mut out = vec![st.blank(k, k)];
    let tail = st
        .toks
        .get(close + 1)
        .is_some_and(|x| x.text(st.s) == "__" && x.start == st.toks[close].end);
    if tail {
        out.push(st.blank(close + 1, close + 1));
    }
    out
}

/// `@v := expr`: blanked in a query; `:=` as `=` in a `SET`.
fn assignment(st: &St<'_>, k: usize, is_set: bool) -> Option<Edit> {
    if !st.toks[k].is_op(st.s, ":=") {
        return None;
    }
    if is_set {
        return Some(st.replace(k, k, " ="));
    }
    (k > 0 && st.toks[k - 1].kind == Kind::Var).then(|| st.blank(k - 1, k))
}

/// Whether a statement is dump or load control with no schema in it — `mysqldump`'s
/// `SET @@GLOBAL.GTID_PURGED=…`, `LOCK TABLES`, `UNLOCK TABLES`, `ALTER TABLE t DISABLE KEYS` —
/// which the grammar is spared. Counted by the caller, never read as schema.
pub fn is_dump_control(stmt: &str, flavor: Flavor) -> bool {
    let toks = tokens(stmt, flavor);
    let is = |k: usize, w: &str| toks.get(k).is_some_and(|t| t.is(stmt, w));
    let var = |k: usize| toks.get(k).map(|t| t.text(stmt).to_ascii_uppercase());
    (is(0, "SET")
        && var(1).is_some_and(|v| {
            v.starts_with("@@GLOBAL.GTID_PURGED") || v.starts_with("@@SESSION.SQL_LOG_BIN")
        }))
        || (is(0, "LOCK") && is(1, "TABLES"))
        || (is(0, "UNLOCK") && is(1, "TABLES"))
        || (is(0, "ALTER")
            && is(1, "TABLE")
            && (is(toks.len().wrapping_sub(2), "DISABLE")
                || is(toks.len().wrapping_sub(2), "ENABLE"))
            && is(toks.len().wrapping_sub(1), "KEYS")
            && toks.len() == 5)
}

/// The rules measured after the first round (RFC 0323 §1): `DROP INDEX i ON t`, index prefix
/// lengths `col(255)`, `COLLATE` / `CHARACTER SET` in `ALTER TABLE … MODIFY|CHANGE|ADD`, a
/// multi-table `UPDATE a, b SET`, `SRID n` on a spatial column, `CREATE DATABASE` options, and
/// `BINARY` after a character type.
fn more_forms(st: &St<'_>) -> Vec<Edit> {
    let n = st.toks.len();
    // `DROP INDEX i ON t`: the table blanked (the grammar takes `DROP INDEX i`).
    if st.is(0, "DROP") && st.is(1, "INDEX") && st.is(3, "ON") && n >= 5 {
        return vec![st.blank(3, n - 1)];
    }
    // `CREATE DATABASE x DEFAULT CHARACTER SET … COLLATE … DEFAULT ENCRYPTION='N'`.
    if st.is(0, "CREATE") && (st.is(1, "DATABASE") || st.is(1, "SCHEMA")) {
        let name = if st.is(2, "IF") { 5 } else { 2 };
        return if n > name + 1 {
            vec![st.blank(name + 1, n - 1)]
        } else {
            vec![]
        };
    }
    token_forms(st)
}

/// The rules of [`more_forms`] that apply token by token.
fn token_forms(st: &St<'_>) -> Vec<Edit> {
    let n = st.toks.len();
    let alter = st.is(0, "ALTER") && st.is(1, "TABLE");
    let update = st.is(0, "UPDATE");
    let mut edits = vec![];
    let mut k = 0;
    while k < n {
        if let Some((found, next)) = prefix_lengths(st, k) {
            edits.extend(found);
            k = next;
            continue;
        }
        if alter {
            edits.extend(alter_column_charset(st, k));
        }
        edits.extend(srid_or_binary(st, k));
        if update {
            match update_join(st, k) {
                Join::Stop => break,
                Join::Skip(next) => {
                    k = next;
                    continue;
                }
                Join::Edit(e) => edits.push(e),
                Join::None => {}
            }
        }
        k += 1;
    }
    edits
}

/// Prefix lengths inside a key-part list (`ADD INDEX i (col(255))`, `KEY k (a(10), b)`), blanked;
/// and the index after the list.
fn prefix_lengths(st: &St<'_>, k: usize) -> Option<(Vec<Edit>, usize)> {
    if !(st.is(k, "INDEX") || st.is(k, "KEY") || st.is(k, "UNIQUE")) {
        return None;
    }
    let open = (k + 1..(k + 4).min(st.toks.len())).find(|&j| st.punct(j, b'('))?;
    let close = closing(st.s, st.toks, open);
    let mut out = vec![];
    let mut j = open + 1;
    while j + 3 <= close {
        let prefix = matches!(st.toks[j].kind, Kind::Word | Kind::Quoted)
            && st.punct(j + 1, b'(')
            && st.toks[j + 2].kind == Kind::Number
            && st.punct(j + 3, b')');
        if prefix {
            out.push(st.blank(j + 1, j + 3));
            j += 4;
        } else {
            j += 1;
        }
    }
    Some((out, close + 1))
}

/// `MODIFY c VARCHAR(20) COLLATE x` / `CHARACTER SET x` in an `ALTER TABLE` (not the table's own
/// `DEFAULT CHARACTER SET` or `CONVERT TO CHARACTER SET`).
fn alter_column_charset(st: &St<'_>, k: usize) -> Option<Edit> {
    if st.is(k, "COLLATE") && k + 1 < st.toks.len() {
        return Some(st.blank(k, k + 1));
    }
    let column_charset = st.is(k, "CHARACTER")
        && st.is(k + 1, "SET")
        && k + 2 < st.toks.len()
        && !st.is(k.wrapping_sub(1), "DEFAULT")
        && !st.is(k.wrapping_sub(1), "TO");
    column_charset.then(|| st.blank(k, k + 2))
}

/// `SRID 0` on a spatial column; `VARCHAR(40) BINARY` (the binary collation of its character set).
fn srid_or_binary(st: &St<'_>, k: usize) -> Option<Edit> {
    if st.is(k, "SRID") && st.toks.get(k + 1).is_some_and(|n| n.kind == Kind::Number) {
        return Some(st.blank(k, k + 1));
    }
    let binary = st.is(k, "BINARY") && k > 0 && st.punct(k - 1, b')') && !st.punct(k + 1, b'(');
    binary.then(|| st.blank(k, k))
}

/// What a token of a multi-table `UPDATE` asks for.
enum Join {
    /// `SET`: the table list is over.
    Stop,
    /// A parenthesised group: continue after it.
    Skip(usize),
    /// A comma between tables, written as `CROSS JOIN`.
    Edit(Edit),
    None,
}

fn update_join(st: &St<'_>, k: usize) -> Join {
    if st.is(k, "SET") {
        Join::Stop
    } else if st.punct(k, b'(') {
        Join::Skip(closing(st.s, st.toks, k) + 1)
    } else if st.punct(k, b',') {
        Join::Edit(st.replace(k, k, " CROSS JOIN"))
    } else {
        Join::None
    }
}

/// `CREATE [OR REPLACE] [ALGORITHM = x] [DEFINER = u] [SQL SECURITY x] VIEW`: the middle blanked.
fn view_header(stmt: &str, toks: &[Tok]) -> Vec<Edit> {
    if !toks.first().is_some_and(|t| t.is(stmt, "CREATE")) {
        return vec![];
    }
    let Some(view) = toks.iter().take(16).position(|t| t.is(stmt, "VIEW")) else {
        return vec![];
    };
    let mut from = 1;
    if toks.get(1).is_some_and(|t| t.is(stmt, "OR")) {
        from = 3;
    }
    if view <= from {
        return vec![];
    }
    vec![blank_edit(stmt, toks[from].start, toks[view - 1].end)]
}

/// The text the view reader parses one `CREATE VIEW` at a time, byte for byte the same length as
/// `src`: comments and client commands blanked, executable comments opened, stored programs and
/// dump control blanked, and each view's `ALGORITHM=` / `DEFINER=` / `SQL SECURITY` blanked. Every
/// byte offset is the file's own.
pub fn views_same_length(src: &str, flavor: Flavor) -> String {
    let script = crate::script::read(src, flavor);
    let text = crate::lex::mask_comments(&crate::script::same_length(src, flavor), flavor);
    let mut out = text.clone().into_bytes();
    for u in &script.units {
        let stmt = &text[u.code..u.end];
        if crate::parse::defines_routine(stmt, flavor) || is_dump_control(stmt, flavor) {
            crate::lex::blank(&mut out, u.code, u.end);
            continue;
        }
        let toks = tokens(stmt, flavor);
        for e in view_header(stmt, &toks) {
            crate::lex::blank(&mut out, u.code + e.start, u.code + e.end);
        }
    }
    String::from_utf8(out).expect("whole characters blanked")
}

/// A data statement prepared for `sqlparser` (the footprint of a stored-program statement).
pub fn dml_for_parser(stmt: &str) -> String {
    rewrite(stmt, Flavor::MySql)
}

/// What a `CREATE TABLE` states about one column beyond what `sqlparser` keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnAttrs {
    pub name: String,
    /// The type as written, whitespace normalised: `double(24,8)`, `int(10) unsigned zerofill`,
    /// `enum('a','b')`.
    pub declared_type: String,
    pub unsigned: bool,
    pub zerofill: bool,
    pub charset: Option<String>,
    pub collation: Option<String>,
    /// `ENUM` / `SET` values, in order.
    pub values: Vec<String>,
    pub default: Option<String>,
    pub on_update: Option<String>,
    /// `GENERATED ALWAYS AS (expr) [VIRTUAL|STORED]`: the expression and its kind.
    pub generated: Option<(String, String)>,
    pub auto_increment: bool,
    pub comment: Option<String>,
}

/// What a `CREATE TABLE` states about the table beyond what `sqlparser` keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableAttrs {
    /// The name as written, backticks removed (`db.t` when qualified).
    pub name: String,
    /// Byte offset of `CREATE` in the script.
    pub offset: usize,
    pub engine: Option<String>,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub row_format: Option<String>,
    pub comment: Option<String>,
    /// `PARTITION BY …`, as written.
    pub partitioning: Option<String>,
    pub columns: Vec<ColumnAttrs>,
    /// `CREATE TABLE t LIKE other`.
    pub like: Option<String>,
}

const NOT_COLUMNS: [&str; 10] = [
    "PRIMARY",
    "KEY",
    "INDEX",
    "UNIQUE",
    "CONSTRAINT",
    "FOREIGN",
    "FULLTEXT",
    "SPATIAL",
    "CHECK",
    "PERIOD",
];

/// Every `CREATE TABLE` in a script, with its MySQL attributes.
pub fn create_tables(src: &str, flavor: Flavor) -> Vec<TableAttrs> {
    let text = crate::script::same_length(src, flavor);
    crate::script::read(src, flavor)
        .units
        .iter()
        .filter_map(|u| {
            let mut t = create_table(u.text(&text), flavor)?;
            t.offset = u.code;
            Some(t)
        })
        .collect()
}

/// The attributes of one `CREATE [TEMPORARY] TABLE [IF NOT EXISTS] name (…) options` statement.
pub fn create_table(stmt: &str, flavor: Flavor) -> Option<TableAttrs> {
    let toks = tokens(stmt, flavor);
    let st = St {
        s: stmt,
        toks: &toks,
    };
    let (name, mut i) = create_table_name(&st)?;
    let mut table = TableAttrs {
        name,
        ..Default::default()
    };
    if st.is(i, "LIKE") {
        table.like = toks.get(i + 1).map(|t| t.name(stmt));
        return Some(table);
    }
    if st.punct(i, b'(') {
        let close = closing(stmt, &toks, i);
        table.columns = items(&st, i + 1, close)
            .into_iter()
            .filter_map(|(a, b)| column(stmt, &toks[a..b]))
            .collect();
        i = close + 1;
    }
    table_options(stmt, &toks, i, &mut table);
    Some(table)
}

/// `CREATE [OR REPLACE] [TEMPORARY] TABLE [IF NOT EXISTS] name`: the name and the index after it.
fn create_table_name(st: &St<'_>) -> Option<(String, usize)> {
    if !st.is(0, "CREATE") {
        return None;
    }
    let mut i = 1;
    if st.is(i, "OR") && st.is(i + 1, "REPLACE") {
        i += 2;
    }
    if st.is(i, "TEMPORARY") {
        i += 1;
    }
    if !st.is(i, "TABLE") {
        return None;
    }
    i += 1;
    if st.is(i, "IF") && st.is(i + 1, "NOT") {
        i += 3;
    }
    let mut name = st.toks.get(i)?.name(st.s);
    i += 1;
    while st.punct(i, b'.') {
        name.push('.');
        name.push_str(&st.toks.get(i + 1)?.name(st.s));
        i += 2;
    }
    Some((name, i))
}

/// The comma-separated pieces of `[a, b)` at depth 0.
fn items(st: &St<'_>, a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut piece = a;
    let mut j = a;
    while j < b {
        if st.punct(j, b'(') {
            j = closing(st.s, st.toks, j) + 1;
            continue;
        }
        if st.punct(j, b',') {
            out.push((piece, j));
            piece = j + 1;
        }
        j += 1;
    }
    if piece < b {
        out.push((piece, b));
    }
    out
}

/// Table options after the column list.
fn table_options(stmt: &str, toks: &[Tok], mut i: usize, table: &mut TableAttrs) {
    let value = |k: usize| -> (Option<String>, usize) {
        let mut k = k;
        if toks.get(k).is_some_and(|t| t.is_punct(stmt, b'=')) {
            k += 1;
        }
        match toks.get(k) {
            Some(t) if t.kind == Kind::Str => (Some(t.string_value(stmt)), k + 1),
            Some(t) => (Some(t.name(stmt)), k + 1),
            None => (None, k),
        }
    };
    while i < toks.len() {
        let t = &toks[i];
        if t.is(stmt, "PARTITION") && toks.get(i + 1).is_some_and(|n| n.is(stmt, "BY")) {
            table.partitioning = Some(norm(&stmt[t.start..toks[toks.len() - 1].end]));
            return;
        }
        let w = t.text(stmt).to_ascii_uppercase();
        match w.as_str() {
            "ENGINE" | "TYPE" => {
                let (v, n) = value(i + 1);
                table.engine = v;
                i = n;
            }
            "CHARSET" => {
                let (v, n) = value(i + 1);
                table.charset = v;
                i = n;
            }
            "CHARACTER" if toks.get(i + 1).is_some_and(|n| n.is(stmt, "SET")) => {
                let (v, n) = value(i + 2);
                table.charset = v;
                i = n;
            }
            "COLLATE" => {
                let (v, n) = value(i + 1);
                table.collation = v;
                i = n;
            }
            "ROW_FORMAT" => {
                let (v, n) = value(i + 1);
                table.row_format = v;
                i = n;
            }
            "COMMENT" => {
                let (v, n) = value(i + 1);
                table.comment = v;
                i = n;
            }
            _ => i += 1,
        }
    }
}

/// One column definition, or `None` for a key, index or constraint.
fn column(stmt: &str, toks: &[Tok]) -> Option<ColumnAttrs> {
    let first = toks.first()?;
    if first.kind == Kind::Word && NOT_COLUMNS.iter().any(|w| first.is(stmt, w)) {
        return None;
    }
    let mut c = ColumnAttrs {
        name: first.name(stmt),
        ..Default::default()
    };
    let st = St { s: stmt, toks };
    let mut k = column_type(&st, &mut c)?;
    while k < toks.len() {
        k = column_attribute(&st, k, &mut c);
    }
    Some(c)
}

/// The type after the name: a name, optional arguments (`ENUM` / `SET` values kept), then
/// `UNSIGNED` / `ZEROFILL` / `SIGNED`. Returns the index after it.
fn column_type(st: &St<'_>, c: &mut ColumnAttrs) -> Option<usize> {
    let ty = st.toks.get(1)?;
    let mut i = 2;
    let mut type_end = ty.end;
    if st.punct(i, b'(') {
        let close = closing(st.s, st.toks, i);
        if ty.is(st.s, "ENUM") || ty.is(st.s, "SET") {
            c.values = st.toks[i + 1..close]
                .iter()
                .filter(|t| t.kind == Kind::Str)
                .map(|t| t.string_value(st.s))
                .collect();
        }
        type_end = st.toks[close].end;
        i = close + 1;
    } else if ty.is(st.s, "DOUBLE") && st.is(i, "PRECISION") {
        type_end = st.toks[i].end;
        i += 1;
    }
    while let Some(t) = st.toks.get(i).filter(|t| {
        ["UNSIGNED", "ZEROFILL", "SIGNED"]
            .iter()
            .any(|w| t.is(st.s, w))
    }) {
        c.unsigned |= t.is(st.s, "UNSIGNED");
        c.zerofill |= t.is(st.s, "ZEROFILL");
        type_end = t.end;
        i += 1;
    }
    let written = norm(&st.s[ty.start..type_end]);
    // The base type in lower case; `ENUM` / `SET` values keep their own case.
    let head = ty.text(st.s).to_ascii_lowercase();
    c.declared_type = if c.values.is_empty() {
        written.to_ascii_lowercase()
    } else {
        format!("{head}{}", &written[ty.text(st.s).len()..])
    };
    Some(i)
}

/// The end of an expression at `k`: one token, a signed number, a parenthesised group or a
/// function call.
fn expr_end(st: &St<'_>, k: usize) -> usize {
    match st.toks.get(k) {
        Some(_) if st.punct(k, b'(') => closing(st.s, st.toks, k) + 1,
        Some(t)
            if t.kind == Kind::Word
                && st
                    .toks
                    .get(k + 1)
                    .is_some_and(|n| n.is_punct(st.s, b'(') && n.start == t.end) =>
        {
            closing(st.s, st.toks, k + 1) + 1
        }
        Some(_) if st.punct(k, b'-') || st.punct(k, b'+') => k + 2,
        Some(_) => k + 1,
        None => k,
    }
}

/// The text of tokens `[a, b)`, whitespace normalised.
fn text_of(st: &St<'_>, a: usize, b: usize) -> String {
    if a >= b || a >= st.toks.len() {
        return String::new();
    }
    norm(&st.s[st.toks[a].start..st.toks[b.min(st.toks.len()) - 1].end])
}

/// One column attribute at `k`, recorded on `c`; the index after it.
fn column_attribute(st: &St<'_>, k: usize, c: &mut ColumnAttrs) -> usize {
    if let Some(next) = charset_attribute(st, k, c) {
        next
    } else if st.is(k, "DEFAULT") {
        let e = expr_end(st, k + 1);
        c.default = Some(match st.toks.get(k + 1) {
            Some(t) if t.kind == Kind::Str && e == k + 2 => unquote(t.text(st.s)),
            _ => text_of(st, k + 1, e),
        });
        e
    } else if st.is(k, "ON") && st.is(k + 1, "UPDATE") {
        let e = expr_end(st, k + 2);
        c.on_update = Some(text_of(st, k + 2, e));
        e
    } else if st.is(k, "AUTO_INCREMENT") {
        c.auto_increment = true;
        k + 1
    } else if st.is(k, "COMMENT") {
        c.comment = st
            .toks
            .get(k + 1)
            .filter(|t| t.kind == Kind::Str)
            .map(|t| t.string_value(st.s));
        k + 2
    } else if (st.is(k, "GENERATED") && st.is(k + 1, "ALWAYS") && st.is(k + 2, "AS"))
        || st.is(k, "AS")
    {
        generated(st, k, c)
    } else {
        k + 1
    }
}

/// `CHARACTER SET x`, `CHARSET x` or `COLLATE x` at `k`: recorded, and the index after it.
fn charset_attribute(st: &St<'_>, k: usize, c: &mut ColumnAttrs) -> Option<usize> {
    let name_at = |j: usize| st.toks.get(j).map(|t| t.name(st.s));
    if st.is(k, "CHARACTER") && st.is(k + 1, "SET") {
        c.charset = name_at(k + 2);
        Some(k + 3)
    } else if st.is(k, "CHARSET") {
        c.charset = name_at(k + 1);
        Some(k + 2)
    } else if st.is(k, "COLLATE") {
        c.collation = name_at(k + 1);
        Some(k + 2)
    } else {
        None
    }
}

/// `GENERATED ALWAYS AS (expr) [VIRTUAL|STORED]` or `AS (expr)` at `k`.
fn generated(st: &St<'_>, k: usize, c: &mut ColumnAttrs) -> usize {
    let open = if st.is(k, "AS") { k + 1 } else { k + 3 };
    if !st.punct(open, b'(') {
        return k + 1;
    }
    let close = closing(st.s, st.toks, open);
    let kind = st
        .toks
        .get(close + 1)
        .filter(|t| {
            ["VIRTUAL", "STORED", "PERSISTENT"]
                .iter()
                .any(|w| t.is(st.s, w))
        })
        .map_or("VIRTUAL".to_string(), |t| t.text(st.s).to_ascii_uppercase());
    c.generated = Some((text_of(st, open + 1, close), kind));
    close + 1
}

/// Whitespace runs as one space.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_precision_is_blanked_and_lines_kept() {
        let s = "ALTER TABLE t ADD COLUMN a double(24,8) DEFAULT NULL,\n MODIFY b FLOAT (6, 2)";
        let r = rewrite(s, Flavor::MySql);
        assert_eq!(r.lines().count(), s.lines().count());
        assert!(
            r.contains("double       DEFAULT") && !r.contains("(6, 2)"),
            "{r}"
        );
        assert!(rewrite("SELECT ROUND(x, 2) FROM t", Flavor::MySql).contains("ROUND(x, 2)"));
    }

    #[test]
    fn drop_index_key_and_foreign_key_become_drop_constraint() {
        for (s, want) in [
            ("ALTER TABLE t DROP INDEX uk_t", "DROP CONSTRAINT uk_t"),
            ("ALTER TABLE t DROP KEY uk_t", "DROP CONSTRAINT uk_t"),
            (
                "ALTER TABLE t DROP FOREIGN KEY fk_t",
                "DROP CONSTRAINT fk_t",
            ),
        ] {
            assert!(rewrite(s, Flavor::MySql).ends_with(want), "{s}");
        }
        assert_eq!(
            rewrite("DROP INDEX i ON t", Flavor::MySql).trim_end(),
            "DROP INDEX i"
        );
    }

    #[test]
    fn installer_placeholders_and_user_variable_assignment() {
        let r = rewrite(
            "DELETE FROM llx_const WHERE name = __ENCRYPT('X')__",
            Flavor::MySql,
        );
        assert!(r.ends_with("name =          ('X')  "), "{r}");
        let r = rewrite("SELECT @crc := MD5(x) FROM t", Flavor::MySql);
        assert!(r.starts_with("SELECT         MD5(x)"), "{r}");
        assert_eq!(rewrite("SET @a := 1", Flavor::MySql), "SET @a  = 1");
    }

    #[test]
    fn second_round_forms() {
        let r = |s: &str| rewrite(s, Flavor::MySql);
        assert_eq!(r("DROP INDEX ix on llx_t").trim_end(), "DROP INDEX ix");
        assert!(r("ALTER TABLE t ADD INDEX i (a(255), b)").contains("(a     , b)"));
        assert!(
            !r("ALTER TABLE t MODIFY c VARCHAR(20) COLLATE utf8_unicode_ci").contains("COLLATE")
        );
        assert!(r("ALTER TABLE t CONVERT TO CHARACTER SET utf8mb4").contains("CHARACTER SET"));
        assert!(
            r("UPDATE a as x, b as y SET x.c = y.c WHERE x.id = y.id")
                .contains("a as x CROSS JOIN b as y SET x.c = y.c")
        );
        assert!(!r("CREATE TABLE a (g GEOMETRY NOT NULL SRID 0)").contains("SRID"));
        assert!(!r("CREATE TABLE a (p VARCHAR(40) BINARY DEFAULT NULL)").contains("BINARY"));
        assert_eq!(
            r("CREATE DATABASE IF NOT EXISTS `s` DEFAULT CHARACTER SET utf8mb4").trim_end(),
            "CREATE DATABASE IF NOT EXISTS `s`"
        );
        assert!(is_dump_control(
            "SET @@GLOBAL.GTID_PURGED= '+' 'x:1-5'",
            Flavor::MySql
        ));
        assert!(is_dump_control(
            "ALTER TABLE `staff` DISABLE KEYS",
            Flavor::MySql
        ));
        assert!(is_dump_control("LOCK TABLES `a` WRITE", Flavor::MySql));
        assert!(!is_dump_control(
            "ALTER TABLE t ADD KEY k (a)",
            Flavor::MySql
        ));
    }

    #[test]
    fn views_text_keeps_every_offset() {
        let src = "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END //\nDELIMITER ;\n/*!50001 CREATE ALGORITHM=UNDEFINED */ /*!50013 DEFINER=`root`@`%` SQL SECURITY DEFINER */ /*!50001 VIEW `v` AS select 1 AS `a` */; # é\n";
        let v = views_same_length(src, Flavor::MySql);
        assert_eq!(v.len(), src.len());
        assert!(!v.contains("PROCEDURE") && !v.contains("DEFINER") && !v.contains('é'));
        let at = v.find("VIEW `v` AS select 1").unwrap();
        assert_eq!(&src[at..at + 8], "VIEW `v`");
    }

    #[test]
    fn view_header_clauses_are_blanked() {
        let s = "CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`localhost` SQL SECURITY DEFINER VIEW v AS SELECT 1";
        let r = rewrite(s, Flavor::MySql);
        assert!(r.starts_with("CREATE ") && r.contains(" VIEW v AS SELECT 1"));
        assert!(!r.contains("DEFINER"));
    }

    #[test]
    fn create_table_attributes() {
        let s = "CREATE TABLE IF NOT EXISTS `film` (\n  `film_id` smallint unsigned NOT NULL AUTO_INCREMENT,\n  `rating` enum('G','PG','NC-17') DEFAULT 'G' COMMENT 'MPAA rating',\n  `price` double(24,8) DEFAULT 0,\n  `last_update` timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,\n  `full` varchar(90) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin GENERATED ALWAYS AS (concat(a, b)) STORED,\n  PRIMARY KEY (`film_id`),\n  KEY `idx` (`rating`)\n) ENGINE=InnoDB AUTO_INCREMENT=1001 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='Films'";
        let t = create_table(s, Flavor::MySql).unwrap();
        assert_eq!(t.name, "film");
        assert_eq!(t.engine.as_deref(), Some("InnoDB"));
        assert_eq!(t.charset.as_deref(), Some("utf8mb4"));
        assert_eq!(t.collation.as_deref(), Some("utf8mb4_0900_ai_ci"));
        assert_eq!(t.comment.as_deref(), Some("Films"));
        assert_eq!(t.columns.len(), 5);
        let id = &t.columns[0];
        assert!(id.unsigned && id.auto_increment);
        assert_eq!(id.declared_type, "smallint unsigned");
        let rating = &t.columns[1];
        assert_eq!(rating.values, ["G", "PG", "NC-17"]);
        assert_eq!(rating.declared_type, "enum('G','PG','NC-17')");
        assert_eq!(rating.default.as_deref(), Some("G"));
        assert_eq!(rating.comment.as_deref(), Some("MPAA rating"));
        assert_eq!(t.columns[2].declared_type, "double(24,8)");
        assert_eq!(t.columns[3].on_update.as_deref(), Some("CURRENT_TIMESTAMP"));
        let full = &t.columns[4];
        assert_eq!(full.charset.as_deref(), Some("utf8mb4"));
        assert_eq!(
            full.generated,
            Some(("concat(a, b)".into(), "STORED".into()))
        );
    }
}
