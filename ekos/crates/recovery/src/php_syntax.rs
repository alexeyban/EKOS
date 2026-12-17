//! RFC 0324 §3 — a PHP file read into an owned declaration model with `mago-syntax` (pure Rust,
//! PHP 5.6–8.x, error-recovering, byte spans).
//!
//! What is kept: namespaces and `use` imports (names resolved through them), classes, interfaces,
//! traits and enums with `extends` / `implements` / trait uses, modifiers, constants with literal
//! values, properties with literal defaults, Dolibarr's `$fields` array (RFC 0324 §3.4),
//! functions and methods with their parameters, declared types and PHPDoc, `require` / `include`
//! paths, `define()` constants — and the SQL each function assembles (RFC 0324 §3.3).
//!
//! **SQL assembly.** Within one function body, in source order, a variable's text is followed
//! through `$v = …` and `$v .= …`; a call that executes SQL (`->query($sql)`, `mysqli_query`)
//! takes the text its argument folds to. Literals, interpolated strings and `.` concatenations
//! fold; `MAIN_DB_PREFIX`, `$this->prop`, `self::CONST` and global constants are kept as
//! [`Piece`] markers and resolved later against the whole project (a class's property may be
//! declared in its parent, in another file); everything else is a placeholder. Branches are
//! followed in source order, so the text of both arms is kept: a footprint over-approximates,
//! it never misses a table.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::cst::{
    Access, Argument, ArgumentList, ArrayElement, Assignment, AssignmentOperator, Block, Call,
    Class, ClassLikeConstantSelector, ClassLikeMember, ClassLikeMemberSelector, CompositeString,
    Construct, Expression, Extends, Function, FunctionCall, FunctionLikeParameterList,
    FunctionLikeReturnTypeHint, Identifier, If, IfBody, Implements, Literal, LiteralString,
    LocalIdentifier, Method, MethodBody, MethodCall, Modifier, NamespaceBody, Program, Property,
    PropertyItem, Statement, StringPart, Switch, SwitchBody, SwitchCase, TriviaKind,
    UnaryPrefixOperator, UseItem, UseItems, Variable,
};
use mago_syntax::walker::{Walker, walk_block};
use std::collections::{BTreeMap, HashMap};

/// One part of assembled SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// A global constant: `MAIN_DB_PREFIX`, a `define()`d name.
    Const(String),
    /// `$this->name`: a property of the method's class or an ancestor.
    Prop(String),
    /// `self::NAME` / `static::NAME` (`None`), or `Other::NAME`.
    ClassConst(Option<String>, String),
    /// Anything else: a value only known at run time.
    Unknown,
}

/// SQL a function hands to an executing call, before resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSql {
    pub line: u32,
    /// `->query`, `mysqli_query`, …
    pub call: String,
    /// The texts the argument may hold: one per combination of exclusive branches (`if` / `else`,
    /// `switch`, `?:`) that reached the call, at most [`MAX_ALTERNATIVES`].
    pub alternatives: Vec<Vec<Piece>>,
    /// The cap was hit in this body at or before the call: more texts may reach it.
    pub truncated: bool,
}

/// Texts a variable may hold.
type Alts = Vec<Vec<Piece>>;

/// Cap on the alternative texts followed per variable and per call.
pub const MAX_ALTERNATIVES: usize = 8;

/// Every concatenation of one of `a` with one of `b`, distinct, capped.
fn cross(a: &Alts, b: &Alts, truncated: &std::cell::Cell<bool>) -> Alts {
    let mut out: Alts = Vec::new();
    for x in a {
        for y in b {
            let mut v = x.clone();
            v.extend(y.iter().cloned());
            if !out.contains(&v) {
                if out.len() == MAX_ALTERNATIVES {
                    truncated.set(true);
                    return out;
                }
                out.push(v);
            }
        }
    }
    out
}

/// `a` and `b` as one set of alternatives, distinct, capped.
fn union(mut a: Alts, b: Alts, truncated: &std::cell::Cell<bool>) -> Alts {
    for v in b {
        if !a.contains(&v) {
            if a.len() == MAX_ALTERNATIVES {
                truncated.set(true);
                break;
            }
            a.push(v);
        }
    }
    a
}

fn one(p: Piece) -> Alts {
    vec![vec![p]]
}

/// One parameter of a function or method.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Param {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_reference: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub variadic: bool,
}

/// A function or a method.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FunctionDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub returns: Option<String>,
    /// `public`, `protected`, `private`; `None` for a function.
    pub visibility: Option<String>,
    pub is_static: bool,
    pub is_abstract: bool,
    pub doc: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    pub sql: Vec<RawSql>,
}

/// A property and its literal default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PropertyDecl {
    pub default: Option<String>,
    pub is_static: bool,
    pub line: u32,
}

/// One entry of a Dolibarr `$fields` array: the column and its attributes as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldDecl {
    pub column: String,
    /// Literal attributes (`type`, `label`, `notnull`, `default`, `comment`, …), as text.
    pub attrs: BTreeMap<String, String>,
    /// `arrayofkeyval`: code → label.
    pub values: BTreeMap<String, String>,
    pub line: u32,
}

/// A class, interface, trait or enum.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassDecl {
    /// `class`, `interface`, `trait`, `enum`.
    pub kind: &'static str,
    pub name: String,
    pub namespace: Option<String>,
    /// `Ns\Name` (just `Name` outside a namespace).
    pub qualified: String,
    pub extends: Vec<String>,
    pub implements: Vec<String>,
    pub traits: Vec<String>,
    pub modifiers: Vec<String>,
    pub doc: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    /// Literal values of its constants.
    pub constants: BTreeMap<String, String>,
    pub properties: BTreeMap<String, PropertyDecl>,
    /// Dolibarr's `$fields` (RFC 0324 §3.4).
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<FunctionDecl>,
}

