//! MySQL stored programs into RFC 0163's procedural IR.
//!
//! MySQL's stored-program language is SQL/PSM, not an Ada descendant: `BEGIN … END` blocks with
//! `DECLARE`s first, `IF … END IF`, `CASE … END CASE`, `WHILE … DO … END WHILE`,
//! `REPEAT … UNTIL … END REPEAT`, `LOOP … END LOOP`, labels with `LEAVE` / `ITERATE`, handlers
//! instead of exception sections. Every statement ends in `;`, so a statement's extent is found by
//! structure, never guessed.
//!
//! | MySQL | `ProcStmt` |
//! |---|---|
//! | `BEGIN … END` (with its handlers) | `Block`; the routine's outer block is unwrapped when it has no handler or label |
//! | `DECLARE v type [DEFAULT x]` / `DECLARE c CONDITION FOR …` | a `VarDecl` (`data_type` `CONDITION` for a condition) |
//! | `DECLARE c CURSOR FOR q` / `OPEN` / `FETCH … INTO` / `CLOSE` | `Cursor` (`Declare`, `Open`, `Fetch`, `Close`) |
//! | `DECLARE {CONTINUE\|EXIT\|UNDO} HANDLER FOR …` | an `ExceptionHandler` of the block; its first condition is the action |
//! | `IF` / `CASE` | `If` / `Case` |
//! | `WHILE` / `REPEAT` / `LOOP` | `Loop` (`While`, `Repeat`, `Plain`) with its label |
//! | `LEAVE l` / `ITERATE l` | `Exit` (`is_continue` for `ITERATE`) |
//! | `SET a = x, b = y` | one `Assign` per target |
//! | `SELECT … INTO v` | `Sql` with `into`, the `INTO` clause blanked from `sql` |
//! | `CALL p(…)` | `Perform` |
//! | `PREPARE s FROM e` / `EXECUTE s USING …` | `DynamicExecute` |
//! | `DEALLOCATE PREPARE s` | `Cursor` (`Deallocate`) |
//! | `SIGNAL` / `RESIGNAL` | `Raise` (`error`) |
//! | `RETURN e` | `Return` |
//! | any other SQL statement | `Sql` |
//! | anything else | `Unrecovered`, with the reason — never dropped |

use crate::lex::{Flavor, Kind, Tok, tokens};
use crate::script::{read, same_length};
use ekos_plpgsql::{
    CursorOp, ExceptionHandler, LoopKind, ProcSignature, ProcStmt, ProcedureIr, Span, VarDecl,
};

/// The language every routine this crate reads is labelled with.
pub const LANGUAGE: &str = "mysql";

/// What kind of stored program a routine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineKind {
    Procedure,
    Function,
    Trigger,
    Event,
}

/// A trigger's binding: `{BEFORE|AFTER} {INSERT|UPDATE|DELETE} ON table FOR EACH ROW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerSpec {
    pub table: String,
    pub timing: String,
    pub events: Vec<String>,
    /// `FOLLOWS other` / `PRECEDES other`, as written.
    pub order: Option<String>,
}

/// An event's schedule: `ON SCHEDULE …`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventSpec {
    /// `EVERY 1 DAY STARTS '…'` or `AT '…'`, as written.
    pub schedule: String,
    /// `PRESERVE` or `NOT PRESERVE`.
    pub on_completion: Option<String>,
    /// `ENABLE`, `DISABLE` or `DISABLE ON SLAVE`.
    pub status: Option<String>,
}

/// One stored program: its IR and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub ir: ProcedureIr,
    pub kind: RoutineKind,
    /// Byte offset of `CREATE` in the script, and the definition's length (terminator excluded).
    pub offset: usize,
    pub len: usize,
    /// Bytes from `CREATE` to the body.
    pub header_len: usize,
    pub trigger: Option<TriggerSpec>,
    pub event: Option<EventSpec>,
    /// The `COMMENT '…'` characteristic.
    pub comment: Option<String>,
    /// `DEFINER = …`, as written.
    pub definer: Option<String>,
    /// `DETERMINISTIC`, `READS SQL DATA`, `SQL SECURITY INVOKER`, … as written.
    pub characteristics: Vec<String>,
}

/// Every stored program in a script.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptRoutines {
    pub routines: Vec<Routine>,
    /// Statements in the script.
    pub statements: usize,
    /// Definitions whose header was not read, with the reason.
    pub skipped: Vec<String>,
}

/// Every stored program in `src` (a whole file).
pub fn read_script(src: &str, flavor: Flavor) -> ScriptRoutines {
    // Statements are found in the text as written (`DELIMITER` lines decide them) and read in the
    // same-length text, whose offsets are the same.
    let script = read(src, flavor);
    let text = same_length(src, flavor);
    let mut out = ScriptRoutines {
        statements: script.units.len(),
        ..Default::default()
    };
    for u in &script.units {
        let stmt = &text[u.code..u.end];
        if !defines_routine(stmt, flavor) {
            continue;
        }
        match read_routine(stmt, flavor) {
            Ok(mut r) => {
                r.offset = u.code;
                out.routines.push(r);
            }
            Err(e) => out.skipped.push(format!(
                "line {}: {e}",
                text[..u.code].matches('\n').count() + 1
            )),
        }
    }
    out
}

