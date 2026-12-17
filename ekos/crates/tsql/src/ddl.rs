//! RFC 0321 §2.3: SQL Server's DDL as `sqlparser` 0.53 can read it, and the descriptions a schema
//! states through `sp_addextendedproperty`.
//!
//! [`rewrite`] removes or restates the clauses of a scripted `CREATE TABLE`, `ALTER TABLE` or
//! `CREATE VIEW` that `sqlparser`'s `MsSqlDialect` does not hold — each one measured against
//! sqlparser 0.53 (`every_scripted_ddl_form_parses_after_preprocess` in `ekos-plugin-sql-dialect-mssql`). Storage and index options
//! (`ON [PRIMARY]`, `WITH (PAD_INDEX = OFF …)`, `CLUSTERED`, `ASC`) say nothing about the schema
//! and go; what does say something is restated in a form the parser reads:
//!
//! | T-SQL | becomes |
//! |---|---|
//! | `c AS (expr) [PERSISTED]` (a computed column) | `c computed GENERATED ALWAYS AS (expr)` |
//! | `DEFAULT (NEXT VALUE FOR s.q)` | `DEFAULT (NEXT_VALUE_FOR(s.q))` |
//! | `varbinary(max)`, `xml(CONTENT c)` | `varbinary`, `xml` |
//! | `GENERATED ALWAYS AS ROW START`, `, PERIOD FOR SYSTEM_TIME (a, b)` | removed (system-versioning) |
//! | `ROWGUIDCOL`, `SPARSE`, `NOT FOR REPLICATION`, `MASKED WITH (…)`, `WITH CHECK` | removed |
//!
//! Line breaks are kept: a rewritten statement has the lines of the original.

use crate::lex::{Kind, Tok, tokens};

/// Words in a table definition that are storage or replication options only.
const DROPPED: &[&str] = &[
    "ROWGUIDCOL",
    "SPARSE",
    "PERSISTED",
    "FILESTREAM",
    "CLUSTERED",
    "NONCLUSTERED",
    "HIDDEN",
    "ASC",
    "DESC",
    "MASKED",
];

struct Rewrite<'a> {
    src: &'a str,
    toks: Vec<Tok>,
    /// Per token: `None` keeps it, `Some(text)` replaces it (`""` removes it).
    out: Vec<Option<String>>,
    /// Text appended after a token.
    after: Vec<String>,
}

impl<'a> Rewrite<'a> {
    fn is(&self, i: usize, w: &str) -> bool {
        self.toks.get(i).is_some_and(|t| t.is(self.src, w))
    }

    fn punct(&self, i: usize, c: u8) -> bool {
        self.toks.get(i).is_some_and(|t| t.is_punct(self.src, c))
    }

    fn drop(&mut self, i: usize) {
        if i < self.out.len() {
            self.out[i] = Some(String::new());
        }
    }

    /// Parenthesis depth just before token `i`.
    fn depth_at(&self, i: usize) -> i32 {
        (0..i).fold(0, |d, j| {
            if self.punct(j, b'(') {
                d + 1
            } else if self.punct(j, b')') {
                d - 1
            } else {
                d
            }
        })
    }

