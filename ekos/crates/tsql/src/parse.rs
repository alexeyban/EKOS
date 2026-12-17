//! The T-SQL front end (RFC 0321 §2): routine headers, trigger bindings and the statement parser
//! producing RFC 0163's `ProcedureIr`.
//!
//! T-SQL does not require `;`. A statement ends at the next token, at parenthesis depth 0 and
//! `CASE` depth 0, that starts a statement — unless it continues the current one (an `INSERT`'s
//! `SELECT`, a CTE's main statement, `UPDATE … SET`, `MERGE … THEN DELETE`). [`Scan`] holds the
//! continuation rules; each has a test in `tests/parse.rs`.
//!
//! Spans in every [`Routine`]'s IR are relative to the routine's own text, the convention
//! `ekos_plpgsql::parse_function` and `ekos_plsql` follow, so one analyzer reads all three.

use crate::lex::{Kind, Tok, tokens};
use crate::script;
use ekos_plpgsql::{
    CursorOp, ExceptionHandler, LoopKind, ProcSignature, ProcStmt, ProcedureIr, Span, VarDecl,
};

/// The table, timing and events a DML trigger is bound to — what its `CREATE TRIGGER` header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerSpec {
    /// The table or view, as written (`Sales.SalesOrderHeader`).
    pub table: String,
    /// `AFTER` (`FOR` is its synonym) or `INSTEAD OF`.
    pub timing: String,
    /// `INSERT`, `UPDATE`, `DELETE`.
    pub events: Vec<String>,
}

/// One routine found in a script, with its IR.
#[derive(Debug, Clone)]
pub struct Routine {
    /// Byte offset of the routine's text in the file.
    pub offset: usize,
    /// Byte length of the routine's text.
    pub len: usize,
    /// Bytes of the text before the body: the header that establishes the routine.
    pub header_len: usize,
    pub ir: ProcedureIr,
    /// Set for a DML trigger.
    pub trigger: Option<TriggerSpec>,
}

/// Everything a script holds that is T-SQL routine code.
#[derive(Debug, Clone, Default)]
pub struct ScriptRoutines {
    pub routines: Vec<Routine>,
    /// Batches in the file.
    pub batches: usize,
    /// Batches that are procedural code but define nothing (`DECLARE`, `IF`, `WHILE` at the top
    /// of a deployment script): counted, not recovered.
    pub anonymous_batches: usize,
    /// Routine definitions whose header could not be read, as `KIND name: reason`.
    pub skipped: Vec<String>,
}

/// Every routine defined in a T-SQL script: procedures, functions, triggers.
pub fn read_script(src: &str) -> ScriptRoutines {
    let s = script::read(src);
    let mut out = ScriptRoutines {
        batches: s.batches.len(),
        ..Default::default()
    };
    for batch in &s.batches {
        let text = &src[batch.start..batch.end];
        let toks = tokens(text);
        let Some(first) = toks.first() else { continue };
        match routine_head(text, &toks) {
            Some(_) => {
                let start = first.start;
                let end = toks.last().map_or(start, |t| t.end);
                match read_routine(&text[start..end]) {
                    Ok(mut r) => {
                        r.offset += batch.start + start;
                        out.routines.push(r);
                    }
                    Err(e) => out.skipped.push(e),
                }
            }
            None => {
                if toks.iter().any(|t| {
                    ["DECLARE", "IF", "WHILE", "BEGIN"]
                        .iter()
                        .any(|w| t.is(text, w))
                }) && first.kind == Kind::Word
                    && ["DECLARE", "IF", "WHILE", "BEGIN", "SET", "EXEC", "EXECUTE"]
                        .iter()
                        .any(|w| first.is(text, w))
                {
                    out.anonymous_batches += 1;
                }
            }
        }
    }
    out
}

/// One SQL statement of a batch, as byte offsets into the batch, with its first word upper-cased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub head: String,
    /// Inside an `IF`, `WHILE` or `BEGIN … END`: a guarded statement.
    pub nested: bool,
}

/// The SQL statements of a batch, in order: every top-level one, and those nested in `IF`,
/// `WHILE` and `BEGIN … END` (deployment scripts guard their DDL with `IF NOT EXISTS`).
/// Procedural statements (`DECLARE`, `SET @v`, `PRINT`, `EXEC`) are not pieces.
pub fn batch_sql(text: &str) -> Vec<Piece> {
    let toks = tokens(text);
    let mut p = P::new(text, &toks);
    let body = p.statements(&|_, _| false);
    let mut out = Vec::new();
    fn walk(s: &ProcStmt, nested: bool, out: &mut Vec<Piece>) {
        match s {
            ProcStmt::Sql { sql, span, .. } => out.push(Piece {
                start: span.start,
                end: span.end,
                head: sql
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_uppercase(),
                nested,
            }),
            ProcStmt::If {
                branches,
                else_branch,
                ..
            } => {
                for (_, b) in branches {
                    b.iter().for_each(|c| walk(c, true, out));
                }
                for c in else_branch.iter().flatten() {
                    walk(c, true, out);
                }
            }
            ProcStmt::Loop { body, .. } => body.iter().for_each(|c| walk(c, true, out)),
            ProcStmt::Block {
                body, exception, ..
            } => {
                body.iter().for_each(|c| walk(c, true, out));
                for h in exception {
                    h.body.iter().for_each(|c| walk(c, true, out));
                }
            }
            _ => {}
        }
    }
    for s in &body {
        walk(s, false, &mut out);
    }
    out
}

/// What a batch defines: `PROCEDURE`, `FUNCTION` or `TRIGGER`, when it starts with
/// `CREATE [OR ALTER] | ALTER` one of them.
fn routine_head(src: &str, toks: &[Tok]) -> Option<&'static str> {
    let first = toks.first()?;
    let or_alter = toks.get(1).is_some_and(|t| t.is(src, "OR"))
        && toks.get(2).is_some_and(|t| t.is(src, "ALTER"));
    let i = match () {
        _ if first.is(src, "CREATE") && or_alter => 3,
        _ if first.is(src, "CREATE") || first.is(src, "ALTER") => 1,
        _ => return None,
    };
    let kind = toks.get(i)?;
    if kind.is(src, "PROC") || kind.is(src, "PROCEDURE") {
        Some("PROCEDURE")
    } else if kind.is(src, "FUNCTION") {
        Some("FUNCTION")
    } else if kind.is(src, "TRIGGER") {
        Some("TRIGGER")
    } else {
        None
    }
}