/// A `require` / `include` and what its path folds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    pub line: u32,
    pub pieces: Vec<Piece>,
    /// The path is relative to the including file (`__DIR__ . '/x.php'`).
    pub relative_to_file: bool,
}

/// What one file declares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhpFile {
    pub classes: Vec<ClassDecl>,
    pub functions: Vec<FunctionDecl>,
    pub includes: Vec<Include>,
    /// SQL run by the file's top-level code (a page script), outside every function.
    pub script_sql: Vec<RawSql>,
    /// `define('NAME', 'literal')` and top-level `const NAME = literal`.
    pub defines: BTreeMap<String, String>,
    pub parse_errors: usize,
    /// The file holds PHP code (not only inline HTML).
    pub has_code: bool,
}

/// Methods whose first argument is SQL that runs.
const EXEC_METHODS: &[&str] = &["query", "prepare", "exec", "executequery"];
/// Functions whose SQL argument is the second (`mysqli_query($link, $sql)`) or first.
const EXEC_FUNCTIONS: &[(&str, usize)] = &[
    ("mysqli_query", 1),
    ("mysqli_real_query", 1),
    ("mysqli_prepare", 1),
    ("pg_query", 1),
    ("mysql_query", 0),
];

/// Read `source` (the file at `path`).
pub fn parse(path: &str, source: &str) -> PhpFile {
    let arena = LocalArena::new();
    let program = mago_syntax::parser::parse_file_content(
        &arena,
        FileId::new(path.as_bytes()),
        source.as_bytes(),
    );
    let reader = Reader::new(source.as_bytes(), program);
    let mut file = PhpFile {
        parse_errors: program.errors.len(),
        has_code: program.has_script(),
        ..Default::default()
    };
    let mut scope = Scope::default();
    reader.statements(program.statements.as_slice(), &mut scope, &mut file);
    let mut files = FileWalk::default();
    walk_program_files(&reader, program, &mut files);
    files.resolve_by_variable();
    file.includes = files.includes;
    file.script_sql = reader.script_sql(program.statements.as_slice());
    file.defines.extend(files.defines);
    file
}

fn walk_program_files<'ast, 'arena>(
    reader: &Reader<'_>,
    program: &'ast Program<'arena>,
    files: &mut FileWalk,
) {
    let w = FileWalker { reader };
    for s in program.statements.iter() {
        w.walk_statement(s, files);
    }
}

/// Names in force while reading: the namespace and its `use` imports.
#[derive(Debug, Clone, Default)]
struct Scope {
    namespace: Option<String>,
    /// alias (lower case) → fully qualified name.
    uses: HashMap<String, String>,
}

impl Scope {
    /// A class name as written, resolved: `\A\B` as is, an imported alias, else in the namespace.
    fn resolve(&self, written: &str) -> String {
        if let Some(abs) = written.strip_prefix('\\') {
            return abs.to_string();
        }
        let (head, rest) = match written.split_once('\\') {
            Some((h, r)) => (h, Some(r)),
            None => (written, None),
        };
        if let Some(full) = self.uses.get(&head.to_ascii_lowercase()) {
            return match rest {
                Some(r) => format!("{full}\\{r}"),
                None => full.clone(),
            };
        }
        match &self.namespace {
            Some(ns) if !is_builtin_type(written) => format!("{ns}\\{written}"),
            _ => written.to_string(),
        }
    }

    fn qualify(&self, local: &str) -> String {
        match &self.namespace {
            Some(ns) => format!("{ns}\\{local}"),
            None => local.to_string(),
        }
    }
}

fn is_builtin_type(n: &str) -> bool {
    matches!(
        n.to_ascii_lowercase().as_str(),
        "self" | "static" | "parent" | "stdclass" | "exception" | "throwable" | "traversable"
    )
}

/// The source and what locating text in it needs.
struct Reader<'s> {
    src: &'s [u8],
    line_starts: Vec<usize>,
    /// `(start, end)` byte offsets of every doc block, in order.
    docs: Vec<(usize, usize)>,
}