    /// Past the parenthesis group opening at `i`.
    fn group_end(&self, i: usize) -> usize {
        let mut depth = 0i32;
        for j in i..self.toks.len() {
            if self.punct(j, b'(') {
                depth += 1;
            } else if self.punct(j, b')') {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
        }
        self.toks.len()
    }

    /// Past an unparenthesised column expression starting at `i`: up to the `,` or `)` ending
    /// its element, or a column option.
    fn expression_end(&self, i: usize) -> usize {
        let mut depth = 0i32;
        let mut j = i;
        while j < self.toks.len() {
            if self.punct(j, b'(') {
                depth += 1;
            } else if self.punct(j, b')') {
                if depth == 0 {
                    return j;
                }
                depth -= 1;
            } else if depth == 0
                && (self.punct(j, b',')
                    || [
                        "PERSISTED",
                        "CONSTRAINT",
                        "NOT",
                        "NULL",
                        "PRIMARY",
                        "UNIQUE",
                        "CHECK",
                    ]
                    .iter()
                    .any(|w| self.is(j, w)))
            {
                return j;
            }
            j += 1;
        }
        j
    }

    fn drop_range(&mut self, a: usize, b: usize) {
        for i in a..b {
            self.drop(i);
        }
    }

    /// Past a dotted name starting at `i`.
    fn name_end(&self, i: usize) -> usize {
        let mut j = i;
        while self
            .toks
            .get(j)
            .is_some_and(|t| matches!(t.kind, Kind::Word | Kind::Quoted))
        {
            j += 1;
            if self.punct(j, b'.') {
                j += 1;
            } else {
                break;
            }
        }
        j
    }

    fn finish(self) -> String {
        let mut s = String::with_capacity(self.src.len());
        let mut at = 0;
        for (i, t) in self.toks.iter().enumerate() {
            s.push_str(&self.src[at..t.start]);
            match &self.out[i] {
                None => s.push_str(t.text(self.src)),
                Some(r) => {
                    s.push_str(r);
                    // A removed string or name never takes a line break with it.
                    s.extend(t.text(self.src).chars().filter(|c| *c == '\n'));
                }
            }
            s.push_str(&self.after[i]);
            at = t.end;
        }
        s.push_str(&self.src[at..]);
        s
    }
}

/// `stmt` (one `CREATE TABLE`, `ALTER TABLE` or `CREATE VIEW` statement) with SQL Server's
/// storage clauses removed and its computed columns and sequence defaults restated; any other
/// statement unchanged.
pub fn rewrite(stmt: &str) -> String {
    let mut r = Rewrite::new(stmt);
    r.money();
    let n = r.toks.len();
    let view = r.is(0, "CREATE") && r.is(1, "VIEW")
        || r.is(0, "CREATE") && r.is(1, "OR") && r.is(2, "ALTER") && r.is(3, "VIEW");
    if view {
        r.view_options();
        return r.finish();
    }
    if !((r.is(0, "CREATE") || r.is(0, "ALTER")) && r.is(1, "TABLE")) {
        return r.finish();
    }
    let mut depth = 0i32;
    // Whether the token is the first of a column or constraint definition (after `(` or `,` at
    // depth 1 of a `CREATE TABLE`).
    let mut element_start = false;
    let mut i = 0;
    while i < n {
        if r.punct(i, b'(') {
            depth += 1;
            element_start = depth == 1;
            i += 1;
        } else if r.punct(i, b')') {
            depth -= 1;
            i += 1;
        } else if r.punct(i, b',') {
            element_start = depth == 1;
            i = r.table_comma(i, depth);
        } else if std::mem::take(&mut element_start) && depth == 1 && r.is(i + 1, "AS") {
            i = r.computed(i);
        } else {
            i = r.table_word(i);
        }
    }
    r.finish()
}

impl Rewrite<'_> {
    /// A money literal (`$20.00`) is a number to every other engine.
    fn money(&mut self) {
        for i in 0..self.toks.len() {
            let t = self.toks[i];
            if t.kind == Kind::Number && t.text(self.src).starts_with('$') {
                self.out[i] = Some(t.text(self.src)[1..].to_string());
            }
        }
    }

    /// `WITH SCHEMABINDING, VIEW_METADATA` before a view's `AS`.
    fn view_options(&mut self) {
        let n = self.toks.len();
        if let Some(w) = (2..n).find(|&i| self.is(i, "WITH") || self.is(i, "AS"))
            && self.is(w, "WITH")
        {
            let as_at = (w..n).find(|&i| self.is(i, "AS")).unwrap_or(n);
            self.drop_range(w, as_at);
        }
    }

    /// A comma of a table definition; the index to go on from.
    fn table_comma(&mut self, i: usize, depth: i32) -> usize {
        // `ALTER TABLE t ADD CONSTRAINT a …, CONSTRAINT b …`: one `ADD` per operation.
        if depth == 0
            && self.is(0, "ALTER")
            && ["CONSTRAINT", "PRIMARY", "FOREIGN", "UNIQUE", "CHECK"]
                .iter()
                .any(|w| self.is(i + 1, w))
        {
            self.out[i] = Some(", ADD".into());
            return i + 1;
        }
        // A trailing comma before the definition's `)`: SQL Server accepts it.
        if depth == 1 && self.punct(i + 1, b')') {
            self.drop(i);
            return i + 1;
        }
        // `, PERIOD FOR SYSTEM_TIME (a, b)`: the element goes with its comma.
        if depth == 1 && self.is(i + 1, "PERIOD") && self.is(i + 2, "FOR") {
            let end = if self.punct(i + 4, b'(') {
                self.group_end(i + 4)
            } else {
                i + 4
            };
            self.drop_range(i, end);
            return end;
        }
        i + 1
    }