/// Where the header's `CREATE … {PROCEDURE|FUNCTION|TRIGGER|EVENT}` ends, and which kind it is.
fn header_kind(src: &str, toks: &[Tok]) -> Option<(RoutineKind, usize, Option<String>)> {
    if !toks.first()?.is(src, "CREATE") {
        return None;
    }
    let is = |k: usize, w: &str| toks.get(k).is_some_and(|t| t.is(src, w));
    let mut i = if is(1, "OR") && is(2, "REPLACE") {
        3
    } else {
        1
    };
    let mut definer = None;
    if is(i, "DEFINER") {
        let (user, next) = definer_clause(src, toks, i + 1);
        definer = user;
        i = next;
    }
    if is(i, "AGGREGATE") {
        i += 1;
    }
    let kind = match toks.get(i)?.text(src).to_ascii_uppercase().as_str() {
        "PROCEDURE" => RoutineKind::Procedure,
        "FUNCTION" => RoutineKind::Function,
        "TRIGGER" => RoutineKind::Trigger,
        "EVENT" => RoutineKind::Event,
        _ => return None,
    };
    Some((kind, i + 1, definer))
}

/// `[=] user[@host]` or `[=] CURRENT_USER[()]` after `DEFINER`, at `i`: the user as written and
/// the index after it.
fn definer_clause(src: &str, toks: &[Tok], mut i: usize) -> (Option<String>, usize) {
    if toks.get(i).is_some_and(|t| t.is_punct(src, b'=')) {
        i += 1;
    }
    let user = i;
    if toks.get(i).is_some_and(|t| t.is(src, "CURRENT_USER")) {
        i += 1;
        if toks.get(i).is_some_and(|t| t.is_punct(src, b'(')) {
            i += 2;
        }
    } else {
        i += 1;
        if toks.get(i).is_some_and(|t| t.kind == Kind::Var) {
            i += 1;
        }
    }
    let written =
        (i > user && i <= toks.len()).then(|| src[toks[user].start..toks[i - 1].end].to_string());
    (written, i)
}

/// Whether a statement defines a procedure, function, trigger or event.
pub fn defines_routine(stmt: &str, flavor: Flavor) -> bool {
    let toks = tokens(stmt, flavor);
    header_kind(stmt, &toks[..toks.len().min(12)]).is_some()
}

/// Read one definition: `CREATE … {PROCEDURE|FUNCTION|TRIGGER|EVENT} …` (as `SHOW CREATE` gives
/// it, or one statement of a script). `offset` is 0; [`read_script`] sets it.
pub fn read_routine(text: &str, flavor: Flavor) -> Result<Routine, String> {
    let toks = tokens(text, flavor);
    let (kind, mut i, definer) =
        header_kind(text, &toks).ok_or("not a CREATE PROCEDURE, FUNCTION, TRIGGER or EVENT")?;
    if toks.get(i).is_some_and(|t| t.is(text, "IF"))
        && toks.get(i + 1).is_some_and(|t| t.is(text, "NOT"))
    {
        i += 3;
    }
    let (name, next) = qualified_name(text, &toks, i).ok_or("no name after the object type")?;
    let mut p = P {
        src: text,
        toks: &toks,
        i: next,
    };
    let mut r = Routine {
        ir: ProcedureIr::signature_only(signature(&name, vec![], None)),
        kind,
        offset: 0,
        len: text.len(),
        header_len: 0,
        trigger: None,
        event: None,
        comment: None,
        definer,
        characteristics: vec![],
    };
    let (arguments, returns) = match kind {
        RoutineKind::Procedure | RoutineKind::Function => {
            let (arguments, returns, loadable) = p.routine_header(&name, kind, &mut r)?;
            if loadable {
                // A loadable function: compiled code, no body to read.
                let mut sig = signature(&name, arguments, returns);
                sig.language = "c".into();
                r.ir = ProcedureIr::signature_only(sig);
                return Ok(r);
            }
            (arguments, returns)
        }
        RoutineKind::Trigger => {
            r.trigger = Some(p.trigger_header(&name)?);
            (vec![], Some("trigger".to_string()))
        }
        RoutineKind::Event => {
            r.event = Some(p.event_header(&name, &mut r)?);
            (vec![], None)
        }
    };
    r.header_len = toks.get(p.i).map_or(text.len(), |t| t.start);
    let mut body = vec![];
    while p.i < toks.len() {
        if p.at_punct(b';') {
            p.i += 1;
        } else {
            p.statement(&mut body);
        }
    }
    let (declarations, body) = unwrap_outer(body);
    r.ir = ProcedureIr::new(signature(&name, arguments, returns), declarations, body);
    Ok(r)
}

fn signature(name: &str, arguments: Vec<String>, returns: Option<String>) -> ProcSignature {
    ProcSignature {
        name: name.to_string(),
        arguments,
        returns,
        language: LANGUAGE.to_string(),
    }
}