/// One routine from the text of its `CREATE` (or `ALTER`) statement, as a script batch or the
/// catalog (`sys.sql_modules.definition`) holds it. Offsets are relative to `text`; leading
/// comments are allowed.
pub fn read_routine(text: &str) -> Result<Routine, String> {
    let toks = tokens(text);
    let kind = routine_head(text, &toks).ok_or("not a CREATE PROCEDURE, FUNCTION or TRIGGER")?;
    let mut p = P::new(text, &toks);
    p.pos = toks
        .iter()
        .position(|t| t.is(text, kind) || t.is(text, "PROC"))
        .map_or(0, |i| i + 1);
    let header = p.header(kind).map_err(|e| format!("{kind}: {e}"))?;
    let body_start = header.body;
    let header_len = toks.get(body_start).map_or(text.len(), |t| t.start);
    let ir = if header.external {
        ProcedureIr::signature_only(ProcSignature {
            language: "clr".into(),
            ..header.signature
        })
    } else {
        p.pos = body_start;
        let mut body = if header.inline {
            p.inline_return().into_iter().collect()
        } else {
            p.statements(&|_, _| false)
        };
        // `AS BEGIN … END` around the whole body is the routine's body, not a nested block.
        if let [
            ProcStmt::Block {
                declarations,
                body: inner,
                exception,
                ..
            },
        ] = body.as_mut_slice()
            && declarations.is_empty()
            && exception.is_empty()
        {
            body = std::mem::take(inner);
        }
        ProcedureIr::new(header.signature, std::mem::take(&mut p.decls), body)
    };
    Ok(Routine {
        offset: 0,
        len: toks.last().map_or(0, |t| t.end),
        header_len,
        ir,
        trigger: header.trigger,
    })
}

/// What a routine's header says.
struct Header {
    signature: ProcSignature,
    trigger: Option<TriggerSpec>,
    /// Token index where the body starts.
    body: usize,
    /// An inline table-valued function: `RETURNS TABLE AS RETURN (…)`.
    inline: bool,
    /// A CLR routine: `AS EXTERNAL NAME assembly.class.method`.
    external: bool,
}

/// Words that start a statement — SQL Server's reserved words that do, plus `THROW`. A word right
/// after or before `.` is a name, never one of these.
const STARTS: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BEGIN",
    "BREAK",
    "BULK",
    "CHECKPOINT",
    "CLOSE",
    "COMMIT",
    "CONTINUE",
    "CREATE",
    "DBCC",
    "DEALLOCATE",
    "DECLARE",
    "DELETE",
    "DENY",
    "DROP",
    "ELSE",
    "END",
    "EXEC",
    "EXECUTE",
    "FETCH",
    "GOTO",
    "GRANT",
    "IF",
    "INSERT",
    "KILL",
    "MERGE",
    "OPEN",
    "PRINT",
    "RAISERROR",
    "READTEXT",
    "RECONFIGURE",
    "RESTORE",
    "RETURN",
    "REVERT",
    "REVOKE",
    "ROLLBACK",
    "SAVE",
    "SELECT",
    "SET",
    "SETUSER",
    "SHUTDOWN",
    "THROW",
    "TRUNCATE",
    "UPDATE",
    "UPDATETEXT",
    "USE",
    "WAITFOR",
    "WHILE",
    "WITH",
    "WRITETEXT",
];

/// Statements that are SQL to the IR: carried with their text, read by the footprint.
const SQL_STARTS: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BULK",
    "CHECKPOINT",
    "COMMIT",
    "CREATE",
    "DBCC",
    "DELETE",
    "DENY",
    "DROP",
    "GRANT",
    "INSERT",
    "KILL",
    "MERGE",
    "READTEXT",
    "RECONFIGURE",
    "RESTORE",
    "REVERT",
    "REVOKE",
    "ROLLBACK",
    "SAVE",
    "SETUSER",
    "SHUTDOWN",
    "TRUNCATE",
    "UPDATE",
    "UPDATETEXT",
    "USE",
    "WAITFOR",
    "WRITETEXT",
    // Not reserved, so only at a statement's start: Service Broker and trigger switches.
    "ENABLE",
    "DISABLE",
    "SEND",
    "RECEIVE",
    "MOVE",
    "GET",
];

/// What a scan is reading, for the continuation rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    /// A condition or value: every statement word ends it.
    Expr,
    Select,
    Insert,
    Update,
    Delete,
    Merge,
    /// A CTE, until its main statement.
    With,
    /// `DECLARE c CURSOR … FOR <query>`.
    Cursor,
    /// `ALTER …`: its own `ALTER | DROP | ADD` clauses continue it.
    Alter,
    /// `CREATE | DROP …`.
    Ddl,
    /// `GRANT | REVOKE | DENY`: the privilege list names statement words.
    Grant,
    /// `EXEC …`, `DECLARE @v …`, `SET <option>`, and every other statement.
    Other,
}

impl Head {
    fn of(word: &str) -> Self {
        match word.to_ascii_uppercase().as_str() {
            "SELECT" => Self::Select,
            "INSERT" => Self::Insert,
            "UPDATE" => Self::Update,
            "DELETE" => Self::Delete,
            "MERGE" => Self::Merge,
            "WITH" => Self::With,
            "ALTER" => Self::Alter,
            "CREATE" | "DROP" => Self::Ddl,
            "GRANT" | "REVOKE" | "DENY" => Self::Grant,
            _ => Self::Other,
        }
    }
}

/// The parser: a routine's text and its tokens, and the declarations met so far.
struct P<'a> {
    src: &'a str,
    toks: &'a [Tok],
    pos: usize,
    /// `DECLARE`d variables: T-SQL scopes a variable to the batch, so they are the routine's.
    decls: Vec<VarDecl>,
}

impl<'a> P<'a> {
    fn new(src: &'a str, toks: &'a [Tok]) -> Self {
        Self {
            src,
            toks,
            pos: 0,
            decls: Vec::new(),
        }
    }

    fn at(&self, i: usize, w: &str) -> bool {
        self.toks.get(i).is_some_and(|t| t.is(self.src, w))
    }

    fn punct(&self, i: usize, c: u8) -> bool {
        self.toks.get(i).is_some_and(|t| t.is_punct(self.src, c))
    }

    fn upper(&self, i: usize) -> String {
        self.toks
            .get(i)
            .filter(|t| t.kind == Kind::Word)
            .map(|t| t.text(self.src).to_ascii_uppercase())
            .unwrap_or_default()
    }