    /// A computed column at `i`: `name AS (expr)`, or `name AS expr` up to the element's end.
    fn computed(&mut self, i: usize) -> usize {
        if self.punct(i + 2, b'(') {
            self.out[i + 1] = Some("computed GENERATED ALWAYS AS".into());
        } else {
            let end = self.expression_end(i + 2);
            self.out[i + 1] = Some("computed GENERATED ALWAYS AS (".into());
            if end > i + 2 {
                self.after[end - 1].push(')');
            }
        }
        i + 2
    }

    /// `NEXT VALUE FOR s` at `i` → `NEXT_VALUE_FOR(s)`; the index past it.
    fn next_value(&mut self, i: usize) -> usize {
        let end = self.name_end(i + 3);
        self.out[i] = Some("NEXT_VALUE_FOR(".into());
        self.drop(i + 1);
        self.drop(i + 2);
        if end > i + 3 {
            self.after[end - 1].push(')');
        }
        end
    }

    /// `ON fg [(col)]` / `TEXTIMAGE_ON fg` at `i`, removed; the index past it.
    fn storage(&mut self, i: usize, partition: bool) -> usize {
        let mut end = self.name_end(i + 1);
        if partition && self.punct(end, b'(') {
            end = self.group_end(end);
        }
        self.drop_range(i, end);
        end
    }

    /// One word of a table definition at `i`; the index to go on from.
    fn table_word(&mut self, i: usize) -> usize {
        let t = self.toks[i];
        // Types are often bracketed (`[XML](…)`, `[varbinary](max)`): compared by name.
        let word = t.name(self.src).to_ascii_uppercase();
        if !matches!(t.kind, Kind::Word | Kind::Quoted)
            || (t.kind == Kind::Quoted && !matches!(word.as_str(), "XML" | "VARBINARY"))
        {
            return i + 1;
        }
        match word.as_str() {
            w if DROPPED.contains(&w) => {
                self.drop(i);
                i + 1
            }
            "NOT" if self.is(i + 1, "FOR") && self.is(i + 2, "REPLICATION") => {
                self.drop_range(i, i + 3);
                i + 3
            }
            "WITH" if self.punct(i + 1, b'(') => {
                let end = self.group_end(i + 1);
                self.drop_range(i, end);
                end
            }
            "WITH" if self.is(i + 1, "CHECK") || self.is(i + 1, "NOCHECK") => {
                self.drop_range(i, i + 2);
                i + 2
            }
            // A filegroup or partition scheme; `ON DELETE | UPDATE` is a key's action.
            "ON" if !(self.is(i + 1, "DELETE") || self.is(i + 1, "UPDATE")) => {
                self.storage(i, true)
            }
            "TEXTIMAGE_ON" | "FILESTREAM_ON" => self.storage(i, false),
            "GENERATED"
                if self.is(i + 1, "ALWAYS") && self.is(i + 2, "AS") && self.is(i + 3, "ROW") =>
            {
                self.drop_range(i, i + 5);
                i + 5
            }
            "NEXT" if self.is(i + 1, "VALUE") && self.is(i + 2, "FOR") => self.next_value(i),
            "VARBINARY" | "XML" if self.punct(i + 1, b'(') => {
                let end = self.group_end(i + 1);
                let max = end == i + 4 && self.is(i + 2, "MAX");
                if word == "XML" || max {
                    self.drop_range(i + 1, end);
                }
                end
            }
            _ => i + 1,
        }
    }
}

/// `src` (a T-SQL file) as RFC 0169's view reader takes it, every byte offset unchanged: batches
/// separated by `;` ([`crate::script::same_length`]) and each `CREATE VIEW`'s options
/// (`WITH SCHEMABINDING, VIEW_METADATA`) blanked, which `sqlparser` 0.53 refuses.
pub fn views_same_length(src: &str) -> String {
    let text = crate::script::same_length(src);
    let toks = tokens(&text);
    let mut b = text.clone().into_bytes();
    let mut i = 0;
    while i < toks.len() {
        let create_view = toks[i].is(&text, "CREATE")
            && (toks.get(i + 1).is_some_and(|t| t.is(&text, "VIEW"))
                || (toks.get(i + 1).is_some_and(|t| t.is(&text, "OR"))
                    && toks.get(i + 3).is_some_and(|t| t.is(&text, "VIEW"))));
        if create_view
            && let Some(with) = (i + 2..toks.len().min(i + 12))
                .find(|&j| toks[j].is(&text, "WITH") || toks[j].is(&text, "AS"))
            && toks[with].is(&text, "WITH")
            && let Some(as_at) = (with..toks.len()).find(|&j| toks[j].is(&text, "AS"))
        {
            for byte in &mut b[toks[with].start..toks[as_at].start] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b' ';
                }
            }
            i = as_at;
        }
        i += 1;
    }
    String::from_utf8(b).unwrap_or(text)
}