/// A routine whose body is one block without handlers: its declarations and statements are the
/// routine's, as for PL/pgSQL.
fn unwrap_outer(body: Vec<ProcStmt>) -> (Vec<VarDecl>, Vec<ProcStmt>) {
    let plain =
        matches!(body.as_slice(), [ProcStmt::Block { exception, .. }] if exception.is_empty());
    if plain
        && let Some(ProcStmt::Block {
            declarations, body, ..
        }) = body.first().cloned()
    {
        return (declarations, body);
    }
    (vec![], body)
}

/// `name` or `db.name` at `i`, unquoted; and the index after it.
fn qualified_name(src: &str, toks: &[Tok], i: usize) -> Option<(String, usize)> {
    let is_name = |t: &Tok| matches!(t.kind, Kind::Word | Kind::Quoted);
    let first = toks.get(i).filter(|t| is_name(t))?;
    let mut name = first.name(src);
    let mut j = i + 1;
    while toks.get(j).is_some_and(|t| t.is_punct(src, b'.'))
        && let Some(t) = toks.get(j + 1).filter(|t| is_name(t))
    {
        name.push('.');
        name.push_str(&t.name(src));
        j += 2;
    }
    Some((name, j))
}

/// Words that begin a statement in a stored-program body.
const STATEMENT_WORDS: [&str; 22] = [
    "BEGIN", "DECLARE", "SET", "IF", "CASE", "WHILE", "REPEAT", "LOOP", "LEAVE", "ITERATE",
    "RETURN", "SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "CALL", "OPEN", "FETCH", "CLOSE",
    "SIGNAL", "WITH",
];

/// Words that begin a plain SQL statement inside a body.
const SQL_WORDS: [&str; 36] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "REPLACE",
    "WITH",
    "CREATE",
    "DROP",
    "ALTER",
    "TRUNCATE",
    "START",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "RELEASE",
    "LOCK",
    "UNLOCK",
    "DO",
    "TABLE",
    "VALUES",
    "ANALYZE",
    "OPTIMIZE",
    "REPAIR",
    "FLUSH",
    "GRANT",
    "REVOKE",
    "RENAME",
    "LOAD",
    "SHOW",
    "USE",
    "HANDLER",
    "KILL",
    "XA",
    "PURGE",
    "RESET",
    "GET",
];

const CHARACTERISTICS: [&str; 9] = [
    "COMMENT",
    "LANGUAGE",
    "NOT",
    "DETERMINISTIC",
    "CONTAINS",
    "NO",
    "READS",
    "MODIFIES",
    "SQL",
];

/// The parser over one routine's tokens.
struct P<'a> {
    src: &'a str,
    toks: &'a [Tok],
    i: usize,
}