impl<'s> Reader<'s> {
    fn new(src: &'s [u8], program: &Program<'_>) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(
            src.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i + 1),
        );
        let docs = program
            .trivia
            .iter()
            .filter(|t| t.kind == TriviaKind::DocBlockComment)
            .map(|t| (t.span.start.offset as usize, t.span.end.offset as usize))
            .collect();
        Self {
            src,
            line_starts,
            docs,
        }
    }

    fn line(&self, offset: u32) -> u32 {
        match self.line_starts.binary_search(&(offset as usize)) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    fn text(&self, span: mago_span::Span) -> String {
        let (a, b) = (span.start.offset as usize, span.end.offset as usize);
        String::from_utf8_lossy(&self.src[a.min(self.src.len())..b.min(self.src.len())])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The doc block written right before `start` (only whitespace between), cleaned.
    fn doc_before(&self, start: u32) -> Option<String> {
        let start = start as usize;
        let i = self.docs.partition_point(|(_, end)| *end <= start);
        let (a, b) = *self.docs.get(i.checked_sub(1)?)?;
        if !self.src[b..start].iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        Some(clean_doc(&String::from_utf8_lossy(&self.src[a..b])))
    }

    fn statements(&self, stmts: &[Statement<'_>], scope: &mut Scope, file: &mut PhpFile) {
        for s in stmts {
            self.statement(s, scope, file);
        }
    }

    fn statement(&self, s: &Statement<'_>, scope: &mut Scope, file: &mut PhpFile) {
        match s {
            Statement::Namespace(n) => {
                let mut inner = Scope {
                    namespace: n
                        .name
                        .as_ref()
                        .map(|i| name_of(i).trim_start_matches('\\').to_string()),
                    uses: HashMap::new(),
                };
                match &n.body {
                    NamespaceBody::Implicit(b) => {
                        // An implicit namespace runs to the next one: its scope continues.
                        *scope = inner;
                        self.statements(b.statements.as_slice(), scope, file);
                    }
                    NamespaceBody::BraceDelimited(b) => {
                        self.statements(b.statements.as_slice(), &mut inner, file);
                    }
                }
            }
            Statement::Use(u) => use_items(&u.items, scope),
            Statement::Class(c) => file.classes.push(self.class(c, scope)),
            Statement::Interface(c) => file.classes.push(self.class_like(
                "interface",
                (&c.name, c.span()),
                (c.extends.as_ref(), None),
                c.members.as_slice(),
                scope,
                vec![],
            )),
            Statement::Trait(c) => file.classes.push(self.class_like(
                "trait",
                (&c.name, c.span()),
                (None, None),
                c.members.as_slice(),
                scope,
                vec![],
            )),
            Statement::Enum(c) => file.classes.push(self.class_like(
                "enum",
                (&c.name, c.span()),
                (None, c.implements.as_ref()),
                c.members.as_slice(),
                scope,
                vec![],
            )),
            Statement::Function(f) => file.functions.push(self.function(f, scope)),
            Statement::Constant(c) => {
                for item in c.items.iter() {
                    if let Some(v) = literal_text(item.value) {
                        file.defines.insert(bytes(item.name.value), v);
                    }
                }
            }
            Statement::Block(b) => self.statements(b.statements.as_slice(), scope, file),
            // `if (!class_exists('X')) { class X … }`: declarations inside conditions count.
            Statement::If(i) => {
                if let IfBody::Statement(b) = &i.body {
                    self.statement(b.statement, scope, file);
                    for c in b.else_if_clauses.iter() {
                        self.statement(c.statement, scope, file);
                    }
                    if let Some(e) = &b.else_clause {
                        self.statement(e.statement, scope, file);
                    }
                }
            }
            _ => {}
        }
    }

    fn class(&self, c: &Class<'_>, scope: &Scope) -> ClassDecl {
        let modifiers = c.modifiers.iter().map(modifier_name).collect();
        self.class_like(
            "class",
            (&c.name, c.span()),
            (c.extends.as_ref(), c.implements.as_ref()),
            c.members.as_slice(),
            scope,
            modifiers,
        )
    }

    fn class_like(
        &self,
        kind: &'static str,
        (name, span): (&LocalIdentifier<'_>, mago_span::Span),
        (extends, implements): (Option<&Extends<'_>>, Option<&Implements<'_>>),
        members: &[ClassLikeMember<'_>],
        scope: &Scope,
        modifiers: Vec<String>,
    ) -> ClassDecl {
        let local = bytes(name.value);
        let mut c = ClassDecl {
            kind,
            qualified: scope.qualify(&local),
            name: local,
            namespace: scope.namespace.clone(),
            extends: extends
                .map(|e| e.types.iter().map(|t| scope.resolve(&name_of(t))).collect())
                .unwrap_or_default(),
            implements: implements
                .map(|e| e.types.iter().map(|t| scope.resolve(&name_of(t))).collect())
                .unwrap_or_default(),
            modifiers,
            doc: self.doc_before(span.start.offset),
            start_line: self.line(span.start.offset),
            end_line: self.line(span.end.offset),
            ..Default::default()
        };
        for m in members {
            self.member(m, scope, &mut c);
        }
        c
    }

    fn member(&self, m: &ClassLikeMember<'_>, scope: &Scope, c: &mut ClassDecl) {
        match m {
            ClassLikeMember::TraitUse(t) => {
                c.traits
                    .extend(t.trait_names.iter().map(|n| scope.resolve(&name_of(n))));
            }
            ClassLikeMember::Constant(k) => {
                for item in k.items.iter() {
                    if let Some(v) = literal_text(item.value) {
                        c.constants.insert(bytes(item.name.value), v);
                    }
                }
            }
            ClassLikeMember::Property(Property::Plain(p)) => {
                let is_static = p.modifiers.iter().any(|m| matches!(m, Modifier::Static(_)));
                for item in p.items.iter() {
                    self.property(item, is_static, c);
                }
            }
            ClassLikeMember::Method(m) => c.methods.push(self.method(m)),
            _ => {}
        }
    }

    fn property(&self, item: &PropertyItem<'_>, is_static: bool, c: &mut ClassDecl) {
        let (var, value) = match item {
            PropertyItem::Abstract(a) => (&a.variable, None),
            PropertyItem::Concrete(k) => (&k.variable, Some(k.value)),
        };
        let name = bytes(var.name).trim_start_matches('$').to_string();
        if name == "fields"
            && let Some(v) = value
        {
            c.fields = self.fields(v);
        }
        c.properties.insert(
            name,
            PropertyDecl {
                default: value.and_then(literal_text),
                is_static,
                line: self.line(var.span.start.offset),
            },
        );
    }

    /// Dolibarr's `$fields = array('col' => array('type' => …, …), …)`.
    fn fields(&self, value: &Expression<'_>) -> Vec<FieldDecl> {
        let Some(entries) = array_elements(value) else {
            return vec![];
        };
        entries
            .iter()
            .filter_map(|e| match e {
                ArrayElement::KeyValue(kv) => Some(kv),
                _ => None,
            })
            .filter_map(|kv| {
                let column = literal_text(kv.key)?;
                let mut f = FieldDecl {
                    column,
                    line: self.line(kv.key.span().start.offset),
                    ..Default::default()
                };
                for attr in array_elements(kv.value)?.iter() {
                    let ArrayElement::KeyValue(a) = attr else {
                        continue;
                    };
                    let Some(key) = literal_text(a.key) else {
                        continue;
                    };
                    if key == "arrayofkeyval" {
                        f.values = key_values(a.value);
                    } else if let Some(v) = literal_text(a.value) {
                        f.attrs.insert(key, v);
                    }
                }
                Some(f)
            })
            .collect()
    }

    fn signature(
        &self,
        params: &FunctionLikeParameterList<'_>,
        returns: Option<&FunctionLikeReturnTypeHint<'_>>,
    ) -> (Vec<Param>, Option<String>) {
        let params = params
            .parameters
            .iter()
            .map(|p| Param {
                name: bytes(p.variable.name),
                r#type: p.hint.as_ref().map(|h| self.text(h.span())),
                default: p.default_value.as_ref().map(|d| self.text(d.value.span())),
                by_reference: p.ampersand.is_some(),
                variadic: p.ellipsis.is_some(),
            })
            .collect();
        (params, returns.map(|r| self.text(r.hint.span())))
    }

    fn method(&self, m: &Method<'_>) -> FunctionDecl {
        let (params, returns) = self.signature(&m.parameter_list, m.return_type_hint.as_ref());
        let visibility = m
            .modifiers
            .iter()
            .find_map(|m| match m {
                Modifier::Public(_) => Some("public"),
                Modifier::Protected(_) => Some("protected"),
                Modifier::Private(_) => Some("private"),
                _ => None,
            })
            .unwrap_or("public");
        let span = m.span();
        let sql = match &m.body {
            MethodBody::Concrete(b) => self.sql_of(b),
            MethodBody::Abstract(_) => vec![],
        };
        FunctionDecl {
            name: bytes(m.name.value),
            params,
            returns,
            visibility: Some(visibility.into()),
            is_static: m.modifiers.iter().any(|x| matches!(x, Modifier::Static(_))),
            is_abstract: m
                .modifiers
                .iter()
                .any(|x| matches!(x, Modifier::Abstract(_))),
            doc: self.doc_before(span.start.offset),
            start_line: self.line(span.start.offset),
            end_line: self.line(span.end.offset),
            sql,
        }
    }

    fn function(&self, f: &Function<'_>, scope: &Scope) -> FunctionDecl {
        let (params, returns) = self.signature(&f.parameter_list, f.return_type_hint.as_ref());
        let span = f.span();
        FunctionDecl {
            name: scope.qualify(&bytes(f.name.value)),
            params,
            returns,
            doc: self.doc_before(span.start.offset),
            start_line: self.line(span.start.offset),
            end_line: self.line(span.end.offset),
            sql: self.sql_of(&f.body),
            ..Default::default()
        }
    }

    /// The SQL a function body hands to executing calls (see the module documentation).
    fn sql_of(&self, body: &Block<'_>) -> Vec<RawSql> {
        let mut state = SqlState::default();
        walk_block(&SqlWalker { reader: self }, body, &mut state);
        state.out
    }

    /// SQL in top-level code: every statement that is not a declaration, namespaces entered.
    fn script_sql(&self, stmts: &[Statement<'_>]) -> Vec<RawSql> {
        let mut state = SqlState::default();
        let walker = SqlWalker { reader: self };
        self.script_statements(stmts, &walker, &mut state);
        state.out
    }

    fn script_statements(&self, stmts: &[Statement<'_>], w: &SqlWalker<'_, '_>, st: &mut SqlState) {
        for s in stmts {
            match s {
                Statement::Namespace(n) => match &n.body {
                    NamespaceBody::Implicit(b) => {
                        self.script_statements(b.statements.as_slice(), w, st)
                    }
                    NamespaceBody::BraceDelimited(b) => {
                        self.script_statements(b.statements.as_slice(), w, st)
                    }
                },
                Statement::Class(_)
                | Statement::Interface(_)
                | Statement::Trait(_)
                | Statement::Enum(_)
                | Statement::Function(_) => {}
                other => w.walk_statement(other, st),
            }
        }
    }

    /// What an expression folds to: its alternative texts.
    fn fold(&self, e: &Expression<'_>, st: &SqlState) -> Alts {
        match e {
            Expression::Literal(Literal::String(s)) => one(Piece::Text(string_value(s))),
            Expression::Literal(Literal::Integer(_) | Literal::Float(_)) => {
                one(Piece::Text(self.text(e.span())))
            }
            Expression::CompositeString(c) => self.fold_composite(c, st),
            Expression::Binary(b) if b.operator.is_concatenation() => {
                cross(&self.fold(b.lhs, st), &self.fold(b.rhs, st), &st.truncated)
            }
            Expression::Parenthesized(p) => self.fold(p.expression, st),
            // `$a ? 'x' : 'y'` is two texts; `$a ?: 'y'` keeps `$a`'s.
            Expression::Conditional(c) => {
                let then = self.fold(c.then.unwrap_or(c.condition), st);
                union(then, self.fold(c.r#else, st), &st.truncated)
            }
            Expression::ConstantAccess(c) => one(Piece::Const(
                name_of(&c.name).trim_start_matches('\\').to_string(),
            )),
            Expression::Variable(Variable::Direct(v)) => st
                .vars
                .get(&bytes(v.name))
                .cloned()
                .unwrap_or_else(|| one(Piece::Unknown)),
            Expression::Access(a) => vec![fold_access(a)],
            Expression::Call(c) => vec![fold_call(c)],
            _ => one(Piece::Unknown),
        }
    }

    /// The first text an expression folds to (include paths have no branches worth following).
    fn fold_first(&self, e: &Expression<'_>, st: &SqlState) -> Vec<Piece> {
        self.fold(e, st).into_iter().next().unwrap_or_default()
    }

    fn fold_composite(&self, c: &CompositeString<'_>, st: &SqlState) -> Alts {
        let parts = match c {
            CompositeString::Interpolated(i) => i.parts.as_slice(),
            CompositeString::Document(d) => d.parts.as_slice(),
            CompositeString::ShellExecute(_) => return one(Piece::Unknown),
        };
        parts.iter().fold(vec![vec![]], |acc, p| {
            let part = match p {
                StringPart::Literal(l) => one(Piece::Text(bytes(l.value.unwrap_or(l.raw)))),
                StringPart::Expression(e) => self.fold(e, st),
                StringPart::BracedExpression(b) => self.fold(b.expression, st),
            };
            cross(&acc, &part, &st.truncated)
        })
    }
}

/// `$this->prop`, `self::CONST`; anything else unknown.
fn fold_access(a: &Access<'_>) -> Vec<Piece> {
    match a {
        Access::Property(p) if is_this(p.object) => match &p.property {
            ClassLikeMemberSelector::Identifier(i) => vec![Piece::Prop(bytes(i.value))],
            _ => vec![Piece::Unknown],
        },
        Access::ClassConstant(k) => {
            let class = match k.class {
                Expression::Self_(_) | Expression::Static(_) => None,
                Expression::Identifier(i) => Some(name_of(i)),
                _ => return vec![Piece::Unknown],
            };
            match &k.constant {
                ClassLikeConstantSelector::Identifier(i) => {
                    vec![Piece::ClassConst(class, bytes(i.value))]
                }
                _ => vec![Piece::Unknown],
            }
        }
        _ => vec![Piece::Unknown],
    }
}

/// A database helper that returns a piece of SQL (Dolibarr's `DoliDB`), else unknown.
fn fold_call(c: &Call<'_>) -> Vec<Piece> {
    let Call::Method(m) = c else {
        return vec![Piece::Unknown];
    };
    match method_name(&m.method).as_str() {
        "prefix" => vec![Piece::Const("MAIN_DB_PREFIX".into())],
        "order" => vec![Piece::Text(" ORDER BY ".into()), Piece::Unknown],
        "plimit" => vec![Piece::Text(" LIMIT 1".into())],
        _ => vec![Piece::Unknown],
    }
}

fn is_this(e: &Expression<'_>) -> bool {
    matches!(e, Expression::Variable(Variable::Direct(v)) if v.name == b"$this")
}

fn method_name(s: &ClassLikeMemberSelector<'_>) -> String {
    match s {
        ClassLikeMemberSelector::Identifier(i) => bytes(i.value).to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// One exclusive branch: walks its statements over the state it is given.
type Arm<'a> = Box<dyn FnOnce(&mut SqlState) + 'a>;

/// Per-body state of the SQL walk.
#[derive(Debug, Default)]
struct SqlState {
    vars: HashMap<String, Alts>,
    out: Vec<RawSql>,
    /// Set once a fold in this body dropped alternatives over the cap.
    truncated: std::cell::Cell<bool>,
}

impl SqlState {
    /// Run `arms` from the same starting variables and keep, per variable, every text any arm
    /// left. `fallthrough`: no arm may run (an `if` with `elseif`s and no `else`, a `switch`
    /// without `default`), so the texts before the branch stay possible too.
    fn branches(&mut self, arms: Vec<Arm<'_>>, fallthrough: bool) {
        let before = self.vars.clone();
        let mut ends: Vec<HashMap<String, Alts>> = Vec::new();
        for arm in arms {
            self.vars = before.clone();
            arm(self);
            ends.push(std::mem::take(&mut self.vars));
        }
        if fallthrough {
            ends.push(before);
        }
        let mut merged: HashMap<String, Alts> = HashMap::new();
        let names: std::collections::BTreeSet<String> =
            ends.iter().flat_map(|m| m.keys().cloned()).collect();
        for name in names {
            let mut alts: Alts = Vec::new();
            for end in &ends {
                let these = end
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| one(Piece::Unknown));
                alts = union(alts, these, &self.truncated);
            }
            merged.insert(name, alts);
        }
        self.vars = merged;
    }
}

struct SqlWalker<'r, 's> {
    reader: &'r Reader<'s>,
}

impl<'ast, 'arena> Walker<'ast, 'arena, SqlState> for SqlWalker<'_, '_> {
    fn walk_in_assignment(&self, a: &'ast Assignment<'arena>, st: &mut SqlState) {
        let Expression::Variable(Variable::Direct(v)) = a.lhs else {
            return;
        };
        let name = bytes(v.name);
        let rhs = self.reader.fold(a.rhs, st);
        let value = match a.operator {
            AssignmentOperator::Assign(_) => rhs,
            AssignmentOperator::Concat(_) => {
                let base = st
                    .vars
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| one(Piece::Unknown));
                cross(&base, &rhs, &st.truncated)
            }
            _ => one(Piece::Unknown),
        };
        st.vars.insert(name, value);
    }

    /// `if` / `elseif` / `else` arms are exclusive: each is followed from the same variables. An
    /// `if` with neither keeps its appends (optional filters are conjunctive and parse together).
    fn walk_if(&self, i: &'ast If<'arena>, st: &mut SqlState) {
        self.walk_expression(i.condition, st);
        type Arms<'x> = Vec<&'x [Statement<'x>]>;
        let (arms, has_else): (Arms<'_>, bool) = match &i.body {
            IfBody::Statement(b) => {
                let mut arms: Arms<'_> = vec![std::slice::from_ref(b.statement)];
                for c in b.else_if_clauses.iter() {
                    self.walk_expression(c.condition, st);
                    arms.push(std::slice::from_ref(c.statement));
                }
                if let Some(e) = &b.else_clause {
                    arms.push(std::slice::from_ref(e.statement));
                }
                (arms, b.else_clause.is_some())
            }
            IfBody::ColonDelimited(b) => {
                let mut arms: Arms<'_> = vec![b.statements.as_slice()];
                for c in b.else_if_clauses.iter() {
                    self.walk_expression(c.condition, st);
                    arms.push(c.statements.as_slice());
                }
                if let Some(e) = &b.else_clause {
                    arms.push(e.statements.as_slice());
                }
                (arms, b.else_clause.is_some())
            }
        };
        if arms.len() == 1 {
            for s in arms[0] {
                self.walk_statement(s, st);
            }
            return;
        }
        let arms = arms
            .into_iter()
            .map(|stmts| {
                Box::new(move |st: &mut SqlState| {
                    for s in stmts {
                        self.walk_statement(s, st);
                    }
                }) as Arm<'_>
            })
            .collect();
        st.branches(arms, !has_else);
    }

    /// `switch` cases are exclusive (a case that falls through into the next is followed only on
    /// its own: the common `break`-terminated shape).
    fn walk_switch(&self, sw: &'ast Switch<'arena>, st: &mut SqlState) {
        self.walk_expression(sw.expression, st);
        let cases = match &sw.body {
            SwitchBody::BraceDelimited(b) => b.cases.as_slice(),
            SwitchBody::ColonDelimited(b) => b.cases.as_slice(),
        };
        let has_default = cases.iter().any(|c| matches!(c, SwitchCase::Default(_)));
        let arms = cases
            .iter()
            .map(|c| {
                let stmts = match c {
                    SwitchCase::Expression(e) => e.statements.as_slice(),
                    SwitchCase::Default(d) => d.statements.as_slice(),
                };
                Box::new(move |st: &mut SqlState| {
                    for s in stmts {
                        self.walk_statement(s, st);
                    }
                }) as Arm<'_>
            })
            .collect();
        st.branches(arms, !has_default);
    }

    fn walk_in_method_call(&self, m: &'ast MethodCall<'arena>, st: &mut SqlState) {
        let name = method_name(&m.method);
        if !EXEC_METHODS.contains(&name.as_str()) {
            return;
        }
        if let Some(arg) = argument(&m.argument_list, 0) {
            self.record(arg, format!("->{name}"), m.span().start.offset, st);
        }
    }

    fn walk_in_function_call(&self, f: &'ast FunctionCall<'arena>, st: &mut SqlState) {
        let Expression::Identifier(i) = f.function else {
            return;
        };
        let name = name_of(i).trim_start_matches('\\').to_ascii_lowercase();
        let Some((_, pos)) = EXEC_FUNCTIONS.iter().find(|(n, _)| *n == name) else {
            return;
        };
        if let Some(arg) = argument(&f.argument_list, *pos) {
            self.record(arg, name, f.span().start.offset, st);
        }
    }
}

impl SqlWalker<'_, '_> {
    fn record(&self, arg: &Expression<'_>, call: String, offset: u32, st: &mut SqlState) {
        let alternatives: Alts = self
            .reader
            .fold(arg, st)
            .into_iter()
            .filter(|pieces| {
                pieces
                    .iter()
                    .any(|p| matches!(p, Piece::Text(t) if !t.trim().is_empty()))
            })
            .collect();
        // Sticky for the body: a variable capped earlier may reach this call.
        let truncated = st.truncated.get();
        if !alternatives.is_empty() {
            st.out.push(RawSql {
                line: self.reader.line(offset),
                call,
                alternatives,
                truncated,
            });
        }
    }
}

/// File-level walk: includes and `define()`s anywhere in the file.
#[derive(Debug, Default)]
struct FileWalk {
    includes: Vec<Include>,
    defines: BTreeMap<String, String>,
    /// Every literal each variable is assigned anywhere in the file.
    assigned: HashMap<String, std::collections::BTreeSet<String>>,
    /// `define('NAME', $var)`: resolved after the walk when `$var` has one literal value.
    by_variable: Vec<(String, String)>,
}

impl FileWalk {
    /// `define('MAIN_DB_PREFIX', $dolibarr_main_db_prefix)` after `$dolibarr_main_db_prefix =
    /// 'llx_'`: a constant defined from a variable the file assigns exactly one literal.
    fn resolve_by_variable(&mut self) {
        for (name, var) in std::mem::take(&mut self.by_variable) {
            if let Some(values) = self.assigned.get(&var)
                && let [value] = values.iter().collect::<Vec<_>>().as_slice()
            {
                self.defines.entry(name).or_insert_with(|| (*value).clone());
            }
        }
    }
}

struct FileWalker<'r, 's> {
    reader: &'r Reader<'s>,
}

impl<'ast, 'arena> Walker<'ast, 'arena, FileWalk> for FileWalker<'_, '_> {
    fn walk_in_construct(&self, c: &'ast Construct<'arena>, out: &mut FileWalk) {
        let value = match c {
            Construct::Include(i) => i.value,
            Construct::IncludeOnce(i) => i.value,
            Construct::Require(r) => r.value,
            Construct::RequireOnce(r) => r.value,
            _ => return,
        };
        let st = SqlState::default();
        let mut pieces = vec![];
        let mut relative_to_file = false;
        fold_path(self.reader, value, &st, &mut pieces, &mut relative_to_file);
        out.includes.push(Include {
            line: self.reader.line(c.span().start.offset),
            pieces,
            relative_to_file,
        });
    }

    fn walk_in_function_call(&self, f: &'ast FunctionCall<'arena>, out: &mut FileWalk) {
        let Expression::Identifier(i) = f.function else {
            return;
        };
        if !name_of(i)
            .trim_start_matches('\\')
            .eq_ignore_ascii_case("define")
        {
            return;
        }
        let (Some(k), Some(v)) = (argument(&f.argument_list, 0), argument(&f.argument_list, 1))
        else {
            return;
        };
        let Some(k) = literal_text(k) else { return };
        match (literal_text(v), v) {
            (Some(v), _) => {
                out.defines.insert(k, v);
            }
            (None, Expression::Variable(Variable::Direct(var))) => {
                out.by_variable.push((k, bytes(var.name)));
            }
            _ => {}
        }
    }

    fn walk_in_assignment(&self, a: &'ast Assignment<'arena>, out: &mut FileWalk) {
        if let (Expression::Variable(Variable::Direct(v)), AssignmentOperator::Assign(_)) =
            (a.lhs, &a.operator)
        {
            let values = out.assigned.entry(bytes(v.name)).or_default();
            // A non-literal assignment makes the variable's value unknown: two entries never fold.
            values.insert(literal_text(a.rhs).unwrap_or_else(|| "\u{0}".into()));
        }
    }
}

/// A path expression: `__DIR__` and `dirname(__FILE__)` mean the including file's directory.
fn fold_path(
    reader: &Reader<'_>,
    e: &Expression<'_>,
    st: &SqlState,
    out: &mut Vec<Piece>,
    relative: &mut bool,
) {
    match e {
        Expression::Binary(b) if b.operator.is_concatenation() => {
            fold_path(reader, b.lhs, st, out, relative);
            fold_path(reader, b.rhs, st, out, relative);
        }
        Expression::Parenthesized(p) => fold_path(reader, p.expression, st, out, relative),
        Expression::MagicConstant(_) if reader.text(e.span()).eq_ignore_ascii_case("__DIR__") => {
            *relative = true;
        }
        Expression::Call(Call::Function(f)) if matches!(f.function, Expression::Identifier(i) if name_of(i).eq_ignore_ascii_case("dirname")) =>
        {
            *relative = true;
        }
        _ => out.extend(reader.fold_first(e, st)),
    }
}

fn argument<'a, 'arena>(
    list: &'a ArgumentList<'arena>,
    i: usize,
) -> Option<&'a Expression<'arena>> {
    match list.arguments.get(i)? {
        Argument::Positional(p) => Some(p.value),
        Argument::Named(n) => Some(n.value),
    }
}

fn use_items(items: &UseItems<'_>, scope: &mut Scope) {
    let mut add = |prefix: Option<String>, item: &UseItem<'_>| {
        let name = name_of(&item.name);
        let full = match &prefix {
            Some(p) => format!("{p}\\{name}"),
            None => name.trim_start_matches('\\').to_string(),
        };
        let alias = match &item.alias {
            Some(a) => bytes(a.identifier.value),
            None => full.rsplit('\\').next().unwrap_or(&full).to_string(),
        };
        scope.uses.insert(alias.to_ascii_lowercase(), full);
    };
    match items {
        UseItems::Sequence(s) => s.items.iter().for_each(|i| add(None, i)),
        UseItems::TypedSequence(s) => s.items.iter().for_each(|i| add(None, i)),
        UseItems::TypedList(l) => {
            let ns = name_of(&l.namespace).trim_start_matches('\\').to_string();
            l.items.iter().for_each(|i| add(Some(ns.clone()), i));
        }
        UseItems::MixedList(l) => {
            let ns = name_of(&l.namespace).trim_start_matches('\\').to_string();
            l.items.iter().for_each(|i| add(Some(ns.clone()), &i.item));
        }
    }
}

fn modifier_name(m: &Modifier<'_>) -> String {
    match m {
        Modifier::Static(_) => "static",
        Modifier::Final(_) => "final",
        Modifier::Abstract(_) => "abstract",
        Modifier::Readonly(_) => "readonly",
        Modifier::Public(_) | Modifier::PublicSet(_) => "public",
        Modifier::Protected(_) | Modifier::ProtectedSet(_) => "protected",
        Modifier::Private(_) | Modifier::PrivateSet(_) => "private",
    }
    .to_string()
}

fn bytes(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn name_of(i: &Identifier<'_>) -> String {
    match i {
        Identifier::Local(l) => bytes(l.value),
        Identifier::Qualified(q) => bytes(q.value),
        Identifier::FullyQualified(f) => bytes(f.value),
    }
}

fn string_value(s: &LiteralString<'_>) -> String {
    match s.value {
        Some(v) => bytes(v),
        // No unescaped value: the raw text without its quotes.
        None => {
            let raw = bytes(s.raw);
            raw.get(1..raw.len().saturating_sub(1))
                .unwrap_or_default()
                .to_string()
        }
    }
}

/// A literal's value as text (strings unquoted, numbers and booleans as written), else `None`.
pub(crate) fn literal_text(e: &Expression<'_>) -> Option<String> {
    match e {
        Expression::Literal(Literal::String(s)) => Some(string_value(s)),
        Expression::Literal(Literal::Integer(i)) => Some(bytes(i.raw)),
        Expression::Literal(Literal::Float(f)) => Some(bytes(f.raw)),
        Expression::Literal(Literal::True(_)) => Some("true".into()),
        Expression::Literal(Literal::False(_)) => Some("false".into()),
        Expression::UnaryPrefix(u) if matches!(u.operator, UnaryPrefixOperator::Negation(_)) => {
            literal_text(u.operand).map(|v| format!("-{v}"))
        }
        _ => None,
    }
}

fn array_elements<'a, 'arena>(e: &'a Expression<'arena>) -> Option<&'a [ArrayElement<'arena>]> {
    match e {
        Expression::Array(a) => Some(a.elements.as_slice()),
        Expression::LegacyArray(a) => Some(a.elements.as_slice()),
        _ => None,
    }
}

/// `array(0 => 'Draft', 1 => 'Validated')` → code → label.
fn key_values(e: &Expression<'_>) -> BTreeMap<String, String> {
    array_elements(e)
        .unwrap_or_default()
        .iter()
        .filter_map(|el| match el {
            ArrayElement::KeyValue(kv) => Some((literal_text(kv.key)?, literal_text(kv.value)?)),
            _ => None,
        })
        .collect()
}

/// A doc block's description: the text before the first `@` tag, comment markers removed.
pub fn clean_doc(raw: &str) -> String {
    let body = raw.trim_start_matches("/**").trim_end_matches("*/");
    body.lines()
        .map(|l| l.trim().trim_start_matches('*').trim())
        .take_while(|l| !l.starts_with('@'))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"<?php
namespace Dolibarr\Billing;

use Dolibarr\Core\CommonObject as Base;

define('MY_TABLE', 'mytable');

require_once DOL_DOCUMENT_ROOT.'/core/class/commonobject.class.php';
include __DIR__.'/lib/helpers.php';

/**
 * An invoice.
 * Second line.
 * @property int $id
 */
final class Facture extends Base implements \JsonSerializable
{
    use Traits\Lines;

    const STATUS_DRAFT = 0;
    public $table_element = 'facture';
    public $fields = array(
        'rowid' => array('type' => 'integer', 'label' => 'TechnicalID', 'notnull' => 1),
        'fk_statut' => array('type' => 'smallint', 'label' => 'Status', 'arrayofkeyval' => array(0 => 'Draft', 1 => 'Validated')),
    );

    /**
     * Fetch one invoice.
     * @param int $id
     */
    public function fetch(int $id, ?string $ref = null): int
    {
        $sql = "SELECT t.rowid, t.ref FROM ".MAIN_DB_PREFIX.$this->table_element." as t";
        $sql .= " WHERE t.rowid = ".((int) $id);
        if ($ref) {
            $sql .= " AND t.ref = '".$this->db->escape($ref)."'";
        }
        $resql = $this->db->query($sql);
        $this->db->query("DELETE FROM ".$this->db->prefix()."facture_rec WHERE fk_facture = ".$id);
        return 1;
    }

    abstract protected static function nothing();
}

function helper($a) { mysqli_query($link, "UPDATE llx_c_country SET active = 0"); }
"#;

    #[test]
    fn declarations_signatures_docs_and_names() {
        let f = parse("compta/facture.class.php", SRC);
        assert_eq!(f.parse_errors, 0);
        assert_eq!(f.defines["MY_TABLE"], "mytable");
        let c = &f.classes[0];
        assert_eq!(c.qualified, "Dolibarr\\Billing\\Facture");
        assert_eq!(c.extends, ["Dolibarr\\Core\\CommonObject"]);
        assert_eq!(c.implements, ["JsonSerializable"]);
        assert_eq!(c.traits, ["Dolibarr\\Billing\\Traits\\Lines"]);
        assert_eq!(c.modifiers, ["final"]);
        assert_eq!(c.doc.as_deref(), Some("An invoice. Second line."));
        assert_eq!(c.constants["STATUS_DRAFT"], "0");
        assert_eq!(
            c.properties["table_element"].default.as_deref(),
            Some("facture")
        );
        assert_eq!(c.fields.len(), 2);
        assert_eq!(c.fields[1].values["1"], "Validated");
        assert_eq!(c.fields[0].attrs["notnull"], "1");
        let m = &c.methods[0];
        assert_eq!(m.name, "fetch");
        assert_eq!(m.doc.as_deref(), Some("Fetch one invoice."));
        assert_eq!(m.params[0].r#type.as_deref(), Some("int"));
        assert_eq!(m.params[1].default.as_deref(), Some("null"));
        assert_eq!(m.returns.as_deref(), Some("int"));
        assert_eq!(m.visibility.as_deref(), Some("public"));
        let n = &c.methods[1];
        assert!(n.is_static && n.is_abstract);
        assert_eq!(f.functions[0].name, "Dolibarr\\Billing\\helper");
        assert_eq!(f.includes.len(), 2);
        assert!(f.includes[1].relative_to_file);
        assert_eq!(
            f.includes[0].pieces[0],
            Piece::Const("DOL_DOCUMENT_ROOT".into())
        );
    }

    #[test]
    fn sql_is_followed_through_variables_and_helpers() {
        let f = parse("x.php", SRC);
        let sql = &f.classes[0].methods[0].sql;
        assert_eq!(sql.len(), 2, "{sql:#?}");
        assert_eq!(sql[0].call, "->query");
        assert!(sql[0].alternatives[0].contains(&Piece::Prop("table_element".into())));
        assert!(sql[0].alternatives[0].contains(&Piece::Const("MAIN_DB_PREFIX".into())));
        assert!(
            matches!(&sql[0].alternatives[0][0], Piece::Text(t) if t.starts_with("SELECT t.rowid"))
        );
        assert!(
            sql[1].alternatives[0].contains(&Piece::Text("facture_rec WHERE fk_facture = ".into()))
        );
        assert!(f.script_sql.is_empty());
        let conf = parse(
            "filefunc.inc.php",
            "<?php\nif (empty($p)) { $p = 'llx_'; }\ndefine('MAIN_DB_PREFIX', $p);\n$q = 'a'; $q = $x; define('OTHER', $q);",
        );
        assert_eq!(
            conf.defines.get("MAIN_DB_PREFIX").map(String::as_str),
            Some("llx_")
        );
        assert!(!conf.defines.contains_key("OTHER"));
        let page = parse(
            "card.php",
            "<?php\nrequire 'main.inc.php';\n$sql = 'SELECT 1 FROM '.MAIN_DB_PREFIX.'societe';\n$db->query($sql);\nfunction f() {}\n",
        );
        assert_eq!(page.script_sql.len(), 1);
        let branches = parse(
            "b.php",
            "<?php function f($id, $all) {\n$sql = 'SELECT a FROM t';\nif ($id) { $sql .= ' WHERE id = 1'; } else { $sql .= ' WHERE b = 2'; }\nif ($all) $sql .= ' AND c = 3';\n$sql .= $all ? ' LIMIT 1' : '';\n$db->query($sql);\n}",
        );
        let alts: Vec<String> = branches.functions[0].sql[0]
            .alternatives
            .iter()
            .map(|a| {
                a.iter()
                    .map(|p| match p {
                        Piece::Text(t) => t.as_str(),
                        _ => "?",
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            alts,
            [
                "SELECT a FROM t WHERE id = 1 AND c = 3 LIMIT 1",
                "SELECT a FROM t WHERE id = 1 AND c = 3",
                "SELECT a FROM t WHERE b = 2 AND c = 3 LIMIT 1",
                "SELECT a FROM t WHERE b = 2 AND c = 3",
            ]
        );
        assert_eq!(page.script_sql[0].line, 4);
        let h = &f.functions[0].sql;
        assert_eq!(h[0].call, "mysqli_query");
        assert_eq!(
            h[0].alternatives[0],
            [Piece::Text("UPDATE llx_c_country SET active = 0".into())]
        );
    }
}