/// Table hints, which `sqlparser` reads after `FROM t` but not after `INSERT INTO t` or
/// `UPDATE t`; they change locking, never what is read or written.
const HINTS: &[&str] = &[
    "FORCESCAN",
    "FORCESEEK",
    "HOLDLOCK",
    "INDEX",
    "NOLOCK",
    "NOWAIT",
    "PAGLOCK",
    "READCOMMITTED",
    "READCOMMITTEDLOCK",
    "READPAST",
    "READUNCOMMITTED",
    "REPEATABLEREAD",
    "ROWLOCK",
    "SERIALIZABLE",
    "SNAPSHOT",
    "TABLOCK",
    "TABLOCKX",
    "UPDLOCK",
    "XLOCK",
];

/// Clause words that end an `OUTPUT` list or a `FOR SYSTEM_TIME` clause.
const CLAUSES: &[&str] = &[
    "VALUES", "SELECT", "FROM", "WHERE", "DEFAULT", "EXEC", "EXECUTE", "AS", "JOIN", "INNER",
    "LEFT", "RIGHT", "FULL", "CROSS", "OUTER", "ON", "GROUP", "ORDER", "HAVING", "UNION", "OPTION",
    "WITH", "SET", "WHEN",
];

/// RFC 0321 §2.2: one T-SQL data statement as `sqlparser` 0.53 reads it, for its footprint only
/// (what it reads, writes and calls). Clauses that change how, not what, are removed: `OPTION
/// (…)`, table hints, `FOR SYSTEM_TIME …` (the table is still read). `OUTPUT … INTO t` becomes the
/// statement's extra write target, returned beside the text. `DELETE t WHERE` gets its `FROM`,
/// `NEXT VALUE FOR s` becomes `NEXT_VALUE_FOR(s)`, `SET c += e` becomes `SET c = c + e`.
pub fn dml_for_parser(stmt: &str) -> (String, Option<String>) {
    let mut r = Rewrite::new(stmt);
    r.money();
    let n = r.toks.len();
    r.delete_from();
    let mut output_into = None;
    let mut depth = 0i32;
    let mut i = 0;
    while i < n {
        if r.punct(i, b'(') {
            depth += 1;
        } else if r.punct(i, b')') {
            depth -= 1;
        }
        i = if r.toks[i].kind == Kind::Word {
            r.dml_word(i, depth, &mut output_into)
        } else {
            r.compound_assignment(i).unwrap_or(i + 1)
        };
    }
    (r.finish(), output_into)
}