impl P<'_> {
    fn at(&self, w: &str) -> bool {
        self.toks.get(self.i).is_some_and(|t| t.is(self.src, w))
    }

    fn at_n(&self, n: usize, w: &str) -> bool {
        self.toks.get(self.i + n).is_some_and(|t| t.is(self.src, w))
    }

    fn at_punct(&self, c: u8) -> bool {
        self.toks
            .get(self.i)
            .is_some_and(|t| t.is_punct(self.src, c))
    }

    fn word(&mut self) -> Option<String> {
        let t = self.toks.get(self.i).filter(|t| t.kind == Kind::Word)?;
        self.i += 1;
        Some(t.text(self.src).to_string())
    }

    /// The source text of tokens `[a, b)`, as written (one line per original line).
    fn text(&self, a: usize, b: usize) -> String {
        if a >= b || a >= self.toks.len() {
            return String::new();
        }
        let b = b.min(self.toks.len());
        self.src[self.toks[a].start..self.toks[b - 1].end].to_string()
    }

    fn span(&self, a: usize, b: usize) -> Span {
        let b = b.min(self.toks.len()).max(a + 1);
        Span {
            start: self.toks[a.min(self.toks.len() - 1)].start,
            end: self.toks[b - 1].end,
        }
    }

    /// The index of the `)` closing the `(` at `open` (the last token when unbalanced).
    fn closing(&self, open: usize) -> usize {
        let mut depth = 0i32;
        for (j, t) in self.toks.iter().enumerate().skip(open) {
            if t.is_punct(self.src, b'(') {
                depth += 1;
            } else if t.is_punct(self.src, b')') {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
        }
        self.toks.len().saturating_sub(1)
    }

    /// The pieces of `[a, b)` between top-level commas, as written, whitespace normalised.
    fn split_commas(&self, a: usize, b: usize) -> Vec<String> {
        let mut out = vec![];
        let mut start = a;
        let mut j = a;
        while j < b {
            if self.toks[j].is_punct(self.src, b'(') {
                j = self.closing(j);
            } else if self.toks[j].is_punct(self.src, b',') {
                out.push(norm(&self.text(start, j)));
                start = j + 1;
            }
            j += 1;
        }
        if start < b {
            out.push(norm(&self.text(start, b)));
        }
        out
    }

    fn at_characteristic(&self) -> bool {
        CHARACTERISTICS.iter().any(|w| self.at(w)) && !self.at_body_start()
    }

    /// A body's first token: a statement word, or a label (`name:`).
    fn at_body_start(&self) -> bool {
        let label = self
            .toks
            .get(self.i + 1)
            .is_some_and(|t| t.is_punct(self.src, b':'))
            && self
                .toks
                .get(self.i)
                .is_some_and(|t| matches!(t.kind, Kind::Word | Kind::Quoted));
        label
            || STATEMENT_WORDS
                .iter()
                // `SET` is no body start here: `RETURNS varchar(20) CHARACTER SET utf8mb4`.
                .filter(|w| **w != "SET")
                .any(|w| self.at(w))
    }

    /// A procedure's or function's `(params) [RETURNS type] characteristics`: the arguments, the
    /// return type, and whether it is a loadable function (`SONAME`, no body).
    fn routine_header(
        &mut self,
        name: &str,
        kind: RoutineKind,
        r: &mut Routine,
    ) -> Result<(Vec<String>, Option<String>, bool), String> {
        if !self.at_punct(b'(') {
            return Err(format!("{name}: no parameter list"));
        }
        let close = self.closing(self.i);
        let arguments = self.split_commas(self.i + 1, close);
        self.i = close + 1;
        let mut returns = None;
        if kind == RoutineKind::Function {
            if !self.at("RETURNS") {
                return Err(format!("{name}: a function without RETURNS"));
            }
            self.i += 1;
            let start = self.i;
            while self.i < self.toks.len() && !self.at_characteristic() && !self.at_body_start() {
                if self.at_punct(b'(') {
                    self.i = self.closing(self.i);
                }
                self.i += 1;
            }
            returns = (self.i > start).then(|| self.text(start, self.i));
            if self.at("SONAME") {
                return Ok((arguments, returns, true));
            }
        }
        self.characteristics(r);
        Ok((arguments, returns, false))
    }

    /// `{BEFORE|AFTER} {INSERT|UPDATE|DELETE} ON t FOR EACH ROW [{FOLLOWS|PRECEDES} other]`.
    fn trigger_header(&mut self, name: &str) -> Result<TriggerSpec, String> {
        let timing = self.word().ok_or("trigger without timing")?;
        let event = self.word().ok_or("trigger without event")?;
        if !self.at("ON") {
            return Err(format!("{name}: no ON after the trigger event"));
        }
        let (table, next) =
            qualified_name(self.src, self.toks, self.i + 1).ok_or("trigger without table")?;
        self.i = next;
        if !(self.at("FOR") && self.at_n(1, "EACH") && self.at_n(2, "ROW")) {
            return Err(format!("{name}: no FOR EACH ROW"));
        }
        self.i += 3;
        let mut order = None;
        if self.at("FOLLOWS") || self.at("PRECEDES") {
            order = Some(self.text(self.i, self.i + 2));
            self.i += 2;
        }
        Ok(TriggerSpec {
            table,
            timing: timing.to_ascii_uppercase(),
            events: vec![event.to_ascii_uppercase()],
            order,
        })
    }

    /// `ON SCHEDULE … [ON COMPLETION [NOT] PRESERVE] [ENABLE|DISABLE [ON SLAVE]] [COMMENT '…'] DO`.
    fn event_header(&mut self, name: &str, r: &mut Routine) -> Result<EventSpec, String> {
        if !(self.at("ON") && self.at_n(1, "SCHEDULE")) {
            return Err(format!("{name}: no ON SCHEDULE"));
        }
        self.i += 2;
        let start = self.i;
        while self.i < self.toks.len() && !self.at_event_clause() {
            self.i += 1;
        }
        let mut spec = EventSpec {
            schedule: self.text(start, self.i),
            on_completion: None,
            status: None,
        };
        while self.i < self.toks.len() && !self.at("DO") {
            self.event_clause(&mut spec, r);
        }
        if !self.at("DO") {
            return Err(format!("{name}: no DO"));
        }
        self.i += 1;
        Ok(spec)
    }

    fn at_event_clause(&self) -> bool {
        (self.at("ON") && self.at_n(1, "COMPLETION"))
            || ["ENABLE", "DISABLE", "COMMENT", "DO"]
                .iter()
                .any(|w| self.at(w))
    }

    /// One clause between an event's schedule and its `DO`.
    fn event_clause(&mut self, spec: &mut EventSpec, r: &mut Routine) {
        let start = self.i;
        if self.at("ON") && self.at_n(1, "COMPLETION") {
            self.i += 2;
            let from = self.i;
            while self.i < self.toks.len() && !self.at("PRESERVE") {
                self.i += 1;
            }
            self.i = (self.i + 1).min(self.toks.len());
            spec.on_completion = Some(self.text(from, self.i));
        } else if self.at("ENABLE") || self.at("DISABLE") {
            self.i += if self.at_n(1, "ON") { 3 } else { 1 };
            self.i = self.i.min(self.toks.len());
            spec.status = Some(self.text(start, self.i));
        } else if self.at("COMMENT") {
            r.comment = self
                .toks
                .get(self.i + 1)
                .filter(|t| t.kind == Kind::Str)
                .map(|t| t.string_value(self.src));
            self.i += 2;
        } else {
            self.i += 1;
        }
    }

    fn characteristics(&mut self, r: &mut Routine) {
        while self.i < self.toks.len() && !self.at_body_start() {
            let start = self.i;
            if self.at("COMMENT") {
                self.i += 1;
                if let Some(t) = self.toks.get(self.i).filter(|t| t.kind == Kind::Str) {
                    r.comment = Some(t.string_value(self.src));
                }
                self.i += 1;
                continue;
            }
            let words: &[&[&str]] = &[
                &["LANGUAGE", "SQL"],
                &["NOT", "DETERMINISTIC"],
                &["DETERMINISTIC"],
                &["CONTAINS", "SQL"],
                &["NO", "SQL"],
                &["READS", "SQL", "DATA"],
                &["MODIFIES", "SQL", "DATA"],
                &["SQL", "SECURITY", "DEFINER"],
                &["SQL", "SECURITY", "INVOKER"],
            ];
            let Some(found) = words
                .iter()
                .find(|ws| ws.iter().enumerate().all(|(k, w)| self.at_n(k, w)))
            else {
                break;
            };
            self.i += found.len();
            r.characteristics.push(norm(&self.text(start, self.i)));
        }
    }

    /// The index of the next `;` at parenthesis depth 0, or the end.
    fn statement_end(&self, from: usize) -> usize {
        let mut j = from;
        while j < self.toks.len() {
            let t = &self.toks[j];
            if t.is_punct(self.src, b'(') {
                j = self.closing(j);
            } else if t.is_punct(self.src, b';') {
                return j;
            }
            j += 1;
        }
        self.toks.len()
    }

    /// The index of the first of `words` at depth 0 from `from` — parentheses and nested
    /// `CASE … END` expressions skipped — or the statement's end.
    fn until(&self, from: usize, words: &[&str]) -> usize {
        let mut j = from;
        let mut cases = 0usize;
        while j < self.toks.len() {
            let t = &self.toks[j];
            if t.is_punct(self.src, b'(') {
                j = self.closing(j) + 1;
                continue;
            }
            if t.is_punct(self.src, b';') {
                return j;
            }
            if t.is(self.src, "CASE") {
                cases += 1;
            } else if t.is(self.src, "END") && cases > 0 {
                cases -= 1;
            } else if cases == 0 && words.iter().any(|w| t.is(self.src, w)) {
                return j;
            }
            j += 1;
        }
        self.toks.len()
    }

    /// Statements until one of `stops` opens a statement (not consumed).
    fn list(&mut self, stops: &[&str]) -> Vec<ProcStmt> {
        let mut out = vec![];
        while self.i < self.toks.len() {
            if self.at_punct(b';') {
                self.i += 1;
                continue;
            }
            if stops.iter().any(|w| self.at(w)) {
                break;
            }
            self.statement(&mut out);
        }
        out
    }

    /// Consume `END <word>` (`END IF`, `END LOOP`, …), an optional label and `;`.
    fn end(&mut self, word: Option<&str>) {
        if self.at("END") {
            self.i += 1;
            if let Some(w) = word
                && self.at(w)
            {
                self.i += 1;
            }
        }
        if !self.at_punct(b';')
            && self
                .toks
                .get(self.i)
                .is_some_and(|t| matches!(t.kind, Kind::Word | Kind::Quoted))
            && !STATEMENT_WORDS.iter().any(|w| self.at(w))
            && !["END", "ELSE", "ELSEIF", "WHEN", "UNTIL"]
                .iter()
                .any(|w| self.at(w))
        {
            self.i += 1; // the closing label
        }
        if self.at_punct(b';') {
            self.i += 1;
        }
    }

    /// One statement at `self.i` into `out` (a `SET` of several targets is several).
    fn statement(&mut self, out: &mut Vec<ProcStmt>) {
        let start = self.i;
        let mut label = None;
        if self
            .toks
            .get(self.i + 1)
            .is_some_and(|t| t.is_punct(self.src, b':'))
            && ["BEGIN", "LOOP", "WHILE", "REPEAT"]
                .iter()
                .any(|w| self.at_n(2, w))
        {
            label = Some(self.toks[self.i].name(self.src));
            self.i += 2;
        }
        let head = self
            .toks
            .get(self.i)
            .map(|t| t.text(self.src).to_ascii_uppercase())
            .unwrap_or_default();
        let stmt = match head.as_str() {
            "BEGIN" => self.block(start, label),
            "IF" => self.if_(start),
            "CASE" => self.case(start),
            "WHILE" => {
                self.i += 1;
                let c = self.i;
                self.i = self.until(c, &["DO"]);
                let condition = self.text(c, self.i);
                self.i += 1;
                let body = self.list(&["END"]);
                self.end(Some("WHILE"));
                ProcStmt::Loop {
                    kind: LoopKind::While { condition },
                    body,
                    label,
                    span: self.span(start, self.i),
                }
            }
            "REPEAT" => {
                self.i += 1;
                let body = self.list(&["UNTIL"]);
                self.i += 1;
                let c = self.i;
                self.i = self.until(c, &["END"]);
                let until = self.text(c, self.i);
                self.end(Some("REPEAT"));
                ProcStmt::Loop {
                    kind: LoopKind::Repeat { until },
                    body,
                    label,
                    span: self.span(start, self.i),
                }
            }
            "LOOP" => {
                self.i += 1;
                let body = self.list(&["END"]);
                self.end(Some("LOOP"));
                ProcStmt::Loop {
                    kind: LoopKind::Plain,
                    body,
                    label,
                    span: self.span(start, self.i),
                }
            }
            "SET" => return self.set(start, out),
            _ => self.simple(start, &head),
        };
        out.push(stmt);
    }

    fn block(&mut self, start: usize, label: Option<String>) -> ProcStmt {
        self.i += 1;
        if self.at("NOT") && self.at_n(1, "ATOMIC") {
            self.i += 2;
        }
        let (mut declarations, mut body, mut exception) = (vec![], vec![], vec![]);
        while self.i < self.toks.len() && !self.at("END") {
            if self.at_punct(b';') {
                self.i += 1;
            } else if self.at("DECLARE") {
                self.declare(&mut declarations, &mut body, &mut exception);
            } else {
                self.statement(&mut body);
            }
        }
        self.end(None);
        // A label on a block (`proc: BEGIN … END proc`) is only a target for `LEAVE`, whose `Exit`
        // names it; the block records no label of its own.
        let _ = label;
        ProcStmt::Block {
            declarations,
            body,
            exception,
            span: self.span(start, self.i),
        }
    }

    fn declare(
        &mut self,
        decls: &mut Vec<VarDecl>,
        body: &mut Vec<ProcStmt>,
        handlers: &mut Vec<ExceptionHandler>,
    ) {
        let start = self.i;
        self.i += 1;
        if ["CONTINUE", "EXIT", "UNDO"].iter().any(|w| self.at(w)) && self.at_n(1, "HANDLER") {
            handlers.push(self.handler(start));
            return;
        }
        let end = self.statement_end(self.i);
        let names = self.declared_names(end);
        let span = self.span(start, end);
        let first = names.first().cloned().unwrap_or_default();
        if self.at("CURSOR") && self.at_n(1, "FOR") {
            body.push(ProcStmt::Cursor {
                op: CursorOp::Declare,
                name: first,
                query: Some(self.text(self.i + 2, end)),
                into: None,
                span,
            });
        } else if self.at("CONDITION") && self.at_n(1, "FOR") {
            decls.push(VarDecl {
                name: first,
                data_type: "CONDITION".into(),
                default: Some(norm(&self.text(self.i + 2, end))),
                constant: false,
                span,
            });
        } else {
            let default_at = self.until(self.i, &["DEFAULT"]).min(end);
            let data_type = norm(&self.text(self.i, default_at));
            let default = (default_at < end).then(|| self.text(default_at + 1, end));
            decls.extend(names.into_iter().map(|name| VarDecl {
                name,
                data_type: data_type.clone(),
                default: default.clone(),
                constant: false,
                span,
            }));
        }
        self.i = (end + 1).min(self.toks.len());
    }

    /// The names a `DECLARE` lists before its type: `DECLARE a, b INT`.
    fn declared_names(&mut self, end: usize) -> Vec<String> {
        let mut names = vec![];
        while self.i < end {
            names.push(self.toks[self.i].name(self.src));
            self.i += 1;
            if !self.at_punct(b',') {
                break;
            }
            self.i += 1;
        }
        names
    }

    /// `DECLARE {CONTINUE|EXIT|UNDO} HANDLER FOR cond[, cond…] statement`: the action first, then
    /// the conditions as written.
    fn handler(&mut self, start: usize) -> ExceptionHandler {
        let action = self.toks[self.i].text(self.src).to_ascii_uppercase();
        self.i += 2;
        if self.at("FOR") {
            self.i += 1;
        }
        let mut conditions = vec![action];
        loop {
            let c = self.i;
            self.i += if self.at("SQLSTATE") && self.at_n(1, "VALUE") {
                3
            } else if self.at("SQLSTATE") || (self.at("NOT") && self.at_n(1, "FOUND")) {
                2
            } else {
                1
            };
            conditions.push(norm(&self.text(c, self.i)));
            if !self.at_punct(b',') {
                break;
            }
            self.i += 1;
        }
        let mut body = vec![];
        if self.i < self.toks.len() {
            self.statement(&mut body);
        }
        ExceptionHandler {
            conditions,
            body,
            span: self.span(start, self.i),
        }
    }

    fn if_(&mut self, start: usize) -> ProcStmt {
        let mut branches = vec![];
        let mut else_branch = None;
        self.i += 1;
        loop {
            let c = self.i;
            self.i = self.until(c, &["THEN"]);
            let cond = self.text(c, self.i);
            self.i += 1;
            let body = self.list(&["ELSEIF", "ELSE", "END"]);
            branches.push((cond, body));
            if self.at("ELSEIF") {
                self.i += 1;
                continue;
            }
            if self.at("ELSE") {
                self.i += 1;
                else_branch = Some(self.list(&["END"]));
            }
            break;
        }
        self.end(Some("IF"));
        ProcStmt::If {
            branches,
            else_branch,
            span: self.span(start, self.i),
        }
    }

    fn case(&mut self, start: usize) -> ProcStmt {
        self.i += 1;
        let operand = if self.at("WHEN") {
            None
        } else {
            let c = self.i;
            self.i = self.until(c, &["WHEN"]);
            Some(self.text(c, self.i))
        };
        let mut branches = vec![];
        let mut else_branch = None;
        while self.at("WHEN") {
            self.i += 1;
            let c = self.i;
            self.i = self.until(c, &["THEN"]);
            let label = self.text(c, self.i);
            self.i += 1;
            branches.push((label, self.list(&["WHEN", "ELSE", "END"])));
        }
        if self.at("ELSE") {
            self.i += 1;
            else_branch = Some(self.list(&["END"]));
        }
        self.end(Some("CASE"));
        ProcStmt::Case {
            operand,
            branches,
            else_branch,
            span: self.span(start, self.i),
        }
    }

    /// `SET a = x, b := y`: one `Assign` each. `SET TRANSACTION …`, `SET NAMES …` and
    /// `SET CHARACTER SET …` are session statements (`Sql`).
    fn set(&mut self, start: usize, out: &mut Vec<ProcStmt>) {
        let end = self.statement_end(start);
        let session = ["TRANSACTION", "NAMES", "CHARACTER", "CHARSET"]
            .iter()
            .any(|w| self.at_n(1, w))
            || (["GLOBAL", "SESSION", "LOCAL", "PERSIST"]
                .iter()
                .any(|w| self.at_n(1, w))
                && self.at_n(2, "TRANSACTION"));
        if session {
            out.push(ProcStmt::Sql {
                sql: self.text(start, end),
                into: None,
                span: self.span(start, end),
            });
            self.i = (end + 1).min(self.toks.len());
            return;
        }
        for (piece, j) in self.assignments(start + 1, end) {
            let span_start = if piece == start + 1 { start } else { piece };
            out.push(self.assignment(piece, j, span_start));
        }
        self.i = (end + 1).min(self.toks.len());
    }

    /// The comma-separated assignments of a `SET`, `[a, b)` each.
    fn assignments(&self, from: usize, end: usize) -> Vec<(usize, usize)> {
        let mut out = vec![];
        let mut piece = from;
        let mut j = from;
        while j < end {
            if self.toks[j].is_punct(self.src, b'(') {
                j = self.closing(j) + 1;
                continue;
            }
            if self.toks[j].is_punct(self.src, b',') {
                out.push((piece, j));
                piece = j + 1;
            }
            j += 1;
        }
        out.push((piece, end));
        out
    }

    /// `target = expr` (or `:=`) in tokens `[piece, j)`.
    fn assignment(&self, piece: usize, j: usize, span_start: usize) -> ProcStmt {
        let eq = (piece..j)
            .find(|&k| self.toks[k].is_punct(self.src, b'=') || self.toks[k].is_op(self.src, ":="));
        match eq {
            Some(eq) if eq > piece => ProcStmt::Assign {
                target: norm(&self.text(piece, eq)),
                expr: self.text(eq + 1, j),
                span: self.span(span_start, j),
            },
            _ => ProcStmt::Unrecovered {
                raw: self.text(piece, j),
                reason: "SET without an assignment".into(),
                span: self.span(span_start, j),
            },
        }
    }

    /// A statement that ends at its `;`.
    fn simple(&mut self, start: usize, head: &str) -> ProcStmt {
        let end = self.statement_end(start);
        let span = self.span(start, end);
        let next = |k: usize| {
            self.toks
                .get(start + k)
                .map(|t| t.text(self.src).to_ascii_uppercase())
                .unwrap_or_default()
        };
        let stmt = match head {
            "SELECT" | "WITH" => self.select(start, end, span),
            "DROP" if next(1) == "PREPARE" => ProcStmt::Cursor {
                op: CursorOp::Deallocate,
                name: self.text(start + 2, end),
                query: None,
                into: None,
                span,
            },
            "DEALLOCATE" => ProcStmt::Cursor {
                op: CursorOp::Deallocate,
                name: self.text(start + 2, end),
                query: None,
                into: None,
                span,
            },
            h if SQL_WORDS.contains(&h) => ProcStmt::Sql {
                sql: self.text(start, end),
                into: None,
                span,
            },
            "CALL" => {
                let call = self.text(start + 1, end);
                let sql = if call.contains('(') {
                    call
                } else {
                    format!("{call}()")
                };
                ProcStmt::Perform { sql, span }
            }
            "RETURN" => ProcStmt::Return {
                value: Some(self.text(start + 1, end)),
                query: None,
                next: false,
                span,
            },
            "LEAVE" | "ITERATE" => ProcStmt::Exit {
                label: (end > start + 1).then(|| self.toks[start + 1].name(self.src)),
                when: None,
                is_continue: head == "ITERATE",
                span,
            },
            "OPEN" | "CLOSE" => ProcStmt::Cursor {
                op: if head == "OPEN" {
                    CursorOp::Open
                } else {
                    CursorOp::Close
                },
                name: self.text(start + 1, end),
                query: None,
                into: None,
                span,
            },
            "FETCH" => self.fetch(start, end, span),
            "PREPARE" => {
                let from = self.until(start, &["FROM"]).min(end);
                ProcStmt::DynamicExecute {
                    expr: self.text(from + 1, end),
                    using: vec![],
                    into: None,
                    span,
                }
            }
            "EXECUTE" => {
                let using = self.until(start, &["USING"]).min(end);
                ProcStmt::DynamicExecute {
                    expr: self.text(start + 1, using),
                    using: if using < end {
                        self.split_commas(using + 1, end)
                    } else {
                        vec![]
                    },
                    into: None,
                    span,
                }
            }
            "SIGNAL" | "RESIGNAL" => {
                let message = (start..end)
                    .find(|&k| self.toks[k].is(self.src, "MESSAGE_TEXT"))
                    .and_then(|k| self.toks.get(k + 2))
                    .filter(|t| t.kind == Kind::Str)
                    .map(|t| t.string_value(self.src))
                    .unwrap_or_else(|| norm(&self.text(start + 1, end)));
                ProcStmt::Raise {
                    level: "error".into(),
                    message,
                    span,
                }
            }
            _ => ProcStmt::Unrecovered {
                raw: self.text(start, end),
                reason: format!("`{head}` is not a statement this reader knows"),
                span,
            },
        };
        self.i = (end + 1).min(self.toks.len());
        stmt
    }

    /// `SELECT … INTO v, w …`: the targets, and the statement with its `INTO` clause blanked.
    fn select(&self, start: usize, end: usize, span: Span) -> ProcStmt {
        let Some(k) = self.select_into_at(start, end) else {
            return ProcStmt::Sql {
                sql: self.text(start, end),
                into: None,
                span,
            };
        };
        let (targets, m) = self.select_targets(k + 1, end);
        let base = self.toks[start].start;
        let mut sql = self.text(start, end).into_bytes();
        let blank_to = self.toks.get(m.saturating_sub(1)).map_or(0, |t| t.end) - base;
        crate::lex::blank(&mut sql, self.toks[k].start - base, blank_to);
        ProcStmt::Sql {
            sql: String::from_utf8(sql).expect("ASCII blanked"),
            into: Some(targets),
            span,
        }
    }

    /// The `INTO` of a `SELECT … INTO vars` at depth 0 (not `INTO OUTFILE` / `DUMPFILE`).
    fn select_into_at(&self, start: usize, end: usize) -> Option<usize> {
        let mut j = start;
        while j < end {
            let t = &self.toks[j];
            if t.is_punct(self.src, b'(') {
                j = self.closing(j) + 1;
                continue;
            }
            if t.is(self.src, "INTO") {
                let file = self
                    .toks
                    .get(j + 1)
                    .is_some_and(|t| t.is(self.src, "OUTFILE") || t.is(self.src, "DUMPFILE"));
                return (!file).then_some(j);
            }
            j += 1;
        }
        None
    }

    /// The targets after `INTO`: names and `@vars` separated by commas; and the index after them.
    fn select_targets(&self, mut m: usize, end: usize) -> (Vec<String>, usize) {
        let mut targets = vec![];
        while let Some(t) = self
            .toks
            .get(m)
            .filter(|t| m < end && matches!(t.kind, Kind::Word | Kind::Quoted | Kind::Var))
        {
            let mut name = t.text(self.src).to_string();
            m += 1;
            while m + 1 < end && self.toks[m].is_punct(self.src, b'.') {
                name.push('.');
                name.push_str(self.toks[m + 1].text(self.src));
                m += 2;
            }
            targets.push(name);
            if m < end && self.toks[m].is_punct(self.src, b',') {
                m += 1;
            } else {
                break;
            }
        }
        (targets, m)
    }

    /// `FETCH [[NEXT] FROM] c INTO a, b`.
    fn fetch(&self, start: usize, end: usize, span: Span) -> ProcStmt {
        let mut j = start + 1;
        if self.toks.get(j).is_some_and(|t| t.is(self.src, "NEXT")) {
            j += 1;
        }
        if self.toks.get(j).is_some_and(|t| t.is(self.src, "FROM")) {
            j += 1;
        }
        let into = self.until(j, &["INTO"]).min(end);
        ProcStmt::Cursor {
            op: CursorOp::Fetch,
            name: self.text(j, into),
            query: None,
            into: (into < end).then(|| self.split_commas(into + 1, end)),
            span,
        }
    }
}

/// Whitespace runs as one space.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