    /// The text of tokens `[a, b)`, as written.
    fn text(&self, a: usize, b: usize) -> &'a str {
        if a >= b || a >= self.toks.len() {
            return "";
        }
        &self.src[self.toks[a].start..self.toks[b - 1].end]
    }

    fn span(&self, a: usize, b: usize) -> Span {
        let start = self.toks.get(a).map_or(self.src.len(), |t| t.start);
        let end = if b > a { self.toks[b - 1].end } else { start };
        Span { start, end }
    }

    /// The index just past the parenthesis closing the one at `open`.
    fn close_paren(&self, open: usize) -> usize {
        let mut depth = 0i32;
        let mut i = open;
        while i < self.toks.len() {
            if self.punct(i, b'(') {
                depth += 1;
            } else if self.punct(i, b')') {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            i += 1;
        }
        self.toks.len()
    }

    /// Whether token `i` is a keyword here: a word, not part of a dotted name.
    fn keyword_at(&self, i: usize) -> bool {
        self.toks[i].kind == Kind::Word
            && !(i > 0 && self.punct(i - 1, b'.'))
            && !self.punct(i + 1, b'.')
    }

    /// Whether token `i` starts a statement word (`STARTS`) used as one.
    fn is_start(&self, i: usize) -> bool {
        self.keyword_at(i) && STARTS.iter().any(|w| self.toks[i].is(self.src, w))
    }

    /// `WITH name [(cols)] AS (` or `WITH XMLNAMESPACES (`: a CTE's start.
    fn is_cte(&self, i: usize) -> bool {
        if !self.at(i, "WITH") {
            return false;
        }
        if self.at(i + 1, "XMLNAMESPACES") {
            return true;
        }
        let Some(name) = self.toks.get(i + 1) else {
            return false;
        };
        if !matches!(name.kind, Kind::Word | Kind::Quoted) || self.is_start(i + 1) {
            return false;
        }
        let mut j = i + 2;
        if self.punct(j, b'(') {
            j = self.close_paren(j);
        }
        self.at(j, "AS") && self.punct(j + 1, b'(')
    }

    /// A label: `name:` at a statement's start (`::` is a static method call, not a label).
    fn is_label(&self, i: usize) -> bool {
        self.toks[i].kind == Kind::Word
            && !self.is_start(i)
            && self.punct(i + 1, b':')
            && !self.punct(i + 2, b':')
    }

    /// The index where the statement or expression starting at `from` ends: the first token,
    /// outside parentheses and `CASE`, that starts another statement (and does not continue this
    /// one), or a `;` (not consumed), or the end.
    fn scan(&self, from: usize, head: Head) -> usize {
        let mut head = head;
        let mut depth = 0i32;
        let mut case = 0i32;
        // For `INSERT`: whether its source (`VALUES`, a query, `EXEC`, `DEFAULT VALUES`) is seen;
        // for `UPDATE` and `ALTER`: whether their `SET` is.
        let mut source = false;
        let mut i = from;
        while i < self.toks.len() {
            let t = self.toks[i];
            if t.is_punct(self.src, b'(') {
                depth += 1;
            } else if t.is_punct(self.src, b')') {
                depth -= 1;
                if depth < 0 {
                    return i;
                }
            } else if depth == 0 && t.is_punct(self.src, b';') {
                return i;
            } else if depth == 0 && t.kind == Kind::Word && self.keyword_at(i) {
                let w = self.upper(i);
                if w == "CASE" {
                    case += 1;
                } else if w == "END" && case > 0 {
                    case -= 1;
                } else if w == "ELSE" && case > 0 {
                } else if self.is_label(i) && head != Head::Expr {
                    return i;
                } else if self.is_start(i) {
                    if !self.continues(i, &w, &mut head, &mut source) {
                        return i;
                    }
                } else if head == Head::Insert && (w == "VALUES" || w == "DEFAULT") {
                    source = true;
                }
            }
            i += 1;
        }
        self.toks.len()
    }

    /// `SELECT` continuing: after a set operator, `AS` (a view) or `FOR` (a cursor); an
    /// `INSERT`'s source; a CTE's main statement.
    fn continues_select(&self, prev: &str, head: &mut Head, source: &mut bool) -> bool {
        if matches!(
            prev,
            "UNION" | "ALL" | "EXCEPT" | "INTERSECT" | "AS" | "FOR"
        ) {
            return true;
        }
        match head {
            Head::Insert if !*source => {
                *source = true;
                true
            }
            Head::With => {
                *head = Head::Select;
                true
            }
            Head::Cursor => prev == "FOR",
            _ => false,
        }
    }

    /// `INSERT | UPDATE | DELETE | MERGE` continuing: `ON DELETE CASCADE` (a key's action),
    /// `FOR UPDATE` (a cursor's), `THEN DELETE` (a MERGE's), `BULK INSERT`, `UPDATE(col)` (the
    /// trigger function), or a CTE's main statement. Elsewhere `ON` ends a session option:
    /// `SET NOCOUNT ON UPDATE …` is two statements.
    fn continues_dml(
        &self,
        i: usize,
        w: &str,
        prev: &str,
        head: &mut Head,
        source: &mut bool,
    ) -> bool {
        let ddl = matches!(head, Head::Ddl | Head::Alter);
        if (ddl && prev == "ON")
            || prev == "BULK"
            || (*head == Head::Cursor && prev == "FOR")
            || (*head == Head::Merge && prev == "THEN")
            || (w == "UPDATE" && self.punct(i + 1, b'('))
        {
            return true;
        }
        if *head == Head::With {
            *head = Head::of(w);
            *source = false;
            return true;
        }
        false
    }

    /// Whether statement word `w` at `i` continues the statement being scanned under `head`.
    fn continues(&self, i: usize, w: &str, head: &mut Head, source: &mut bool) -> bool {
        let prev = self.upper(i - 1);
        if *head == Head::Expr {
            // `IF UPDATE(col)`: the trigger function, not a statement.
            return w == "UPDATE" && self.punct(i + 1, b'(');
        }
        // The privilege list of `GRANT SELECT, INSERT ON …` and `WITH GRANT OPTION`.
        if *head == Head::Grant {
            return !matches!(w, "BEGIN" | "END" | "ELSE" | "IF" | "WHILE" | "DECLARE")
                || prev == "WITH";
        }
        match w {
            "SELECT" => self.continues_select(&prev, head, source),
            "INSERT" | "UPDATE" | "DELETE" | "MERGE" => {
                self.continues_dml(i, w, &prev, head, source)
            }
            "SET" => match head {
                // One `SET` clause per `UPDATE` / `ALTER … SET`: a second is the next statement
                // (`UPDATE t SET a = 1 SET XACT_ABORT ON`). `source` records the first.
                Head::Update | Head::Alter if !*source => {
                    *source = true;
                    true
                }
                Head::Merge => true,
                Head::Ddl => matches!(prev.as_str(), "DELETE" | "UPDATE"),
                _ => false,
            },
            "EXEC" | "EXECUTE" => {
                if *head == Head::Insert && !*source {
                    *source = true;
                    return true;
                }
                prev == "WITH"
            }
            "WITH" => {
                if self.is_cte(i) {
                    // `INSERT INTO t WITH c AS (…) SELECT` is not T-SQL, but a source CTE is.
                    return false;
                }
                true
            }
            "IF" => {
                matches!(head, Head::Ddl | Head::Alter)
                    && (self.at(i + 1, "EXISTS") || self.at(i + 1, "NOT"))
            }
            "FETCH" => matches!(prev.as_str(), "ROWS" | "ROW"),
            // `ALTER TABLE t ALTER COLUMN …` / `DROP COLUMN …`; another `ALTER TABLE` is new.
            "ALTER" | "DROP" | "CREATE" => {
                *head == Head::Alter
                    && !matches!(
                        self.upper(i + 1).as_str(),
                        "TABLE"
                            | "VIEW"
                            | "PROC"
                            | "PROCEDURE"
                            | "FUNCTION"
                            | "TRIGGER"
                            | "INDEX"
                            | "DATABASE"
                            | "SCHEMA"
                            | "USER"
                            | "LOGIN"
                            | "ROLE"
                            | "SEQUENCE"
                            | "TYPE"
                            | "SYNONYM"
                            | "STATISTICS"
                            | "ASSEMBLY"
                            | "FULLTEXT"
                            | "PARTITION"
                            | "XML"
                    )
            }
            "GRANT" => prev == "WITH",
            "BULK" => false,
            "USE" => false,
            "CLOSE" | "OPEN" => false,
            _ => false,
        }
    }

    /// Statements until `stop(self, index)` holds at a statement's start, or the end. `END` and
    /// `ELSE` stop when the caller expects them; anywhere else they are reported, not dropped.
    fn statements(&mut self, stop: &dyn Fn(&Self, usize) -> bool) -> Vec<ProcStmt> {
        let mut out = Vec::new();
        while self.pos < self.toks.len() {
            if stop(self, self.pos) {
                break;
            }
            if self.punct(self.pos, b';') {
                self.pos += 1;
                continue;
            }
            if let Some(s) = self.statement() {
                out.push(s);
            }
        }
        out
    }

    /// One statement at `self.pos`, consuming it and a `;` after it. `None` for a label.
    fn statement(&mut self) -> Option<ProcStmt> {
        let start = self.pos;
        if self.is_label(start) {
            self.pos += 2;
            return None;
        }
        let w = self.upper(start);
        let stmt = match w.as_str() {
            "BEGIN" => self.begin(),
            "IF" => self.if_(),
            "WHILE" => self.while_(),
            "BREAK" | "CONTINUE" => {
                self.pos += 1;
                ProcStmt::Exit {
                    label: None,
                    when: None,
                    is_continue: w == "CONTINUE",
                    span: self.span(start, start + 1),
                }
            }
            "RETURN" => {
                let end = self.scan(start + 1, Head::Expr);
                self.pos = end;
                let value = self.text(start + 1, end).trim();
                ProcStmt::Return {
                    value: (!value.is_empty()).then(|| value.to_string()),
                    query: None,
                    next: false,
                    span: self.span(start, end),
                }
            }
            "DECLARE" => return self.declare_then_semicolon(),
            "SET" => self.set(),
            "SELECT" => self.select(start),
            "EXEC" | "EXECUTE" => self.exec(),
            "PRINT" => {
                let end = self.scan(start + 1, Head::Expr);
                self.pos = end;
                ProcStmt::Raise {
                    level: "notice".into(),
                    message: self.text(start + 1, end).trim().to_string(),
                    span: self.span(start, end),
                }
            }
            "RAISERROR" | "THROW" => self.raise(&w),
            "OPEN" | "CLOSE" | "DEALLOCATE" | "FETCH" => self.cursor(&w),
            "GOTO" => {
                let end = (start + 2).min(self.toks.len());
                self.pos = end;
                ProcStmt::Unrecovered {
                    raw: self.text(start, end).to_string(),
                    reason: "GOTO: the jump is not followed".into(),
                    span: self.span(start, end),
                }
            }
            "WITH" if self.is_cte(start) => self.sql(start, Head::With),
            "END" if self.at(start + 1, "CONVERSATION") => self.sql(start, Head::Other),
            "END" | "ELSE" => {
                self.pos += 1;
                ProcStmt::Unrecovered {
                    raw: w.clone(),
                    reason: format!("{w} without its opening statement"),
                    span: self.span(start, start + 1),
                }
            }
            _ if SQL_STARTS.contains(&w.as_str()) => self.sql(start, Head::of(&w)),
            _ if self.punct(start, b'(') => self.sql(start, Head::Select),
            _ => {
                let end = self.scan(start + 1, Head::Other).max(start + 1);
                self.pos = end;
                ProcStmt::Unrecovered {
                    raw: self.text(start, end).to_string(),
                    reason: "statement not recognised".into(),
                    span: self.span(start, end),
                }
            }
        };
        if self.punct(self.pos, b';') {
            self.pos += 1;
        }
        Some(stmt)
    }

    /// A statement carried as SQL: from `start` to where it ends.
    fn sql(&mut self, start: usize, head: Head) -> ProcStmt {
        let end = self.scan(start + 1, head).max(start + 1);
        self.pos = end;
        ProcStmt::Sql {
            sql: self.text(start, end).to_string(),
            into: None,
            span: self.span(start, end),
        }
    }

    /// `SELECT`, with the variables an assigning select list sets as its `into`.
    fn select(&mut self, start: usize) -> ProcStmt {
        let stmt = self.sql(start, Head::Select);
        let end = self.pos;
        let mut into = Vec::new();
        let mut i = start + 1;
        let mut depth = 0i32;
        let mut item_start = true;
        while i < end {
            if self.punct(i, b'(') {
                depth += 1;
            } else if self.punct(i, b')') {
                depth -= 1;
            } else if depth == 0 {
                let w = self.upper(i);
                if matches!(
                    w.as_str(),
                    "FROM" | "INTO" | "WHERE" | "UNION" | "ORDER" | "GROUP"
                ) {
                    break;
                }
                if self.punct(i, b',') {
                    item_start = true;
                    i += 1;
                    continue;
                }
                if item_start {
                    let t = self.toks[i];
                    let is_var = t.kind == Kind::Word
                        && t.text(self.src).starts_with('@')
                        && !t.text(self.src).starts_with("@@");
                    // `@v = …` and the compound `@v += …`.
                    let assigns = self.punct(i + 1, b'=')
                        || (self.toks.get(i + 1).is_some_and(|n| n.kind == Kind::Punct)
                            && self.punct(i + 2, b'='));
                    if is_var && assigns {
                        into.push(t.text(self.src).to_string());
                    }
                }
                if !matches!(w.as_str(), "DISTINCT" | "ALL" | "TOP") {
                    item_start = false;
                }
            }
            i += 1;
        }
        match stmt {
            ProcStmt::Sql { sql, span, .. } => ProcStmt::Sql {
                sql,
                into: (!into.is_empty()).then_some(into),
                span,
            },
            other => other,
        }
    }

    /// `BEGIN … END`, `BEGIN TRY … END TRY BEGIN CATCH … END CATCH`, `BEGIN TRAN`, `BEGIN ATOMIC`.
    fn begin(&mut self) -> ProcStmt {
        let start = self.pos;
        let next = self.upper(start + 1);
        match next.as_str() {
            "TRAN" | "TRANSACTION" | "DISTRIBUTED" | "DIALOG" | "CONVERSATION" => {
                return self.sql(start, Head::Other);
            }
            "TRY" => return self.try_catch(),
            _ => {}
        }
        self.pos = start + 1;
        if self.at(self.pos, "ATOMIC") {
            // Natively compiled: `BEGIN ATOMIC WITH (…)`.
            self.pos += 1;
            if self.at(self.pos, "WITH") && self.punct(self.pos + 1, b'(') {
                self.pos = self.close_paren(self.pos + 1);
            }
        }
        let body = self.statements(&|p, i| p.at(i, "END") && !p.at(i + 1, "CONVERSATION"));
        let end = if self.at(self.pos, "END") {
            self.pos += 1;
            self.pos
        } else {
            // Ran to the end of the routine: the block is open, which the server would refuse.
            return self.unclosed(start, body, "BEGIN without END");
        };
        ProcStmt::Block {
            declarations: vec![],
            body,
            exception: vec![],
            span: self.span(start, end),
        }
    }

    /// A block that never closed: what was read is kept, and the gap reported.
    fn unclosed(&mut self, start: usize, body: Vec<ProcStmt>, reason: &str) -> ProcStmt {
        let end = self.toks.len();
        let mut body = body;
        body.push(ProcStmt::Unrecovered {
            raw: String::new(),
            reason: reason.into(),
            span: self.span(end, end),
        });
        ProcStmt::Block {
            declarations: vec![],
            body,
            exception: vec![],
            span: self.span(start, end),
        }
    }

    fn try_catch(&mut self) -> ProcStmt {
        let start = self.pos;
        self.pos += 2;
        let body = self.statements(&|p, i| p.at(i, "END") && p.at(i + 1, "TRY"));
        if !self.at(self.pos, "END") {
            return self.unclosed(start, body, "BEGIN TRY without END TRY");
        }
        self.pos += 2;
        while self.punct(self.pos, b';') {
            self.pos += 1;
        }
        let mut exception = vec![];
        if self.at(self.pos, "BEGIN") && self.at(self.pos + 1, "CATCH") {
            let catch_start = self.pos;
            self.pos += 2;
            let handler = self.statements(&|p, i| p.at(i, "END") && p.at(i + 1, "CATCH"));
            if !self.at(self.pos, "END") {
                return self.unclosed(start, body, "BEGIN CATCH without END CATCH");
            }
            self.pos += 2;
            exception.push(ExceptionHandler {
                conditions: vec!["others".into()],
                body: handler,
                span: self.span(catch_start, self.pos),
            });
        }
        ProcStmt::Block {
            declarations: vec![],
            body,
            exception,
            span: self.span(start, self.pos),
        }
    }

    /// The statement or `BEGIN … END` that is an `IF`'s or `WHILE`'s body, as a list.
    fn branch(&mut self) -> Vec<ProcStmt> {
        while self.punct(self.pos, b';') {
            self.pos += 1;
        }
        if self.pos >= self.toks.len() {
            return vec![];
        }
        let plain_block = self.at(self.pos, "BEGIN")
            && !matches!(
                self.upper(self.pos + 1).as_str(),
                "TRAN" | "TRANSACTION" | "DISTRIBUTED" | "TRY" | "DIALOG" | "CONVERSATION"
            );
        match self.statement() {
            Some(ProcStmt::Block {
                body,
                declarations,
                exception,
                ..
            }) if plain_block && declarations.is_empty() && exception.is_empty() => body,
            Some(s) => vec![s],
            None => self.branch(),
        }
    }

    fn if_(&mut self) -> ProcStmt {
        let start = self.pos;
        let cond_end = self.scan(start + 1, Head::Expr);
        let condition = self.text(start + 1, cond_end).trim().to_string();
        self.pos = cond_end;
        let then = self.branch();
        let mut branches = vec![(condition, then)];
        let mut else_branch = None;
        let mut look = self.pos;
        while self.punct(look, b';') {
            look += 1;
        }
        if self.at(look, "ELSE") {
            self.pos = look + 1;
            if self.at(self.pos, "IF") {
                // `ELSE IF` chains are one `IF` with more branches.
                if let ProcStmt::If {
                    branches: more,
                    else_branch: last,
                    ..
                } = self.if_()
                {
                    branches.extend(more);
                    else_branch = last;
                }
            } else {
                else_branch = Some(self.branch());
            }
        }
        ProcStmt::If {
            branches,
            else_branch,
            span: self.span(start, self.pos),
        }
    }

    fn while_(&mut self) -> ProcStmt {
        let start = self.pos;
        let cond_end = self.scan(start + 1, Head::Expr);
        let condition = self.text(start + 1, cond_end).trim().to_string();
        self.pos = cond_end;
        let body = self.branch();
        ProcStmt::Loop {
            kind: LoopKind::While { condition },
            body,
            label: None,
            span: self.span(start, self.pos),
        }
    }

    /// [`P::declare`] and the `;` after it.
    fn declare_then_semicolon(&mut self) -> Option<ProcStmt> {
        let s = self.declare();
        if self.punct(self.pos, b';') {
            self.pos += 1;
        }
        s
    }

    /// `DECLARE @a t [= e], @b TABLE (…)` and `DECLARE c CURSOR … FOR q`. A declaration without a
    /// value is the routine's declaration only (`None`): it does nothing where it stands.
    fn declare(&mut self) -> Option<ProcStmt> {
        let start = self.pos;
        let first = start + 1;
        let is_cursor = self
            .toks
            .get(first)
            .is_some_and(|t| !t.text(self.src).starts_with('@'))
            && (self.at(first + 1, "CURSOR")
                || ((self.at(first + 1, "INSENSITIVE") || self.at(first + 1, "SCROLL"))
                    && (self.at(first + 2, "CURSOR") || self.at(first + 3, "CURSOR"))));
        if is_cursor {
            let end = self.scan(first, Head::Cursor);
            self.pos = end;
            let name = self.toks[first].name(self.src);
            let for_at = (first..end).find(|&i| self.at(i, "FOR"));
            let query = for_at.map(|f| cursor_query(self.text(f + 1, end)));
            self.decls.push(VarDecl {
                name: name.clone(),
                data_type: "CURSOR".into(),
                default: None,
                constant: false,
                span: self.span(start, end),
            });
            return Some(ProcStmt::Cursor {
                op: CursorOp::Declare,
                name,
                query,
                into: None,
                span: self.span(start, end),
            });
        }
        let end = self.scan(first, Head::Other);
        self.pos = end;
        let mut assigns = Vec::new();
        for (a, b) in self.split_commas(first, end) {
            if a >= b {
                continue;
            }
            let name = self.toks[a].text(self.src).to_string();
            let mut t = a + 1;
            if self.at(t, "AS") {
                t += 1;
            }
            let eq = (t..b).find(|&i| self.punct(i, b'=') && self.depth_between(t, i) == 0);
            let type_end = eq.unwrap_or(b);
            self.decls.push(VarDecl {
                name: name.clone(),
                data_type: self.text(t, type_end).trim().to_string(),
                default: None,
                constant: false,
                span: self.span(a, b),
            });
            if let Some(eq) = eq {
                assigns.push(ProcStmt::Assign {
                    target: name,
                    expr: self.text(eq + 1, b).trim().to_string(),
                    span: self.span(a, b),
                });
            }
        }
        // A declaration with no value is not a statement; one with values is their assignment,
        // computed where it stands. Several values are one block, in order.
        match assigns.len() {
            0 => None,
            1 => assigns.pop(),
            _ => Some(ProcStmt::Block {
                declarations: vec![],
                body: assigns,
                exception: vec![],
                span: self.span(start, end),
            }),
        }
    }

    /// Parenthesis depth of the tokens `[from, at)`.
    fn depth_between(&self, from: usize, at: usize) -> i32 {
        (from..at).fold(0, |d, i| {
            if self.punct(i, b'(') {
                d + 1
            } else if self.punct(i, b')') {
                d - 1
            } else {
                d
            }
        })
    }

    /// The ranges between commas at depth 0 in `[a, b)`.
    fn split_commas(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut depth = 0i32;
        let mut s = a;
        for i in a..b {
            if self.punct(i, b'(') {
                depth += 1;
            } else if self.punct(i, b')') {
                depth -= 1;
            } else if depth == 0 && self.punct(i, b',') {
                out.push((s, i));
                s = i + 1;
            }
        }
        out.push((s, b));
        out
    }

    /// `SET @v = e`, `SET @v += e`, or a session option.
    fn set(&mut self) -> ProcStmt {
        let start = self.pos;
        let var = self
            .toks
            .get(start + 1)
            .filter(|t| t.kind == Kind::Word && t.text(self.src).starts_with('@'));
        if let Some(var) = var {
            let target = var.text(self.src).to_string();
            let (op, expr_at) = if self.punct(start + 2, b'=') {
                (None, start + 3)
            } else if self
                .toks
                .get(start + 2)
                .is_some_and(|t| t.kind == Kind::Punct)
                && self.punct(start + 3, b'=')
            {
                (Some(self.toks[start + 2].text(self.src)), start + 4)
            } else {
                return self.sql(start, Head::Other);
            };
            let end = self.scan(expr_at, Head::Expr);
            self.pos = end;
            let value = self.text(expr_at, end).trim();
            let expr = match op {
                Some(op) => format!("{target} {op} ({value})"),
                None => value.to_string(),
            };
            return ProcStmt::Assign {
                target,
                expr,
                span: self.span(start, end),
            };
        }
        self.sql(start, Head::Other)
    }

    /// `EXEC proc …` (a call), `EXEC (@sql)` and `EXEC sp_executesql …` (dynamic), `EXECUTE AS`.
    fn exec(&mut self) -> ProcStmt {
        let start = self.pos;
        let end = self.scan(start + 1, Head::Other).max(start + 1);
        self.pos = end;
        let span = self.span(start, end);
        if self.punct(start + 1, b'(') {
            let close = self.close_paren(start + 1);
            return ProcStmt::DynamicExecute {
                expr: self
                    .text(start + 2, close.saturating_sub(1))
                    .trim()
                    .to_string(),
                using: vec![],
                into: None,
                span,
            };
        }
        if self.at(start + 1, "AS") {
            return ProcStmt::Sql {
                sql: self.text(start, end).to_string(),
                into: None,
                span,
            };
        }
        // `EXEC @rc = proc …`: the return code's target is not the procedure.
        let mut name_at = start + 1;
        if self
            .toks
            .get(name_at)
            .is_some_and(|t| t.text(self.src).starts_with('@'))
            && self.punct(name_at + 1, b'=')
        {
            name_at += 2;
        }
        let mut name_end = name_at;
        while name_end < end
            && (matches!(self.toks[name_end].kind, Kind::Word | Kind::Quoted)
                || self.punct(name_end, b'.'))
        {
            if name_end > name_at && !self.punct(name_end, b'.') && !self.punct(name_end - 1, b'.')
            {
                break;
            }
            name_end += 1;
        }
        let name: String = (name_at..name_end)
            .map(|i| {
                if self.punct(i, b'.') {
                    ".".to_string()
                } else {
                    self.toks[i].name(self.src)
                }
            })
            .collect();
        let tail = name.rsplit('.').next().unwrap_or_default();
        if tail.eq_ignore_ascii_case("sp_executesql") {
            let args = self.split_commas(name_end, end);
            let mut texts: Vec<String> = args
                .iter()
                .map(|&(a, b)| self.text(a, b).trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let expr = if texts.is_empty() {
                String::new()
            } else {
                texts.remove(0)
            };
            return ProcStmt::DynamicExecute {
                expr,
                using: texts,
                into: None,
                span,
            };
        }
        if name.starts_with('@') {
            // `EXEC @proc_name`: which procedure runs is decided at run time.
            return ProcStmt::DynamicExecute {
                expr: name,
                using: vec![],
                into: None,
                span,
            };
        }
        ProcStmt::Perform {
            sql: self.text(start + 1, end).trim().to_string(),
            span,
        }
    }

    /// `RAISERROR (msg, severity, state)`, the old `RAISERROR n 'msg'`, and `THROW [n, msg, s]`.
    fn raise(&mut self, w: &str) -> ProcStmt {
        let start = self.pos;
        let end = self.scan(start + 1, Head::Other).max(start + 1);
        self.pos = end;
        let args = self.text(start + 1, end).trim();
        let level = if w == "THROW" {
            "exception"
        } else {
            // The arguments inside `RAISERROR ( … )`, comments masked so `10, -- Severity` reads
            // as `10`.
            let a = start + 1;
            let inner = if self.punct(a, b'(') {
                let close = self.close_paren(a);
                crate::lex::mask_comments(self.text(a + 1, close.saturating_sub(1).max(a + 1)))
            } else {
                // `RAISERROR 50001 'message'`: the old form, always an error.
                String::new()
            };
            let severity = split_top(&inner).get(1).map(|s| s.trim().to_string());
            // A severity below 11 is informational; a computed one (`ERROR_SEVERITY()`, a
            // variable) is a re-raise, which is how a CATCH block reports its error.
            match severity.and_then(|s| s.parse::<i64>().ok()) {
                Some(n) if n < 11 => "notice",
                _ => "exception",
            }
        };
        ProcStmt::Raise {
            level: level.into(),
            message: args.to_string(),
            span: self.span(start, end),
        }
    }

    /// `OPEN | CLOSE | DEALLOCATE c` and `FETCH … FROM c INTO @a, …`; key operations
    /// (`OPEN SYMMETRIC KEY`) are SQL.
    fn cursor(&mut self, w: &str) -> ProcStmt {
        let start = self.pos;
        let next = self.upper(start + 1);
        if matches!(next.as_str(), "SYMMETRIC" | "MASTER" | "ALL") {
            return self.sql(start, Head::Other);
        }
        let end = self.scan(start + 1, Head::Other).max(start + 1);
        self.pos = end;
        let span = self.span(start, end);
        let (op, mut name_at) = match w {
            "OPEN" => (CursorOp::Open, start + 1),
            "CLOSE" => (CursorOp::Close, start + 1),
            "DEALLOCATE" => (CursorOp::Deallocate, start + 1),
            _ => {
                // FETCH [NEXT | PRIOR | FIRST | LAST | ABSOLUTE n | RELATIVE n] [FROM] c
                let mut i = start + 1;
                let from = (i..end).find(|&j| self.at(j, "FROM"));
                if let Some(f) = from {
                    i = f + 1;
                } else {
                    while i < end
                        && matches!(
                            self.upper(i).as_str(),
                            "NEXT" | "PRIOR" | "FIRST" | "LAST" | "ABSOLUTE" | "RELATIVE"
                        )
                    {
                        i += if matches!(self.upper(i).as_str(), "ABSOLUTE" | "RELATIVE") {
                            2
                        } else {
                            1
                        };
                    }
                }
                (CursorOp::Fetch, i)
            }
        };
        if self.at(name_at, "GLOBAL") {
            name_at += 1;
        }
        let name = self
            .toks
            .get(name_at)
            .filter(|_| name_at < end)
            .map(|t| t.name(self.src))
            .unwrap_or_default();
        let into = (op == CursorOp::Fetch)
            .then(|| (name_at..end).find(|&i| self.at(i, "INTO")))
            .flatten()
            .map(|at| {
                self.split_commas(at + 1, end)
                    .into_iter()
                    .map(|(a, b)| self.text(a, b).trim().to_string())
                    .collect()
            });
        ProcStmt::Cursor {
            op,
            name,
            query: None,
            into,
            span,
        }
    }

    /// An inline table-valued function's body: `RETURN [(] query [)]`.
    fn inline_return(&mut self) -> Option<ProcStmt> {
        let start = self.pos;
        if !self.at(start, "RETURN") {
            return Some(ProcStmt::Unrecovered {
                raw: self.text(start, self.toks.len()).to_string(),
                reason: "an inline table function's body is not RETURN <query>".into(),
                span: self.span(start, self.toks.len()),
            });
        }
        let mut a = start + 1;
        let mut b = self.toks.len();
        while b > a && self.punct(b - 1, b';') {
            b -= 1;
        }
        if self.punct(a, b'(') && self.close_paren(a) == b {
            a += 1;
            b -= 1;
        }
        self.pos = self.toks.len();
        Some(ProcStmt::Return {
            value: None,
            query: Some(self.text(a, b).trim().to_string()),
            next: false,
            span: self.span(start, self.toks.len()),
        })
    }

    /// The routine's header, from just after its kind word.
    fn header(&mut self, kind: &str) -> Result<Header, String> {
        let name = self.name().ok_or("no name")?;
        match kind {
            "PROCEDURE" => self.procedure_header(name),
            "FUNCTION" => self.function_header(name),
            _ => self.trigger_header(name),
        }
    }

    /// A dotted name at `self.pos`: `[Sales].[uspX]` → `Sales.uspX`.
    fn name(&mut self) -> Option<String> {
        let mut parts = Vec::new();
        loop {
            let t = self.toks.get(self.pos)?;
            if !matches!(t.kind, Kind::Word | Kind::Quoted) {
                return None;
            }
            parts.push(t.name(self.src));
            self.pos += 1;
            if self.punct(self.pos, b'.') {
                self.pos += 1;
                continue;
            }
            return Some(parts.join("."));
        }
    }

    /// Skips `WITH option, … ` (`EXECUTE AS OWNER` included) and `FOR REPLICATION`.
    fn skip_options(&mut self) {
        loop {
            if self.at(self.pos, "WITH") || self.punct(self.pos, b',') {
                self.pos += 1;
                if (self.at(self.pos, "EXECUTE") || self.at(self.pos, "EXEC"))
                    && self.at(self.pos + 1, "AS")
                {
                    self.pos += 3;
                } else if self.at(self.pos, "NATIVE_COMPILATION")
                    || self.at(self.pos, "SCHEMABINDING")
                    || self.at(self.pos, "RECOMPILE")
                    || self.at(self.pos, "ENCRYPTION")
                    || self.at(self.pos, "RETURNS")
                    || self.at(self.pos, "CALLED")
                    || self.at(self.pos, "INLINE")
                    || self.at(self.pos, "APPEND")
                {
                    // `RETURNS NULL ON NULL INPUT`, `CALLED ON NULL INPUT`, `INLINE = ON`.
                    while self.pos < self.toks.len()
                        && !self.at(self.pos, "AS")
                        && !self.punct(self.pos, b',')
                        && !self.at(self.pos, "BEGIN")
                        && !self.at(self.pos, "FOR")
                        && !self.at(self.pos, "AFTER")
                        && !self.at(self.pos, "INSTEAD")
                    {
                        self.pos += 1;
                    }
                } else {
                    self.pos += 1;
                }
                continue;
            }
            if self.at(self.pos, "FOR") && self.at(self.pos + 1, "REPLICATION") {
                self.pos += 2;
                continue;
            }
            if self.at(self.pos, "NOT")
                && self.at(self.pos + 1, "FOR")
                && self.at(self.pos + 2, "REPLICATION")
            {
                self.pos += 3;
                continue;
            }
            return;
        }
    }

    /// Parameters from `self.pos` up to `stop` words at depth 0, each as written.
    fn parameters(&mut self, stop: &[&str]) -> Vec<String> {
        let start = self.pos;
        let mut depth = 0i32;
        while self.pos < self.toks.len() {
            if self.punct(self.pos, b'(') {
                depth += 1;
            } else if self.punct(self.pos, b')') {
                depth -= 1;
            } else if depth == 0
                && stop.iter().any(|w| self.at(self.pos, w))
                // `@name AS type`: a parameter's own `AS`.
                && !(self.pos > start
                    && self.toks[self.pos - 1].text(self.src).starts_with('@')
                    && self.at(self.pos, "AS"))
            {
                break;
            }
            self.pos += 1;
        }
        let (mut a, mut b) = (start, self.pos);
        if self.punct(a, b'(') && self.close_paren(a) == b {
            a += 1;
            b -= 1;
        }
        self.split_commas(a, b)
            .into_iter()
            .map(|(x, y)| collapse(self.text(x, y)))
            .filter(|s| !s.is_empty())
            .collect()
    }

    fn procedure_header(&mut self, name: String) -> Result<Header, String> {
        // `CREATE PROC p;2`: a numbered procedure.
        if self.punct(self.pos, b';') {
            self.pos += 2;
        }
        let arguments = self.parameters(&["WITH", "FOR", "AS"]);
        self.skip_options();
        if !self.at(self.pos, "AS") {
            return Err(format!("{name}: no AS before the body"));
        }
        self.pos += 1;
        let external = self.at(self.pos, "EXTERNAL") && self.at(self.pos + 1, "NAME");
        Ok(Header {
            signature: ProcSignature {
                name,
                arguments,
                returns: None,
                language: "tsql".into(),
            },
            trigger: None,
            body: self.pos,
            inline: false,
            external,
        })
    }

    fn function_header(&mut self, name: String) -> Result<Header, String> {
        if !self.punct(self.pos, b'(') {
            return Err(format!("{name}: no parameter list"));
        }
        let close = self.close_paren(self.pos);
        let inner = self.split_commas(self.pos + 1, close - 1);
        let arguments = inner
            .into_iter()
            .map(|(a, b)| collapse(self.text(a, b)))
            .filter(|s| !s.is_empty())
            .collect();
        self.pos = close;
        if !self.at(self.pos, "RETURNS") {
            return Err(format!("{name}: no RETURNS"));
        }
        self.pos += 1;
        let ret_start = self.pos;
        let mut inline = false;
        if self.at(self.pos, "TABLE") && !self.punct(self.pos + 1, b'(') {
            inline = true;
            self.pos += 1;
        } else if self
            .toks
            .get(self.pos)
            .is_some_and(|t| t.text(self.src).starts_with('@'))
        {
            // `RETURNS @t TABLE (…)`
            self.pos += 1;
            if self.at(self.pos, "TABLE") {
                self.pos += 1;
            }
            if self.punct(self.pos, b'(') {
                self.pos = self.close_paren(self.pos);
            }
        } else {
            let mut depth = 0i32;
            while self.pos < self.toks.len() {
                if self.punct(self.pos, b'(') {
                    depth += 1;
                } else if self.punct(self.pos, b')') {
                    depth -= 1;
                } else if depth == 0
                    && (self.at(self.pos, "WITH")
                        || self.at(self.pos, "AS")
                        || self.at(self.pos, "BEGIN")
                        || self.at(self.pos, "RETURN"))
                {
                    break;
                }
                self.pos += 1;
            }
        }
        let returns = collapse(self.text(ret_start, self.pos));
        self.skip_options();
        if self.at(self.pos, "AS") {
            self.pos += 1;
        }
        let external = self.at(self.pos, "EXTERNAL") && self.at(self.pos + 1, "NAME");
        Ok(Header {
            signature: ProcSignature {
                name,
                arguments,
                returns: Some(returns),
                language: "tsql".into(),
            },
            trigger: None,
            body: self.pos,
            inline,
            external,
        })
    }

    fn trigger_header(&mut self, name: String) -> Result<Header, String> {
        if !self.at(self.pos, "ON") {
            return Err(format!("{name}: no ON"));
        }
        self.pos += 1;
        let ddl = self.at(self.pos, "DATABASE")
            || (self.at(self.pos, "ALL") && self.at(self.pos + 1, "SERVER"));
        let table = if ddl {
            self.pos += if self.at(self.pos, "ALL") { 2 } else { 1 };
            None
        } else {
            Some(self.name().ok_or_else(|| format!("{name}: no table"))?)
        };
        self.skip_options();
        let timing = if self.at(self.pos, "INSTEAD") && self.at(self.pos + 1, "OF") {
            self.pos += 2;
            "INSTEAD OF"
        } else if self.at(self.pos, "AFTER") || self.at(self.pos, "FOR") {
            self.pos += 1;
            "AFTER"
        } else {
            return Err(format!("{name}: no FOR, AFTER or INSTEAD OF"));
        };
        let mut events = Vec::new();
        while self.pos < self.toks.len() && !self.at(self.pos, "AS") {
            if self.at(self.pos, "WITH") || self.at(self.pos, "NOT") {
                self.skip_options();
                continue;
            }
            let t = self.toks[self.pos];
            if t.kind == Kind::Word {
                events.push(t.text(self.src).to_ascii_uppercase());
            }
            self.pos += 1;
        }
        if !self.at(self.pos, "AS") {
            return Err(format!("{name}: no AS before the body"));
        }
        self.pos += 1;
        Ok(Header {
            signature: ProcSignature {
                name,
                arguments: vec![],
                returns: Some(if ddl { "event_trigger" } else { "trigger" }.into()),
                language: "tsql".into(),
            },
            trigger: table.map(|table| TriggerSpec {
                table,
                timing: timing.into(),
                events,
            }),
            body: self.pos,
            inline: false,
            external: false,
        })
    }
}

/// A cursor's query without a trailing `FOR UPDATE [OF …]` / `FOR READ ONLY`, which belong to
/// the cursor, not the query.
fn cursor_query(q: &str) -> String {
    let toks = tokens(q);
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate() {
        if t.is_punct(q, b'(') {
            depth += 1;
        } else if t.is_punct(q, b')') {
            depth -= 1;
        } else if depth == 0
            && t.is(q, "FOR")
            && toks
                .get(i + 1)
                .is_some_and(|n| n.is(q, "UPDATE") || n.is(q, "READ"))
        {
            return q[..t.start].trim().to_string();
        }
    }
    q.trim().to_string()
}

/// `s` split at commas outside parentheses and strings.
fn split_top(s: &str) -> Vec<&str> {
    let toks = tokens(s);
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    for t in &toks {
        if t.is_punct(s, b'(') {
            depth += 1;
        } else if t.is_punct(s, b')') {
            depth -= 1;
        } else if depth == 0 && t.is_punct(s, b',') {
            out.push(&s[from..t.start]);
            from = t.end;
        }
    }
    out.push(&s[from..]);
    out
}

/// Whitespace runs as one space.
fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