impl Rewrite<'_> {
    fn new(stmt: &str) -> Rewrite<'_> {
        let toks = tokens(stmt);
        let n = toks.len();
        Rewrite {
            src: stmt,
            out: vec![None; n],
            after: vec![String::new(); n],
            toks,
        }
    }

    /// `DELETE t WHERE …` gets its `FROM`; `DELETE t FROM t JOIN …` already names its rows.
    fn delete_from(&mut self) {
        let n = self.toks.len();
        if self.is(0, "DELETE")
            && self
                .toks
                .get(1)
                .is_some_and(|t| matches!(t.kind, Kind::Word | Kind::Quoted))
            && !self.is(1, "FROM")
            && !self.is(1, "TOP")
            && !(2..n).any(|j| self.is(j, "FROM") && self.depth_at(j) == 0)
        {
            self.out[0] = Some("DELETE FROM".into());
        }
    }

    /// `c += e` in a `SET` list at `i` (the operator): `c = c + e`.
    fn compound_assignment(&mut self, i: usize) -> Option<usize> {
        let t = self.toks[i];
        let op = t.text(self.src);
        let applies = t.kind == Kind::Punct
            && self.punct(i + 1, b'=')
            && i > 0
            && matches!(self.toks[i - 1].kind, Kind::Word | Kind::Quoted)
            && matches!(op, "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^");
        if !applies {
            return None;
        }
        let target = self.toks[i - 1].text(self.src).to_string();
        self.out[i] = Some(String::new());
        self.out[i + 1] = Some(format!("= {target} {op}"));
        Some(i + 2)
    }

    /// `SET [Demographics].modify(…)`: an `xml` column changed by its method — an update of that
    /// column, read as `SET [Demographics] = modify(…)`.
    fn xml_method_target(&mut self, i: usize) -> Option<usize> {
        let starts_item = self.is(i, "SET") || self.punct(i.wrapping_sub(1), b',');
        let applies = starts_item
            && self.is(0, "UPDATE")
            && self
                .toks
                .get(i + 1)
                .is_some_and(|c| matches!(c.kind, Kind::Word | Kind::Quoted))
            && self.punct(i + 2, b'.')
            && (self.is(i + 3, "modify") || self.is(i + 3, "write"))
            && self.punct(i + 4, b'(');
        if !applies {
            return None;
        }
        self.out[i + 2] = Some(" = ".into());
        Some(i + 3)
    }

    /// `FOR SYSTEM_TIME AS OF x | FROM a TO b | BETWEEN a AND b | CONTAINED IN (a, b) | ALL` at
    /// `i`, removed; the index past it.
    fn system_time(&mut self, i: usize) -> usize {
        let operand = |r: &Self, j: usize| {
            let mut k = j + 1;
            while r.punct(k, b'.') {
                k += 2;
            }
            if r.punct(k, b'(') {
                k = r.group_end(k);
            }
            k
        };
        let mut j = i + 2;
        if self.is(j, "ALL") {
            j += 1;
        } else if self.is(j, "AS") && self.is(j + 1, "OF") {
            j = operand(self, j + 2);
        } else if self.is(j, "FROM") || self.is(j, "BETWEEN") {
            j = operand(self, j + 1);
            j = operand(self, j + 1);
        } else if self.is(j, "CONTAINED") && self.punct(j + 2, b'(') {
            j = self.group_end(j + 2);
        }
        self.drop_range(i, j);
        j
    }

    /// `OUTPUT … [INTO t [(cols)]]` at `i`, removed; the index past it and `t`.
    fn output(&mut self, i: usize) -> (usize, Option<String>) {
        let n = self.toks.len();
        let mut j = i + 1;
        let mut d = 0i32;
        while j < n {
            if self.punct(j, b'(') {
                d += 1;
            } else if self.punct(j, b')') {
                d -= 1;
            } else if d == 0 && (self.is(j, "INTO") || CLAUSES.iter().any(|c| self.is(j, c))) {
                break;
            }
            j += 1;
        }
        let mut into = None;
        if self.is(j, "INTO") {
            let end = self.name_end(j + 1);
            into = Some(
                (j + 1..end)
                    .map(|k| {
                        if self.punct(k, b'.') {
                            ".".to_string()
                        } else {
                            self.toks[k].name(self.src)
                        }
                    })
                    .collect::<String>(),
            );
            j = end;
            if self.punct(j, b'(') {
                j = self.group_end(j);
            }
        }
        self.drop_range(i, j);
        (j, into)
    }

    /// One word of a data statement at `i`; the index to go on from.
    fn dml_word(&mut self, i: usize, depth: i32, output_into: &mut Option<String>) -> usize {
        if let Some(next) = self.xml_method_target(i) {
            return next;
        }
        let w = self.toks[i].text(self.src).to_ascii_uppercase();
        let hint = |r: &Self| {
            r.punct(i + 1, b'(')
                && r.toks
                    .get(i + 2)
                    .is_some_and(|h| HINTS.iter().any(|x| h.is(r.src, x)))
        };
        match w.as_str() {
            // `FREETEXTTABLE(t, c, @q, LANGUAGE @l)`: the language of a full-text search.
            "LANGUAGE" if depth > 0 => {
                self.drop(i);
                self.drop(i + 1);
                if self.punct(i.wrapping_sub(1), b',') {
                    self.drop(i - 1);
                }
                i + 2
            }
            "OPTION" | "WITH"
                if (w == "OPTION" && depth == 0 && self.punct(i + 1, b'('))
                    || (w == "WITH" && hint(self)) =>
            {
                let end = self.group_end(i + 1);
                self.drop_range(i, end);
                end
            }
            "FOR" if self.is(i + 1, "SYSTEM_TIME") => self.system_time(i),
            "OUTPUT" if depth == 0 => {
                let (end, into) = self.output(i);
                *output_into = into;
                end
            }
            "NEXT" if self.is(i + 1, "VALUE") && self.is(i + 2, "FOR") => self.next_value(i),
            "VARBINARY" if self.punct(i + 1, b'(') && self.is(i + 2, "MAX") => {
                self.drop_range(i + 1, i + 4);
                i + 4
            }
            _ => i + 1,
        }
    }
}

/// One `sp_addextendedproperty` call: the property's name and value and the object it describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendedProperty {
    pub name: String,
    pub value: String,
    /// `(type, name)` for levels 0, 1 and 2: `SCHEMA Person`, `TABLE Address`, `COLUMN City`.
    pub levels: Vec<(String, String)>,
    /// Byte offset of the `EXEC` in the text.
    pub offset: usize,
}

impl ExtendedProperty {
    fn level(&self, kind: &str) -> Option<&str> {
        self.levels
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(kind))
            .map(|(_, n)| n.as_str())
    }

    /// The level-0 schema, level-1 object of type `kind` (`TABLE`, `VIEW`, `PROCEDURE`…), and
    /// the level-2 column, when they are given.
    pub fn target(&self, kind: &str) -> Option<(Option<&str>, &str, Option<&str>)> {
        let object = self.level(kind)?;
        Some((self.level("SCHEMA"), object, self.level("COLUMN")))
    }
}

/// The parameters of `sp_addextendedproperty`, in their positional order.
const PARAMETERS: &[&str] = &[
    "@name",
    "@value",
    "@level0type",
    "@level0name",
    "@level1type",
    "@level1name",
    "@level2type",
    "@level2name",
];

/// An argument's value: a string literal (`N'it''s'` → `it's`), or a name, which T-SQL accepts
/// for an `nvarchar` parameter (`N'SCHEMA', [Person]`). `None` for `NULL` or a variable.
fn literal(src: &str, t: &Tok) -> Option<String> {
    match t.kind {
        Kind::Quoted => return Some(t.name(src)),
        Kind::Word if !t.text(src).starts_with('@') && !t.is(src, "NULL") => {
            return Some(t.text(src).to_string());
        }
        Kind::Str => {}
        _ => return None,
    }
    let text = t.text(src);
    let body = text.strip_prefix(['N', 'n']).unwrap_or(text);
    let body = body.strip_prefix('\'')?.strip_suffix('\'')?;
    Some(body.replace("''", "'"))
}

/// Every `EXEC [sys.]sp_addextendedproperty …` in `src` whose arguments are literals, named
/// (`@name = N'MS_Description'`) or positional.
pub fn extended_properties(src: &str) -> Vec<ExtendedProperty> {
    if !src.to_ascii_lowercase().contains("sp_addextendedproperty") {
        return Vec::new();
    }
    let toks = tokens(src);
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !(toks[i].is(src, "EXEC") || toks[i].is(src, "EXECUTE")) {
            i += 1;
            continue;
        }
        let start = i;
        // [sys.][dbo.]sp_addextendedproperty
        let mut j = i + 1;
        while toks.get(j + 1).is_some_and(|t| t.is_punct(src, b'.')) {
            j += 2;
        }
        if !toks
            .get(j)
            .is_some_and(|t| t.name(src).eq_ignore_ascii_case("sp_addextendedproperty"))
        {
            i += 1;
            continue;
        }
        j += 1;
        let mut args: Vec<(Option<String>, Option<String>)> = Vec::new();
        while let Some(t) = toks.get(j) {
            let named = t.kind == Kind::Word
                && t.text(src).starts_with('@')
                && toks.get(j + 1).is_some_and(|n| n.is_punct(src, b'='));
            let (param, value_at) = if named {
                (Some(t.text(src).to_ascii_lowercase()), j + 2)
            } else {
                (None, j)
            };
            let Some(v) = toks.get(value_at) else { break };
            args.push((param, literal(src, v)));
            j = value_at + 1;
            if toks.get(j).is_some_and(|t| t.is_punct(src, b',')) {
                j += 1;
            } else {
                break;
            }
        }
        let mut values: Vec<Option<String>> = vec![None; PARAMETERS.len()];
        for (pos, (param, v)) in args.into_iter().enumerate() {
            let at = match param {
                Some(p) => PARAMETERS.iter().position(|x| *x == p),
                None => Some(pos),
            };
            if let Some(at) = at.filter(|a| *a < values.len()) {
                values[at] = v;
            }
        }
        if let (Some(name), Some(value)) = (values[0].clone(), values[1].clone()) {
            let levels = (0..3)
                .filter_map(|l| Some((values[2 + 2 * l].clone()?, values[3 + 2 * l].clone()?)))
                .collect();
            out.push(ExtendedProperty {
                name,
                value,
                levels,
                offset: toks[start].start,
            });
        }
        i = j.max(start + 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_clauses_go_and_lines_stay() {
        let src = "CREATE TABLE [Person].[Address](\n\t[AddressID] [int] IDENTITY (1, 1) NOT FOR REPLICATION NOT NULL,\n\t[rowguid] uniqueidentifier ROWGUIDCOL NOT NULL CONSTRAINT [DF] DEFAULT (NEWID()),\n\tCONSTRAINT [PK_Address] PRIMARY KEY CLUSTERED ([AddressID] ASC) WITH (PAD_INDEX = OFF) ON [PRIMARY]\n) ON [PRIMARY] TEXTIMAGE_ON [PRIMARY]";
        let out = rewrite(src);
        assert_eq!(out.lines().count(), src.lines().count());
        for gone in [
            "ROWGUIDCOL",
            "REPLICATION",
            "CLUSTERED",
            "ASC",
            "PAD_INDEX",
            "PRIMARY]",
            "TEXTIMAGE_ON",
        ] {
            assert!(!out.contains(gone), "{gone} in {out}");
        }
        assert!(
            out.contains("PRIMARY KEY") && out.contains("DEFAULT (NEWID())"),
            "{out}"
        );
    }

    #[test]
    fn computed_columns_sequences_and_temporal_tables_are_restated() {
        let src = "CREATE TABLE [Sales].[Lines] ([ID] int DEFAULT (NEXT VALUE FOR [Sequences].[LineID]) NOT NULL, [Total] AS (ISNULL([Qty] * [Price], 0)) PERSISTED, [Doc] varbinary(max), [X] xml(CONTENT [s].[c]), [From] datetime2(7) GENERATED ALWAYS AS ROW START NOT NULL, [To] datetime2(7) GENERATED ALWAYS AS ROW END NOT NULL, PERIOD FOR SYSTEM_TIME ([From], [To]), [Secret] nvarchar(20) MASKED WITH (FUNCTION = 'default()') NULL) WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = [Sales].[Lines_Archive]))";
        let out = rewrite(src);
        let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("DEFAULT (NEXT_VALUE_FOR( [Sequences].[LineID]))"),
            "{flat}"
        );
        assert!(
            flat.contains("[Total] computed GENERATED ALWAYS AS (ISNULL"),
            "{flat}"
        );
        assert!(
            !out.contains("PERIOD")
                && !out.contains("SYSTEM_VERSIONING")
                && !out.contains("MASKED")
        );
        assert!(
            flat.contains("[Doc] varbinary,") && flat.contains("[X] xml ,"),
            "{flat}"
        );
        assert!(flat.contains("[To] datetime2(7) NOT NULL ,"), "{flat}");
    }

    #[test]
    fn unparenthesised_computed_columns_and_money() {
        let out = rewrite(
            "CREATE TABLE c ([CustomerID] int, [AccountNumber] AS ISNULL('AW' + [dbo].[f](CustomerID), ''), [Level] AS Node.GetLevel() PERSISTED NOT NULL)",
        );
        let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("[AccountNumber] computed GENERATED ALWAYS AS ( ISNULL('AW' + [dbo].[f](CustomerID), ''))"),
            "{flat}"
        );
        assert!(flat.contains("AS ( Node.GetLevel()) NOT NULL"), "{flat}");
        assert_eq!(
            rewrite("insert t values ('a', $20.00)"),
            "insert t values ('a', 20.00)"
        );
        let flat = rewrite(
            "CREATE TABLE j ([R] [XML]([HR].[Schema]) NULL, [B] [varbinary](max), CONSTRAINT [CK] CHECK ([R] IS NULL),\n)",
        );
        assert!(
            flat.contains("[R] [XML] NULL") && flat.contains("[B] [varbinary],"),
            "{flat}"
        );
        assert!(flat.ends_with("IS NULL)\n)"), "{flat:?}");
    }

    #[test]
    fn foreign_key_actions_and_alter_with_check() {
        let out = rewrite(
            "ALTER TABLE [x] WITH CHECK ADD CONSTRAINT [FK] FOREIGN KEY([a]) REFERENCES [y] ([a]) ON DELETE CASCADE",
        );
        assert!(
            !out.contains("CHECK ADD") && out.contains("ON DELETE CASCADE"),
            "{out}"
        );
        let two = rewrite(
            "ALTER TABLE [p] ADD\n CONSTRAINT [FK_a] FOREIGN KEY ([a]) REFERENCES [x] ([a]),\n CONSTRAINT [FK_b] FOREIGN KEY ([b]) REFERENCES [y] ([b])",
        );
        assert!(two.contains("([a]), ADD\n CONSTRAINT [FK_b]"), "{two}");
        let v = rewrite("CREATE VIEW [v] WITH SCHEMABINDING, VIEW_METADATA AS SELECT 1 AS a");
        assert!(
            v.contains("[v]") && v.contains("AS SELECT 1") && !v.contains("SCHEMABINDING"),
            "{v}"
        );
        assert_eq!(rewrite("SELECT 1 ON x"), "SELECT 1 ON x");
    }

    fn dml(s: &str) -> String {
        dml_for_parser(s)
            .0
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn data_statements_lose_what_changes_how_not_what() {
        assert_eq!(
            dml(
                "SELECT a FROM t FOR SYSTEM_TIME AS OF @d AS x WHERE b = 1 OPTION (MAXRECURSION 25)"
            ),
            "SELECT a FROM t AS x WHERE b = 1"
        );
        assert_eq!(
            dml(
                "SELECT a FROM t FOR SYSTEM_TIME BETWEEN @a AND DATEADD(day, 1, @a) JOIN u ON 1 = 1"
            ),
            "SELECT a FROM t JOIN u ON 1 = 1"
        );
        assert_eq!(
            dml("DELETE dbo.t WHERE a = 1"),
            "DELETE FROM dbo.t WHERE a = 1"
        );
        assert_eq!(
            dml("DELETE l FROM t AS l WHERE a = 1"),
            "DELETE l FROM t AS l WHERE a = 1"
        );
        assert_eq!(
            dml("INSERT INTO t WITH (TABLOCK) (a) SELECT NEXT VALUE FOR Sequences.S"),
            "INSERT INTO t (a) SELECT NEXT_VALUE_FOR( Sequences.S)"
        );
        assert_eq!(
            dml("UPDATE t SET a += 1, b -= @x"),
            "UPDATE t SET a = a + 1, b = b - @x"
        );
        assert_eq!(
            dml("UPDATE p SET [Demographics].modify(N'x') FROM p"),
            "UPDATE p SET [Demographics] = modify(N'x') FROM p"
        );
        assert_eq!(
            dml("SELECT k FROM FREETEXTTABLE(t, c, @q, LANGUAGE @l) AS f"),
            "SELECT k FROM FREETEXTTABLE(t, c, @q ) AS f"
        );
        let (text, into) = dml_for_parser(
            "INSERT INTO t (a) OUTPUT inserted.a, inserted.b INTO dbo.audit (a, b) VALUES (1)",
        );
        assert_eq!(
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            "INSERT INTO t (a) VALUES (1)"
        );
        assert_eq!(into.as_deref(), Some("dbo.audit"));
    }

    #[test]
    fn view_options_are_blanked_in_place() {
        let src = "CREATE VIEW [Sales].[v] WITH SCHEMABINDING\nAS SELECT a FROM dbo.t\nGO\n";
        let out = views_same_length(src);
        assert_eq!(out.len(), src.len());
        assert!(
            out.starts_with("CREATE VIEW [Sales].[v]                   \nAS SELECT"),
            "{out:?}"
        );
        assert!(out.contains(';'));
    }

    #[test]
    fn extended_properties_named_and_positional() {
        let src = "EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Street address it''s', @level0type=N'SCHEMA', @level0name=N'Person', @level1type=N'TABLE', @level1name=N'Address'\nGO\nEXECUTE sp_addextendedproperty N'MS_Description', N'Primary key.', N'SCHEMA', N'Person', N'TABLE', N'Address', N'COLUMN', N'AddressID';";
        let p = extended_properties(src);
        assert_eq!(p.len(), 2);
        let aw = extended_properties(
            "EXECUTE [sys].[sp_addextendedproperty] N'MS_Description', N'City.', N'SCHEMA', [Person], N'TABLE', [Address], N'COLUMN', [City];\nEXECUTE [sys].[sp_addextendedproperty] N'MS_Description', N'The database.', NULL, NULL, NULL, NULL;",
        );
        assert_eq!(
            aw[0].target("TABLE"),
            Some((Some("Person"), "Address", Some("City")))
        );
        assert_eq!(aw[1].levels, []);
        assert_eq!(p[0].value, "Street address it's");
        assert_eq!(
            p[0].target("TABLE"),
            Some((Some("Person"), "Address", None))
        );
        assert_eq!(
            p[1].target("TABLE"),
            Some((Some("Person"), "Address", Some("AddressID")))
        );
        assert_eq!(p[1].name, "MS_Description");
    }
}
