//! The table model and the statements it applies.

use crate::types::{
    ChangeKind, ColumnDef, KeyDef, ReplayError, ServerDefaults, SessionContext, TableChange,
    TableDef, TableId,
};
use ekos_mysqlpsm::Flavor;
use ekos_mysqlpsm::lex::{Kind, Tok, mask_comments, tokens};
use serde::{Deserialize, Serialize};

/// A database: its defaults and its tables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseDef {
    pub name: String,
    pub charset: String,
    pub collation: String,
    pub tables: Vec<TableDef>,
}

/// The whole model as data: what [`TableModel::snapshot`] gives and [`TableModel::restore`] takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSnapshot {
    pub defaults: ServerDefaults,
    pub flavor: String,
    pub databases: Vec<DatabaseDef>,
    /// Tables whose shape a statement made unknown.
    pub unknown: Vec<TableId>,
}

/// Databases → tables → ordered columns and keys, changed one DDL statement at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableModel {
    defaults: ServerDefaults,
    flavor: Flavor,
    databases: Vec<DatabaseDef>,
    unknown: Vec<TableId>,
}

impl TableModel {
    /// An empty model of a server with these defaults.
    pub fn new(defaults: ServerDefaults) -> Self {
        let flavor = if defaults.mariadb {
            Flavor::MariaDb
        } else {
            Flavor::MySql
        };
        Self {
            defaults,
            flavor,
            databases: vec![],
            unknown: vec![],
        }
    }

    pub fn defaults(&self) -> &ServerDefaults {
        &self.defaults
    }

    /// The table, if the model holds it.
    pub fn table(&self, id: &TableId) -> Option<&TableDef> {
        let db = self.database(&id.database)?;
        db.tables
            .iter()
            .find(|t| self.defaults.same_name(&t.id.table, &id.table))
    }

    /// Every table, database by database.
    pub fn tables(&self) -> impl Iterator<Item = &TableDef> {
        self.databases.iter().flat_map(|d| d.tables.iter())
    }

    /// Whether a statement made this table's shape unknown.
    pub fn is_unknown(&self, id: &TableId) -> bool {
        self.unknown.iter().any(|u| self.same_id(u, id))
    }

    /// The model as data, to store beside a position and resume from.
    pub fn snapshot(&self) -> ModelSnapshot {
        ModelSnapshot {
            defaults: self.defaults.clone(),
            flavor: format!("{:?}", self.flavor),
            databases: self.databases.clone(),
            unknown: self.unknown.clone(),
        }
    }

    pub fn restore(snapshot: ModelSnapshot) -> Self {
        let mut m = Self::new(snapshot.defaults);
        m.databases = snapshot.databases;
        m.unknown = snapshot.unknown;
        m
    }

    /// Put a table in the model as given (from `SHOW CREATE TABLE`'s parse, or a catalog read),
    /// replacing any table of that name; the database is created with the server defaults when
    /// the model does not hold it. Clears an unknown mark.
    pub fn put(&mut self, table: TableDef) {
        let id = table.id.clone();
        self.unknown
            .retain(|u| !(u.database == id.database && u.table == id.table));
        let db = self.ensure_database(&id.database);
        let defaults = self.defaults.clone();
        let tables = &mut self.databases[db].tables;
        match tables
            .iter()
            .position(|t| defaults.same_name(&t.id.table, &id.table))
        {
            Some(i) => tables[i] = table,
            None => tables.push(table),
        }
    }

    fn same_id(&self, a: &TableId, b: &TableId) -> bool {
        self.defaults.same_name(&a.database, &b.database)
            && self.defaults.same_name(&a.table, &b.table)
    }

    fn database(&self, name: &str) -> Option<&DatabaseDef> {
        self.databases
            .iter()
            .find(|d| self.defaults.same_name(&d.name, name))
    }

    fn database_index(&self, name: &str) -> Option<usize> {
        self.databases
            .iter()
            .position(|d| self.defaults.same_name(&d.name, name))
    }

    fn ensure_database(&mut self, name: &str) -> usize {
        if let Some(i) = self.database_index(name) {
            return i;
        }
        self.databases.push(DatabaseDef {
            name: name.to_string(),
            charset: self.defaults.charset.clone(),
            collation: self.defaults.collation.clone(),
            tables: vec![],
        });
        self.databases.len() - 1
    }

    fn mark_unknown(&mut self, ids: &[TableId]) {
        for id in ids {
            if !self.is_unknown(id) {
                self.unknown.push(id.clone());
            }
        }
    }

    /// Apply one statement. Statements that do not change table shape (views, routines, grants,
    /// data) return no change. Deterministic; no I/O.
    pub fn apply(
        &mut self,
        sql: &str,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        let text = mask_comments(
            &ekos_mysqlpsm::script::same_length(sql, self.flavor),
            self.flavor,
        );
        let toks = tokens(&text, self.flavor);
        let mut c = Cur {
            src: &text,
            toks: &toks,
            i: 0,
        };
        let result = self.statement(&mut c, ctx);
        if let Err(ReplayError::Unparsed { tables, .. }) = &result {
            let tables = tables.clone();
            self.mark_unknown(&tables);
        }
        result
    }

    /// Apply a whole script in order, following `USE db`. Each statement's line and result.
    pub fn apply_script(
        &mut self,
        src: &str,
        ctx: &mut SessionContext,
    ) -> Vec<(usize, Result<Vec<TableChange>, ReplayError>)> {
        let script = ekos_mysqlpsm::script::read(src, self.flavor);
        let text = ekos_mysqlpsm::script::same_length(src, self.flavor);
        let mut out = vec![];
        for u in script.units {
            let stmt = &text[u.code..u.end];
            let line = text[..u.code].matches('\n').count() + 1;
            let toks = tokens(stmt, self.flavor);
            if toks.first().is_some_and(|t| t.is(stmt, "USE"))
                && let Some(t) = toks.get(1)
            {
                ctx.database = Some(t.name(stmt));
                continue;
            }
            if ekos_mysqlpsm::defines_routine(stmt, self.flavor) {
                continue;
            }
            out.push((line, self.apply(stmt, ctx)));
        }
        out
    }

    fn statement(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        match c.word_upper(0).as_str() {
            "CREATE" => self.create(c, ctx),
            "ALTER" => {
                c.i = 1;
                while c.at("ONLINE") || c.at("OFFLINE") || c.at("IGNORE") {
                    c.i += 1;
                }
                if c.at("DATABASE") || c.at("SCHEMA") {
                    Ok(self.alter_database(c, ctx))
                } else if c.at("TABLE") {
                    self.alter_table(c, ctx)
                } else {
                    Ok(vec![])
                }
            }
            "DROP" => self.drop(c, ctx),
            "RENAME" if c.at_n(1, "TABLE") || c.at_n(1, "TABLES") => {
                c.i = 2;
                self.rename_tables(c, ctx)
            }
            _ => Ok(vec![]),
        }
    }

    /// `CREATE [OR REPLACE] {DATABASE|TABLE|[UNIQUE] INDEX}`; a temporary table, a view, a routine
    /// and the rest change no table's shape.
    fn create(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i = 1;
        if c.at("OR") && c.at_n(1, "REPLACE") {
            c.i += 2;
        }
        if c.at("DATABASE") || c.at("SCHEMA") {
            return Ok(self.create_database(c));
        }
        if c.at("TABLE") {
            return self.create_table(c, ctx);
        }
        let unique = c.at("UNIQUE");
        if (unique || c.at("FULLTEXT") || c.at("SPATIAL")) && c.at_n(1, "INDEX") {
            c.i += 1;
        }
        if c.at("INDEX") {
            return self.create_index(c, ctx, unique);
        }
        Ok(vec![])
    }

    /// `DROP {DATABASE|TABLE[S]|INDEX}`; a temporary table changes nothing.
    fn drop(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i = 1;
        if c.at("DATABASE") || c.at("SCHEMA") {
            Ok(self.drop_database(c))
        } else if c.at("TABLE") || c.at("TABLES") {
            Ok(self.drop_tables(c, ctx))
        } else if c.at("INDEX") {
            self.drop_index(c, ctx)
        } else {
            Ok(vec![])
        }
    }

    fn create_database(&mut self, c: &mut Cur<'_>) -> Vec<TableChange> {
        c.i += 1;
        c.skip_if_not_exists();
        let Some(name) = c.name() else {
            return vec![];
        };
        if self.database_index(&name).is_some() {
            return vec![];
        }
        let (charset, collation) = c.charset_options(c.i, c.toks.len());
        let (charset, collation) = self.resolve_charset(
            charset,
            collation,
            (&self.defaults.charset, &self.defaults.collation),
        );
        self.databases.push(DatabaseDef {
            name,
            charset,
            collation,
            tables: vec![],
        });
        vec![]
    }

    fn alter_database(&mut self, c: &mut Cur<'_>, ctx: &SessionContext) -> Vec<TableChange> {
        c.i += 1;
        let name = if c.at_option_word() {
            ctx.database.clone()
        } else {
            c.name()
        };
        let Some(name) = name else {
            return vec![];
        };
        let (charset, collation) = c.charset_options(c.i, c.toks.len());
        let i = self.ensure_database(&name);
        let current = (
            self.databases[i].charset.clone(),
            self.databases[i].collation.clone(),
        );
        if charset.is_some() || collation.is_some() {
            let (cs, co) = self.resolve_charset(charset, collation, (&current.0, &current.1));
            self.databases[i].charset = cs;
            self.databases[i].collation = co;
        }
        vec![]
    }

    fn drop_database(&mut self, c: &mut Cur<'_>) -> Vec<TableChange> {
        c.i += 1;
        if c.at("IF") {
            c.i += 2;
        }
        let Some(name) = c.name() else {
            return vec![];
        };
        let Some(i) = self.database_index(&name) else {
            return vec![];
        };
        let db = self.databases.remove(i);
        db.tables
            .into_iter()
            .map(|t| TableChange {
                kind: ChangeKind::Dropped,
                id: t.id.clone(),
                before: Some(t),
                after: None,
            })
            .collect()
    }

    /// `(charset, collation)` resolved MySQL's way: a collation names its character set; a
    /// character set alone takes its default collation; neither inherits `parent`.
    fn resolve_charset(
        &self,
        charset: Option<String>,
        collation: Option<String>,
        parent: (&str, &str),
    ) -> (String, String) {
        match (
            charset.map(|c| normal_charset(&c)),
            collation.map(|c| normal_collation(&c)),
        ) {
            (Some(cs), Some(co)) => (cs, co),
            (Some(cs), None) => {
                let co = self.defaults.collation_of(&cs);
                (cs, co)
            }
            (None, Some(co)) => (charset_of_collation(&co), co),
            (None, None) => (parent.0.to_string(), parent.1.to_string()),
        }
    }

    fn table_id(&self, c: &mut Cur<'_>, ctx: &SessionContext) -> Result<TableId, ReplayError> {
        let start = c.i;
        let (db, table) = c.qualified().ok_or_else(|| ReplayError::Unparsed {
            reason: format!("no table name at `{}`", c.text_from(start)),
            tables: vec![],
        })?;
        let database =
            db.or_else(|| ctx.database.clone())
                .ok_or_else(|| ReplayError::Unparsed {
                    reason: format!("`{table}` without a database and no default database"),
                    tables: vec![],
                })?;
        Ok(TableId::new(database, table))
    }

    fn create_table(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i += 1;
        let if_not_exists = c.skip_if_not_exists();
        let id = self.table_id(c, ctx)?;
        if if_not_exists && self.table(&id).is_some() {
            return Ok(vec![]);
        }
        let db = self.ensure_database(&id.database);
        let (db_charset, db_collation) = (
            self.databases[db].charset.clone(),
            self.databases[db].collation.clone(),
        );
        // `CREATE TABLE t LIKE s` / `(LIKE s)`.
        if c.at("LIKE") || (c.at_punct(b'(') && c.at_n(1, "LIKE")) {
            c.i += if c.at("LIKE") { 1 } else { 2 };
            return self.create_like(c, ctx, id);
        }
        let mut items: Vec<(usize, usize)> = vec![];
        if c.at_punct(b'(') {
            let close = c.closing(c.i);
            items = c.items(c.i + 1, close);
            c.i = close + 1;
        }
        let opts_start = c.i;
        let Some(opts_end) = c.options_end(opts_start) else {
            // `CREATE TABLE t [(…)] [AS] SELECT …`: the shape comes from the query.
            return Err(ReplayError::NeedsCatalog { id });
        };
        let (charset, collation) = c.charset_options(opts_start, opts_end);
        let (charset, collation) =
            self.resolve_charset(charset, collation, (&db_charset, &db_collation));
        let engine = c.option_value(opts_start, opts_end, "ENGINE");
        let mut table = TableDef {
            id: id.clone(),
            columns: vec![],
            primary_key: vec![],
            keys: vec![],
            charset,
            collation,
            engine,
        };
        for (a, b) in items {
            self.table_item(c, &mut table, a, b)
                .map_err(|reason| ReplayError::Unparsed {
                    reason,
                    tables: vec![id.clone()],
                })?;
        }
        let before = self.table(&id).cloned();
        self.put(table.clone());
        Ok(vec![TableChange {
            kind: ChangeKind::Created,
            id,
            before,
            after: Some(table),
        }])
    }

    /// `CREATE TABLE t LIKE s`: `s`'s shape under the new name.
    fn create_like(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
        id: TableId,
    ) -> Result<Vec<TableChange>, ReplayError> {
        let source = self.table_id(c, ctx)?;
        let Some(src) = self.table(&source).cloned() else {
            return Err(ReplayError::UnknownTable { id: source });
        };
        let after = TableDef {
            id: id.clone(),
            ..src
        };
        let before = self.table(&id).cloned();
        self.put(after.clone());
        Ok(vec![TableChange {
            kind: ChangeKind::Created,
            id,
            before,
            after: Some(after),
        }])
    }

    /// One item of a `CREATE TABLE` list or an `ADD`: a column or a key.
    fn table_item(
        &self,
        c: &Cur<'_>,
        table: &mut TableDef,
        a: usize,
        b: usize,
    ) -> Result<(), String> {
        if a >= b {
            return Ok(());
        }
        if c.is_key_start(a) {
            key_item(c, table, a, b);
            return Ok(());
        }
        let (col, inline) = self.column(c, a, b, &table.charset, &table.collation)?;
        apply_inline_keys(table, &col.name, inline);
        if table.column(&col.name).is_some() {
            return Err(format!("duplicate column `{}`", col.name));
        }
        table.columns.push(col);
        normalize_keys(table);
        Ok(())
    }

    /// A column definition, tokens `[a, b)`: the column and any inline key it declares.
    fn column(
        &self,
        c: &Cur<'_>,
        a: usize,
        b: usize,
        table_charset: &str,
        table_collation: &str,
    ) -> Result<(ColumnDef, InlineKey), String> {
        let name = c.toks[a].name(c.src);
        let (ty, j) = type_words(c, a + 1, b);
        if ty.is_empty() {
            return Err(format!("column `{name}` without a type"));
        }
        let (args, values, mut j) = type_args(c, j, b);
        let mut col = ColumnDef {
            name,
            nullable: true,
            values,
            ..Default::default()
        };
        // `NATIONAL VARCHAR`, `NCHAR`: `utf8mb3`, whatever the table says.
        let national = ty.starts_with("national") || ty.starts_with("nchar") || ty == "nvarchar";
        let mut attrs = Attrs {
            charset: national.then(|| "utf8mb3".to_string()),
            ..Default::default()
        };
        while j < b {
            j = sign_attribute(c, j, &mut col)
                .or_else(|| charset_attribute(c, j, b, &mut attrs))
                .or_else(|| value_attribute(c, j, b, &mut col))
                .or_else(|| key_attribute(c, j, b, &mut col, &mut attrs))
                .unwrap_or_else(|| other_attribute(c, j, b, &mut col));
        }
        let num = |k: usize| args.get(k).and_then(|a| a.parse::<u64>().ok());
        self.resolve_type(&mut col, &ty, &args, num(0), num(1))?;
        self.column_charset(&mut col, &ty, &mut attrs, (table_charset, table_collation));
        if matches!(attrs.inline, InlineKey::Primary) {
            col.nullable = false;
        }
        if ty == "serial" {
            attrs.inline = InlineKey::Unique;
        }
        Ok((col, attrs.inline))
    }

    /// A character column's character set and collation, MySQL's way: `CHARACTER SET binary`
    /// makes the type binary, `BINARY` is the set's `_bin` collation, MariaDB's `JSON` is
    /// `utf8mb4_bin`, anything unstated comes from the table.
    fn column_charset(
        &self,
        col: &mut ColumnDef,
        ty: &str,
        attrs: &mut Attrs,
        table: (&str, &str),
    ) {
        if col.is_character()
            && attrs
                .charset
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case("binary"))
        {
            col.data_type = binary_type(&col.data_type).to_string();
        }
        if self.defaults.mariadb && ty == "json" {
            // MariaDB: `JSON` is `LONGTEXT` in `utf8mb4_bin` (with a `json_valid` check).
            attrs.charset = Some("utf8mb4".into());
            attrs.collation.get_or_insert_with(|| "utf8mb4_bin".into());
        }
        if !col.is_character() {
            return;
        }
        let (cs, co) = match (attrs.charset.clone(), attrs.collation.clone(), attrs.binary) {
            (cs, None, true) => {
                let cs = cs.map_or_else(|| table.0.to_string(), |c| normal_charset(&c));
                let co = if cs == "binary" {
                    cs.clone()
                } else {
                    format!("{cs}_bin")
                };
                (cs, co)
            }
            (cs, co, _) => self.resolve_charset(cs, co, table),
        };
        col.charset = Some(cs);
        col.collation = Some(co);
    }

    /// The base type, its lengths and precision, MySQL's aliases and defaults applied.
    fn resolve_type(
        &self,
        col: &mut ColumnDef,
        ty: &str,
        args: &[String],
        first: Option<u64>,
        second: Option<u64>,
    ) -> Result<(), String> {
        let base = match ty {
            "integer" | "int4" => "int",
            "int1" => "tinyint",
            "int2" => "smallint",
            "int3" | "middleint" => "mediumint",
            "int8" => "bigint",
            "bool" | "boolean" => {
                col.length = Some(1);
                "tinyint"
            }
            "numeric" | "dec" | "fixed" => "decimal",
            "real" | "double precision" | "float8" => "double",
            "float4" => "float",
            "character" | "national char" | "national character" | "nchar" => "char",
            "character varying"
            | "char varying"
            | "national varchar"
            | "nvarchar"
            | "national char varying"
            | "national character varying"
            | "nchar varying" => "varchar",
            "long varchar" | "long" => "mediumtext",
            "long varbinary" => "mediumblob",
            "serial" => {
                col.unsigned = true;
                col.nullable = false;
                col.auto_increment = true;
                "bigint"
            }
            "json" if self.defaults.mariadb => "longtext",
            other => other,
        };
        col.data_type = base.to_string();
        if matches!(
            base,
            "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "year"
        ) {
            col.display_width = first;
        }
        match base {
            "tinyint" if first == Some(1) => col.length = Some(1),
            "float" if first.is_some_and(|p| p > 24) && args.len() == 1 => {
                col.data_type = "double".into()
            }
            "decimal" => {
                col.precision = Some(first.unwrap_or(10) as u32);
                col.scale = Some(second.unwrap_or(0) as u32);
            }
            "char" | "binary" | "bit" => col.length = Some(first.unwrap_or(1)),
            "varchar" | "varbinary" => {
                col.length = Some(first.ok_or_else(|| format!("`{}` without a length", col.name))?)
            }
            "time" | "datetime" | "timestamp" => col.fsp = Some(first.unwrap_or(0) as u32),
            "text" | "blob" if first.is_some() => {
                // `TEXT(n)`: the smallest type that holds n characters (bytes for BLOB).
                let n = first.unwrap_or(0);
                let bytes = if base == "text" { n * 4 } else { n };
                let family = if base == "text" { "text" } else { "blob" };
                col.data_type = if bytes < 256 {
                    format!("tiny{family}")
                } else if bytes < 65_536 {
                    family.to_string()
                } else if bytes < 16_777_216 {
                    format!("medium{family}")
                } else {
                    format!("long{family}")
                };
            }
            _ => {}
        }
        Ok(())
    }

    fn create_index(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
        unique: bool,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i += 1;
        c.skip_if_not_exists();
        let name = c.name();
        while !c.at("ON") && c.i < c.toks.len() {
            c.i += 1;
        }
        c.i += 1;
        let id = self.table_id(c, ctx)?;
        let Some(mut t) = self.table(&id).cloned() else {
            return Err(ReplayError::UnknownTable { id });
        };
        let before = t.clone();
        if c.at_punct(b'(') {
            let close = c.closing(c.i);
            let columns = c.key_columns(c.i, close);
            let name = name.unwrap_or_else(|| key_name(&t, &columns));
            t.keys.retain(|k| !k.name.eq_ignore_ascii_case(&name));
            t.keys.push(KeyDef {
                name,
                columns,
                unique,
            });
        }
        Ok(self.replace(before, t))
    }

    fn drop_index(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i += 1;
        if c.at("IF") {
            c.i += 2;
        }
        let Some(name) = c.name() else {
            return Ok(vec![]);
        };
        if !c.at("ON") {
            // PostgreSQL-style `DROP INDEX i` names no table: not a MySQL statement.
            return Ok(vec![]);
        }
        c.i += 1;
        let id = self.table_id(c, ctx)?;
        let Some(mut t) = self.table(&id).cloned() else {
            return Err(ReplayError::UnknownTable { id });
        };
        let before = t.clone();
        if name.eq_ignore_ascii_case("PRIMARY") {
            t.primary_key.clear();
        }
        t.keys.retain(|k| !k.name.eq_ignore_ascii_case(&name));
        Ok(self.replace(before, t))
    }

    fn drop_tables(&mut self, c: &mut Cur<'_>, ctx: &SessionContext) -> Vec<TableChange> {
        c.i += 1;
        if c.at("IF") {
            c.i += 2;
        }
        let mut out = vec![];
        while let Ok(id) = self.table_id(c, ctx) {
            if let Some(db) = self.database_index(&id.database) {
                let defaults = self.defaults.clone();
                if let Some(pos) = self.databases[db]
                    .tables
                    .iter()
                    .position(|t| defaults.same_name(&t.id.table, &id.table))
                {
                    let t = self.databases[db].tables.remove(pos);
                    out.push(TableChange {
                        kind: ChangeKind::Dropped,
                        id: t.id.clone(),
                        before: Some(t),
                        after: None,
                    });
                }
            }
            self.unknown
                .retain(|u| !(u.database == id.database && u.table == id.table));
            if c.at_punct(b',') {
                c.i += 1;
            } else {
                break;
            }
        }
        out
    }

    fn rename_tables(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        let mut out = vec![];
        loop {
            let from = self.table_id(c, ctx)?;
            if !c.at("TO") {
                return Err(ReplayError::Unparsed {
                    reason: "RENAME TABLE without TO".into(),
                    tables: vec![from],
                });
            }
            c.i += 1;
            let to = self.table_id(c, ctx)?;
            out.push(self.rename(&from, &to)?);
            if c.at_punct(b',') {
                c.i += 1;
            } else {
                break;
            }
        }
        Ok(out)
    }

    fn rename(&mut self, from: &TableId, to: &TableId) -> Result<TableChange, ReplayError> {
        let Some(t) = self.table(from).cloned() else {
            return Err(ReplayError::UnknownTable { id: from.clone() });
        };
        let db = self
            .database_index(&from.database)
            .expect("the table's database");
        let defaults = self.defaults.clone();
        self.databases[db]
            .tables
            .retain(|x| !defaults.same_name(&x.id.table, &from.table));
        let after = TableDef {
            id: to.clone(),
            ..t.clone()
        };
        self.put(after.clone());
        Ok(TableChange {
            kind: ChangeKind::Renamed,
            id: to.clone(),
            before: Some(t),
            after: Some(after),
        })
    }

    /// Store `after` and report the change from `before`; no change when they are equal.
    fn replace(&mut self, before: TableDef, after: TableDef) -> Vec<TableChange> {
        if before == after {
            return vec![];
        }
        self.put(after.clone());
        vec![TableChange {
            kind: ChangeKind::Altered,
            id: after.id.clone(),
            before: Some(before),
            after: Some(after),
        }]
    }

    fn alter_table(
        &mut self,
        c: &mut Cur<'_>,
        ctx: &SessionContext,
    ) -> Result<Vec<TableChange>, ReplayError> {
        c.i += 1;
        let id = self.table_id(c, ctx)?;
        let Some(mut t) = self.table(&id).cloned() else {
            return Err(ReplayError::UnknownTable { id });
        };
        let before = t.clone();
        let unparsed = |reason: String| ReplayError::Unparsed {
            reason,
            tables: vec![id.clone()],
        };
        let mut renamed_to = None;
        for (a, b) in c.items(c.i, c.toks.len()) {
            if a >= b {
                continue;
            }
            match self.alter_action(c, &mut t, a, b, ctx) {
                Ok(Some(to)) => renamed_to = Some(to),
                Ok(None) => {}
                Err(reason) => return Err(unparsed(reason)),
            }
        }
        normalize_keys(&mut t);
        let mut out = self.replace(before, t);
        if let Some(to) = renamed_to {
            out.push(self.rename(&id, &to)?);
        }
        Ok(out)
    }

    /// One `ALTER TABLE` action, tokens `[a, b)`. Returns the new name of a `RENAME TO`.
    fn alter_action(
        &self,
        c: &Cur<'_>,
        t: &mut TableDef,
        a: usize,
        b: usize,
        ctx: &SessionContext,
    ) -> Result<Option<TableId>, String> {
        let verb = c.toks[a].text(c.src).to_ascii_uppercase();
        match verb.as_str() {
            "ADD" => self.alter_add(c, t, a, b).map(|()| None),
            "DROP" => alter_drop(c, t, a, b).map(|()| None),
            "MODIFY" | "CHANGE" => self.alter_restate(c, t, a, b, &verb).map(|()| None),
            "RENAME" => alter_rename(c, t, a, b, ctx),
            "ALTER" => alter_column_default(c, t, a, b).map(|()| None),
            "CONVERT" => {
                self.convert(c, t, a, b);
                Ok(None)
            }
            "DEFAULT" | "CHARACTER" | "CHARSET" | "COLLATE" => {
                let (cs, co) = c.charset_options(a, b);
                let (cs, co) = self.resolve_charset(cs, co, (&t.charset, &t.collation));
                t.charset = cs;
                t.collation = co;
                Ok(None)
            }
            "ENGINE" | "TYPE" => {
                t.engine = c.option_value(a, b, &verb);
                Ok(None)
            }
            v if NO_SHAPE_ACTIONS.contains(&v) => Ok(None),
            other => Err(format!("ALTER TABLE action `{other}`")),
        }
    }

    /// `ADD [COLUMN] [IF NOT EXISTS] def [FIRST|AFTER c]`, `ADD (def, …)`, `ADD <key>`.
    fn alter_add(&self, c: &Cur<'_>, t: &mut TableDef, a: usize, b: usize) -> Result<(), String> {
        let mut j = a + 1;
        if at(c, j, b, "COLUMN") {
            j += 1;
        }
        if at(c, j, b, "IF") && j + 2 < b {
            j += 3;
        }
        if c.toks[j].is_punct(c.src, b'(') {
            let close = c.closing(j);
            for (x, y) in c.items(j + 1, close) {
                self.table_item(c, t, x, y)?;
            }
            return Ok(());
        }
        if c.is_key_start(j) {
            key_item(c, t, j, b);
            return Ok(());
        }
        let (end, pos) = position(c, j, b);
        let (col, inline) = self.column(c, j, end, &t.charset, &t.collation)?;
        if t.column(&col.name).is_some() {
            // `ADD COLUMN IF NOT EXISTS` on an existing column: no change.
            return Ok(());
        }
        let name = col.name.clone();
        insert_at(t, col, pos);
        apply_inline_keys(t, &name, inline);
        Ok(())
    }

    /// `MODIFY [COLUMN] def` / `CHANGE [COLUMN] old def`, `[FIRST|AFTER c]`: the whole column
    /// restated, in place unless moved.
    fn alter_restate(
        &self,
        c: &Cur<'_>,
        t: &mut TableDef,
        a: usize,
        b: usize,
        verb: &str,
    ) -> Result<(), String> {
        let mut j = a + 1;
        if at(c, j, b, "COLUMN") {
            j += 1;
        }
        if at(c, j, b, "IF") {
            j += 2;
        }
        let old = c.toks[j].name(c.src);
        if verb == "CHANGE" {
            j += 1;
        }
        let (end, pos) = position(c, j, b);
        let (mut col, inline) = self.column(c, j, end, &t.charset, &t.collation)?;
        let Some(at_pos) = t
            .columns
            .iter()
            .position(|x| x.name.eq_ignore_ascii_case(&old))
        else {
            return Err(format!("{verb} of unknown column `{old}`"));
        };
        // A primary-key column stays NOT NULL whatever the restatement says.
        if t.primary_key.iter().any(|k| k.eq_ignore_ascii_case(&old)) {
            col.nullable = false;
        }
        let new_name = col.name.clone();
        t.columns.remove(at_pos);
        match pos {
            Some(p) => insert_at(t, col, Some(p)),
            None => t.columns.insert(at_pos, col),
        }
        rename_in_keys(t, &old, &new_name);
        apply_inline_keys(t, &new_name, inline);
        Ok(())
    }

    /// `CONVERT TO CHARACTER SET x [COLLATE y]`: every character column and the table's default;
    /// a text column may move to a larger type to keep its length in characters.
    fn convert(&self, c: &Cur<'_>, t: &mut TableDef, a: usize, b: usize) {
        let (cs, co) = c.charset_options(a, b);
        let (cs, co) = self.resolve_charset(cs, co, (&t.charset, &t.collation));
        let old_width = charset_width(&t.charset);
        for col in &mut t.columns {
            if !col.is_character() {
                continue;
            }
            let from = col.charset.as_deref().map_or(old_width, charset_width);
            promote_text(col, from, charset_width(&cs));
            col.charset = Some(cs.clone());
            col.collation = Some(co.clone());
        }
        t.charset = cs;
        t.collation = co;
    }
}

/// Options, partitioning and maintenance: `ALTER TABLE` actions that change no shape.
const NO_SHAPE_ACTIONS: &[&str] = &[
    "ALGORITHM",
    "LOCK",
    "FORCE",
    "AUTO_INCREMENT",
    "COMMENT",
    "ROW_FORMAT",
    "KEY_BLOCK_SIZE",
    "STATS_PERSISTENT",
    "STATS_AUTO_RECALC",
    "STATS_SAMPLE_PAGES",
    "PACK_KEYS",
    "CHECKSUM",
    "DELAY_KEY_WRITE",
    "MAX_ROWS",
    "MIN_ROWS",
    "AVG_ROW_LENGTH",
    "ORDER",
    "DISABLE",
    "ENABLE",
    "DISCARD",
    "IMPORT",
    "PARTITION",
    "REMOVE",
    "COALESCE",
    "REORGANIZE",
    "EXCHANGE",
    "ANALYZE",
    "CHECK",
    "OPTIMIZE",
    "REBUILD",
    "REPAIR",
    "TRUNCATE",
    "UPGRADE",
    "WITH",
    "WITHOUT",
    "SECONDARY_ENGINE",
    "SECONDARY_LOAD",
    "SECONDARY_UNLOAD",
    "ENCRYPTION",
    "COMPRESSION",
    "INSERT_METHOD",
    "UNION",
    "TABLESPACE",
    "STORAGE",
    "PAGE_CHECKSUM",
    "TRANSACTIONAL",
    "ENGINE_ATTRIBUTE",
    "NOWAIT",
    "WAIT",
];

/// `… FIRST` / `… AFTER col` at the end of an action `[from, b)`: where the definition ends and
/// where the column goes.
fn position(c: &Cur<'_>, from: usize, b: usize) -> (usize, Option<Position>) {
    if b >= 1 && c.toks[b - 1].is(c.src, "FIRST") {
        return (b - 1, Some(Position::First));
    }
    if b >= 2 && b - 2 >= from && c.toks[b - 2].is(c.src, "AFTER") {
        return (b - 2, Some(Position::After(c.toks[b - 1].name(c.src))));
    }
    (b, None)
}

/// `DROP [COLUMN] [IF EXISTS] c`, `DROP PRIMARY KEY`, `DROP {INDEX|KEY|CONSTRAINT|CHECK} k`,
/// `DROP FOREIGN KEY fk`.
fn alter_drop(c: &Cur<'_>, t: &mut TableDef, a: usize, b: usize) -> Result<(), String> {
    let mut j = a + 1;
    if at(c, j, b, "COLUMN") {
        j += 1;
    }
    let if_exists = at(c, j, b, "IF");
    if if_exists {
        j += 2;
    }
    match c.word_upper(j).as_str() {
        "PRIMARY" => t.primary_key.clear(),
        "INDEX" | "KEY" | "CONSTRAINT" | "CHECK" => {
            let k = if at(c, j + 1, b, "IF") { j + 3 } else { j + 1 };
            let name = c.toks.get(k).map(|x| x.name(c.src)).unwrap_or_default();
            if name.eq_ignore_ascii_case("PRIMARY") {
                t.primary_key.clear();
            }
            t.keys.retain(|key| !key.name.eq_ignore_ascii_case(&name));
        }
        "FOREIGN" => {}
        _ => {
            let name = c.toks[j].name(c.src);
            if t.column(&name).is_none() {
                return if if_exists {
                    Ok(())
                } else {
                    Err(format!("DROP of unknown column `{name}`"))
                };
            }
            t.columns
                .retain(|col| !col.name.eq_ignore_ascii_case(&name));
            drop_from_keys(t, &name);
        }
    }
    Ok(())
}

/// `RENAME COLUMN a TO b`, `RENAME {INDEX|KEY} a TO b`, `RENAME [TO|AS] t2`: the new table name
/// for the last.
fn alter_rename(
    c: &Cur<'_>,
    t: &mut TableDef,
    a: usize,
    b: usize,
    ctx: &SessionContext,
) -> Result<Option<TableId>, String> {
    let pair = || (c.toks[a + 2].name(c.src), c.toks[a + 4].name(c.src));
    if at(c, a + 1, b, "COLUMN") && at(c, a + 3, b, "TO") {
        let (old, new) = pair();
        let Some(col) = t
            .columns
            .iter_mut()
            .find(|x| x.name.eq_ignore_ascii_case(&old))
        else {
            return Err(format!("RENAME of unknown column `{old}`"));
        };
        col.name = new.clone();
        rename_in_keys(t, &old, &new);
        return Ok(None);
    }
    if (at(c, a + 1, b, "INDEX") || at(c, a + 1, b, "KEY")) && at(c, a + 3, b, "TO") {
        let (old, new) = pair();
        for k in t
            .keys
            .iter_mut()
            .filter(|k| k.name.eq_ignore_ascii_case(&old))
        {
            k.name = new.clone();
        }
        return Ok(None);
    }
    let j = if at(c, a + 1, b, "TO") || at(c, a + 1, b, "AS") {
        a + 2
    } else {
        a + 1
    };
    let mut cur = Cur {
        src: c.src,
        toks: c.toks,
        i: j,
    };
    let (db, table) = cur.qualified().ok_or("RENAME without a name")?;
    let database = db
        .or_else(|| Some(t.id.database.clone()))
        .or_else(|| ctx.database.clone())
        .unwrap_or_default();
    Ok(Some(TableId::new(database, table)))
}

/// `ALTER [COLUMN] c SET DEFAULT x | DROP DEFAULT | SET [IN]VISIBLE`; `ALTER INDEX` / `CHECK`
/// change no shape.
fn alter_column_default(c: &Cur<'_>, t: &mut TableDef, a: usize, b: usize) -> Result<(), String> {
    if at(c, a + 1, b, "INDEX") || at(c, a + 1, b, "CHECK") || at(c, a + 1, b, "CONSTRAINT") {
        return Ok(());
    }
    let j = if at(c, a + 1, b, "COLUMN") {
        a + 2
    } else {
        a + 1
    };
    let name = c.toks[j].name(c.src);
    let Some(col) = t
        .columns
        .iter_mut()
        .find(|x| x.name.eq_ignore_ascii_case(&name))
    else {
        return Err(format!("ALTER of unknown column `{name}`"));
    };
    if at(c, j + 1, b, "SET") && at(c, j + 2, b, "DEFAULT") {
        col.default = Some(c.default_value(j + 3, c.expr_end(j + 3, b)));
    } else if at(c, j + 1, b, "DROP") {
        col.default = None;
    }
    Ok(())
}

/// What a column definition states that is resolved after its type: character set, collation,
/// the `BINARY` attribute, an inline key.
#[derive(Debug, Default)]
struct Attrs {
    charset: Option<String>,
    collation: Option<String>,
    binary: bool,
    inline: InlineKey,
}

/// The type's words at `j`: `INT`, `DOUBLE PRECISION`, `CHARACTER VARYING`, `NATIONAL CHAR`,
/// `LONG VARCHAR`, lower case; and the index after them.
fn type_words(c: &Cur<'_>, mut j: usize, b: usize) -> (String, usize) {
    let mut ty = String::new();
    while j < b && c.toks[j].kind == Kind::Word {
        let w = c.toks[j].text(c.src).to_ascii_lowercase();
        let joins = ty.is_empty()
            || matches!(
                (ty.as_str(), w.as_str()),
                ("double", "precision")
                    | ("character" | "char", "varying")
                    | ("national", "char" | "character" | "varchar")
                    | ("national char" | "national character", "varying")
                    | ("long", "varchar" | "varbinary")
                    | ("nchar", "varying")
            );
        if !joins {
            break;
        }
        if !ty.is_empty() {
            ty.push(' ');
        }
        ty.push_str(&w);
        j += 1;
    }
    (ty, j)
}

/// The type's arguments `(10,2)` / `('a','b')` at `j`: numbers, string values, and the index after.
fn type_args(c: &Cur<'_>, j: usize, b: usize) -> (Vec<String>, Vec<String>, usize) {
    if j >= b || !c.toks[j].is_punct(c.src, b'(') {
        return (vec![], vec![], j);
    }
    let close = c.closing(j);
    let pick = |kind: Kind| -> Vec<String> {
        c.toks[j + 1..close]
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| match kind {
                Kind::Str => t.string_value(c.src),
                _ => t.text(c.src).to_string(),
            })
            .collect()
    };
    (pick(Kind::Number), pick(Kind::Str), close + 1)
}

fn at(c: &Cur<'_>, j: usize, b: usize, w: &str) -> bool {
    j < b && c.toks.get(j).is_some_and(|t| t.is(c.src, w))
}

/// `UNSIGNED`, `ZEROFILL` (which implies it), `SIGNED`.
fn sign_attribute(c: &Cur<'_>, j: usize, col: &mut ColumnDef) -> Option<usize> {
    let t = &c.toks[j];
    if t.is(c.src, "UNSIGNED") {
        col.unsigned = true;
    } else if t.is(c.src, "ZEROFILL") {
        col.zerofill = true;
        col.unsigned = true;
    } else if !t.is(c.src, "SIGNED") {
        return None;
    }
    Some(j + 1)
}

/// `CHARACTER SET x`, `CHARSET x`, `COLLATE x`, `BINARY`, `ASCII`, `UNICODE`.
fn charset_attribute(c: &Cur<'_>, j: usize, b: usize, attrs: &mut Attrs) -> Option<usize> {
    let name_at = |k: usize| c.toks.get(k).map(|t| t.name(c.src));
    let t = &c.toks[j];
    if t.is(c.src, "CHARACTER") && at(c, j + 1, b, "SET") {
        attrs.charset = name_at(j + 2);
        Some(j + 3)
    } else if t.is(c.src, "CHARSET") {
        attrs.charset = name_at(j + 1);
        Some(j + 2)
    } else if t.is(c.src, "COLLATE") {
        attrs.collation = name_at(j + 1);
        Some(j + 2)
    } else if t.is(c.src, "BINARY") {
        attrs.binary = true;
        Some(j + 1)
    } else if t.is(c.src, "ASCII") || t.is(c.src, "UNICODE") {
        attrs.charset = Some(
            if t.is(c.src, "ASCII") {
                "latin1"
            } else {
                "ucs2"
            }
            .into(),
        );
        Some(j + 1)
    } else {
        None
    }
}

/// `NOT NULL`, `NULL`, `DEFAULT x`, `ON UPDATE x`, `AUTO_INCREMENT`.
fn value_attribute(c: &Cur<'_>, j: usize, b: usize, col: &mut ColumnDef) -> Option<usize> {
    let t = &c.toks[j];
    if t.is(c.src, "NOT") && at(c, j + 1, b, "NULL") {
        col.nullable = false;
        Some(j + 2)
    } else if t.is(c.src, "NULL") {
        col.nullable = true;
        Some(j + 1)
    } else if t.is(c.src, "DEFAULT") {
        let e = c.expr_end(j + 1, b);
        col.default = Some(c.default_value(j + 1, e));
        Some(e)
    } else if t.is(c.src, "ON") && at(c, j + 1, b, "UPDATE") {
        Some(c.expr_end(j + 2, b))
    } else if t.is(c.src, "AUTO_INCREMENT") {
        col.auto_increment = true;
        Some(j + 1)
    } else {
        None
    }
}

/// `SERIAL DEFAULT VALUE`, `[PRIMARY] KEY`, `UNIQUE [KEY]`.
fn key_attribute(
    c: &Cur<'_>,
    j: usize,
    b: usize,
    col: &mut ColumnDef,
    attrs: &mut Attrs,
) -> Option<usize> {
    let t = &c.toks[j];
    if t.is(c.src, "SERIAL") && at(c, j + 1, b, "DEFAULT") && at(c, j + 2, b, "VALUE") {
        col.nullable = false;
        col.auto_increment = true;
        attrs.inline = InlineKey::Unique;
        Some(j + 3)
    } else if t.is(c.src, "PRIMARY") || t.is(c.src, "KEY") {
        attrs.inline = InlineKey::Primary;
        Some(if t.is(c.src, "PRIMARY") && at(c, j + 1, b, "KEY") {
            j + 2
        } else {
            j + 1
        })
    } else if t.is(c.src, "UNIQUE") {
        if attrs.inline != InlineKey::Primary {
            attrs.inline = InlineKey::Unique;
        }
        Some(if at(c, j + 1, b, "KEY") { j + 2 } else { j + 1 })
    } else {
        None
    }
}

/// `COMMENT 'x'`, a generated expression, an inline `REFERENCES` / `CHECK` (to the end), or any
/// other word.
fn other_attribute(c: &Cur<'_>, j: usize, b: usize, col: &mut ColumnDef) -> usize {
    let t = &c.toks[j];
    if t.is(c.src, "COMMENT") {
        return j + 2;
    }
    if (t.is(c.src, "GENERATED") && at(c, j + 1, b, "ALWAYS") && at(c, j + 2, b, "AS"))
        || t.is(c.src, "AS")
    {
        let open = if t.is(c.src, "AS") { j + 1 } else { j + 3 };
        if !c.toks.get(open).is_some_and(|t| t.is_punct(c.src, b'(')) {
            return j + 1;
        }
        let close = c.closing(open);
        col.generated = Some(c.text(open + 1, close));
        return close + 1;
    }
    if ["REFERENCES", "CHECK", "CONSTRAINT"]
        .iter()
        .any(|w| t.is(c.src, w))
    {
        return b;
    }
    if t.is_punct(c.src, b'(') {
        return c.closing(j) + 1;
    }
    j + 1
}

/// The binary type a character type becomes under `CHARACTER SET binary`.
fn binary_type(ty: &str) -> &str {
    match ty {
        "char" => "binary",
        "varchar" => "varbinary",
        "tinytext" => "tinyblob",
        "text" => "blob",
        "mediumtext" => "mediumblob",
        "longtext" => "longblob",
        other => other,
    }
}

/// Where `FIRST` / `AFTER c` puts a column.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Position {
    First,
    After(String),
}

fn insert_at(t: &mut TableDef, col: ColumnDef, pos: Option<Position>) {
    match pos {
        Some(Position::First) => t.columns.insert(0, col),
        Some(Position::After(after)) => {
            let i = t
                .columns
                .iter()
                .position(|x| x.name.eq_ignore_ascii_case(&after))
                .map_or(t.columns.len(), |i| i + 1);
            t.columns.insert(i, col);
        }
        None => t.columns.push(col),
    }
}

/// A key an inline column attribute declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InlineKey {
    #[default]
    None,
    Primary,
    Unique,
}

fn apply_inline_keys(t: &mut TableDef, column: &str, inline: InlineKey) {
    match inline {
        InlineKey::Primary => {
            t.primary_key = vec![column.to_string()];
        }
        InlineKey::Unique => {
            let name = key_name(t, &[column.to_string()]);
            t.keys.push(KeyDef {
                name,
                columns: vec![column.to_string()],
                unique: true,
            });
        }
        InlineKey::None => {}
    }
    normalize_keys(t);
}

/// MySQL's name for an unnamed key: its first column, then `_2`, `_3` on a clash.
fn key_name(t: &TableDef, columns: &[String]) -> String {
    let base = columns.first().cloned().unwrap_or_else(|| "key".into());
    let taken = |n: &str| t.keys.iter().any(|k| k.name.eq_ignore_ascii_case(n));
    if !taken(&base) && !base.eq_ignore_ascii_case("PRIMARY") {
        return base;
    }
    (2..)
        .map(|i| format!("{base}_{i}"))
        .find(|n| !taken(n))
        .expect("an unused name")
}

/// A key item of a `CREATE TABLE` list or an `ADD`: primary, unique, plain or foreign.
fn key_item(c: &Cur<'_>, t: &mut TableDef, a: usize, b: usize) {
    let mut j = a;
    let mut name = None;
    if c.toks[j].is(c.src, "CONSTRAINT") {
        j += 1;
        if !c.is_key_word(j) {
            name = Some(c.toks[j].name(c.src));
            j += 1;
        }
    }
    let w = c.word_upper(j);
    let Some(open) = (j..b).find(|&k| c.toks[k].is_punct(c.src, b'(')) else {
        return;
    };
    let close = c.closing(open);
    let columns = c.key_columns(open, close);
    match w.as_str() {
        "PRIMARY" => {
            t.primary_key = columns;
        }
        "UNIQUE" | "INDEX" | "KEY" | "FULLTEXT" | "SPATIAL" => {
            let unique = w == "UNIQUE";
            // The key's own name: the word before the column list that is not a keyword.
            let own = (j + 1..open)
                .rev()
                .map(|k| &c.toks[k])
                .find(|x| {
                    matches!(x.kind, Kind::Word | Kind::Quoted)
                        && ![
                            "INDEX", "KEY", "USING", "BTREE", "HASH", "IF", "NOT", "EXISTS",
                        ]
                        .iter()
                        .any(|kw| x.is(c.src, kw))
                })
                .map(|x| x.name(c.src));
            let name = own.or(name).unwrap_or_else(|| key_name(t, &columns));
            t.keys.retain(|k| !k.name.eq_ignore_ascii_case(&name));
            t.keys.push(KeyDef {
                name,
                columns,
                unique,
            });
        }
        // `FOREIGN KEY` (its implicit index identifies nothing), `CHECK`, `PERIOD FOR`.
        _ => {}
    }
    normalize_keys(t);
}

/// Primary-key columns are `NOT NULL`; a key over no remaining column goes.
fn normalize_keys(t: &mut TableDef) {
    let pk = t.primary_key.clone();
    for col in &mut t.columns {
        if pk.iter().any(|k| k.eq_ignore_ascii_case(&col.name)) {
            col.nullable = false;
        }
    }
    t.keys.retain(|k| !k.columns.is_empty());
}

fn drop_from_keys(t: &mut TableDef, column: &str) {
    t.primary_key.retain(|k| !k.eq_ignore_ascii_case(column));
    for k in &mut t.keys {
        k.columns.retain(|c| !c.eq_ignore_ascii_case(column));
    }
    t.keys.retain(|k| !k.columns.is_empty());
}

fn rename_in_keys(t: &mut TableDef, old: &str, new: &str) {
    for k in t
        .primary_key
        .iter_mut()
        .chain(t.keys.iter_mut().flat_map(|k| k.columns.iter_mut()))
    {
        if k.eq_ignore_ascii_case(old) {
            *k = new.to_string();
        }
    }
}

/// `utf8` is `utf8mb3` on MySQL 8 and MariaDB 10.6+.
fn normal_charset(c: &str) -> String {
    let c = c.to_ascii_lowercase();
    if c == "utf8" { "utf8mb3".into() } else { c }
}

fn normal_collation(c: &str) -> String {
    let c = c.to_ascii_lowercase();
    match c.strip_prefix("utf8_") {
        Some(rest) => format!("utf8mb3_{rest}"),
        None => c,
    }
}

fn charset_of_collation(co: &str) -> String {
    if co == "binary" {
        return "binary".into();
    }
    co.split('_').next().unwrap_or(co).to_string()
}

/// The most bytes one character takes in `charset`.
fn charset_width(charset: &str) -> u64 {
    match charset {
        "utf8mb4" | "utf16" | "utf16le" | "utf32" => 4,
        "utf8mb3" | "utf8" => 3,
        "ucs2" | "sjis" | "ujis" | "gbk" | "gb2312" | "big5" | "euckr" | "cp932" => 2,
        _ => 1,
    }
}

/// `CONVERT TO CHARACTER SET` keeps a text column's length in characters, so a wider character
/// set can move it to a larger text type.
fn promote_text(col: &mut ColumnDef, from: u64, to: u64) {
    if to <= from {
        return;
    }
    let cap: u64 = match col.data_type.as_str() {
        "tinytext" => 255,
        "text" => 65_535,
        "mediumtext" => 16_777_215,
        _ => return,
    };
    let needed = cap / from * to;
    col.data_type = if needed < 256 {
        "tinytext"
    } else if needed < 65_536 {
        "text"
    } else if needed < 16_777_216 {
        "mediumtext"
    } else {
        "longtext"
    }
    .to_string();
}

/// The parser's cursor over one statement's tokens.
struct Cur<'a> {
    src: &'a str,
    toks: &'a [Tok],
    i: usize,
}

impl Cur<'_> {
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

    fn word_upper(&self, i: usize) -> String {
        self.toks
            .get(i)
            .filter(|t| t.kind == Kind::Word)
            .map(|t| t.text(self.src).to_ascii_uppercase())
            .unwrap_or_default()
    }

    fn text(&self, a: usize, b: usize) -> String {
        if a >= b || a >= self.toks.len() {
            return String::new();
        }
        let b = b.min(self.toks.len());
        self.src[self.toks[a].start..self.toks[b - 1].end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn text_from(&self, a: usize) -> String {
        self.text(a, (a + 6).min(self.toks.len()))
    }

    /// Where a `CREATE TABLE`'s options from `from` end: at partitioning or the end. `None` when
    /// a query follows (`[AS] SELECT`, `TABLE t`, `VALUES`): the shape is the query's.
    fn options_end(&self, from: usize) -> Option<usize> {
        for j in from..self.toks.len() {
            let t = &self.toks[j];
            if t.is(self.src, "PARTITION")
                && self.toks.get(j + 1).is_some_and(|n| n.is(self.src, "BY"))
            {
                return Some(j);
            }
            if [
                "SELECT", "AS", "WITH", "TABLE", "VALUES", "IGNORE", "REPLACE",
            ]
            .iter()
            .any(|w| t.is(self.src, w))
            {
                return None;
            }
        }
        Some(self.toks.len())
    }

    fn skip_if_not_exists(&mut self) -> bool {
        if self.at("IF") && self.at_n(1, "NOT") {
            self.i += 3;
            return true;
        }
        false
    }

    fn name(&mut self) -> Option<String> {
        let t = self
            .toks
            .get(self.i)
            .filter(|t| matches!(t.kind, Kind::Word | Kind::Quoted))?;
        self.i += 1;
        Some(t.name(self.src))
    }

    /// `db.t` or `t`.
    fn qualified(&mut self) -> Option<(Option<String>, String)> {
        let first = self.name()?;
        if self.at_punct(b'.') {
            self.i += 1;
            let second = self.name()?;
            return Some((Some(first), second));
        }
        Some((None, first))
    }

    fn at_option_word(&self) -> bool {
        [
            "DEFAULT",
            "CHARACTER",
            "CHARSET",
            "COLLATE",
            "ENCRYPTION",
            "READ",
        ]
        .iter()
        .any(|w| self.at(w))
    }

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

    /// The comma-separated pieces of `[a, b)` at depth 0.
    fn items(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut out = vec![];
        let mut start = a;
        let mut j = a;
        while j < b {
            if self.toks[j].is_punct(self.src, b'(') {
                j = self.closing(j) + 1;
                continue;
            }
            if self.toks[j].is_punct(self.src, b',') {
                out.push((start, j));
                start = j + 1;
            }
            j += 1;
        }
        if start < b {
            out.push((start, b));
        }
        out
    }

    fn is_key_word(&self, i: usize) -> bool {
        [
            "PRIMARY", "UNIQUE", "INDEX", "KEY", "FOREIGN", "FULLTEXT", "SPATIAL", "CHECK",
        ]
        .iter()
        .any(|w| self.toks.get(i).is_some_and(|t| t.is(self.src, w)))
    }

    fn is_key_start(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Kind::Word)
            && (self.is_key_word(i)
                || self.toks[i].is(self.src, "CONSTRAINT")
                || (self.toks[i].is(self.src, "PERIOD")
                    && self.toks.get(i + 1).is_some_and(|t| t.is(self.src, "FOR"))))
    }

    /// Column names of a key-part list `(a, b(10) DESC, (expr))` from its `(` at `open`.
    fn key_columns(&self, open: usize, close: usize) -> Vec<String> {
        self.items(open + 1, close)
            .into_iter()
            .filter_map(|(x, _)| {
                let t = self.toks.get(x)?;
                matches!(t.kind, Kind::Word | Kind::Quoted).then(|| t.name(self.src))
            })
            .collect()
    }

    /// The end of an expression starting at `j`: a literal, a signed number, a parenthesised group
    /// or a function call.
    fn expr_end(&self, j: usize, b: usize) -> usize {
        match self.toks.get(j) {
            Some(t) if t.is_punct(self.src, b'(') => (self.closing(j) + 1).min(b),
            Some(t)
                if t.kind == Kind::Word
                    && self
                        .toks
                        .get(j + 1)
                        .is_some_and(|n| n.is_punct(self.src, b'(') && n.start == t.end) =>
            {
                (self.closing(j + 1) + 1).min(b)
            }
            Some(t) if t.is_punct(self.src, b'-') || t.is_punct(self.src, b'+') => (j + 2).min(b),
            // An introduced literal: `b'101'`, `x'0A'`, `N'text'`, `_utf8mb4'text'`.
            Some(_) if self.introducer(j) => (j + 2).min(b),
            Some(_) => (j + 1).min(b),
            None => j,
        }
    }

    /// Whether the word at `j` introduces the string literal written right after it: a bit or
    /// hex literal (`b'…'`, `x'…'`), a national string (`N'…'`) or a character-set introducer
    /// (`_latin1'…'`).
    fn introducer(&self, j: usize) -> bool {
        let (Some(t), Some(n)) = (self.toks.get(j), self.toks.get(j + 1)) else {
            return false;
        };
        if t.kind != Kind::Word || n.kind != Kind::Str || n.start != t.end {
            return false;
        }
        let w = &self.src[t.start..t.end];
        w.eq_ignore_ascii_case("b")
            || w.eq_ignore_ascii_case("x")
            || w.eq_ignore_ascii_case("n")
            || w.starts_with('_')
    }

    /// A default as `information_schema.COLUMNS.COLUMN_DEFAULT` shows it: a string's value
    /// (introducer dropped), a bit or hex literal as written (`b'101'`), anything else as text.
    fn default_value(&self, j: usize, e: usize) -> String {
        match self.toks.get(j) {
            Some(v) if v.kind == Kind::Str && e == j + 1 => v.string_value(self.src),
            Some(v) if e == j + 2 && self.introducer(j) => {
                let w = &self.src[v.start..v.end];
                if w.eq_ignore_ascii_case("b") || w.eq_ignore_ascii_case("x") {
                    self.text(j, e)
                } else {
                    self.toks[j + 1].string_value(self.src)
                }
            }
            _ => self.text(j, e),
        }
    }

    /// `[DEFAULT] CHARACTER SET [=] x`, `[DEFAULT] CHARSET [=] x`, `[DEFAULT] COLLATE [=] y` in
    /// `[a, b)`.
    fn charset_options(&self, a: usize, b: usize) -> (Option<String>, Option<String>) {
        let (mut cs, mut co) = (None, None);
        let value = |k: usize| {
            let k = if self.toks.get(k).is_some_and(|t| t.is_punct(self.src, b'=')) {
                k + 1
            } else {
                k
            };
            self.toks.get(k).map(|t| match t.kind {
                Kind::Str => t.string_value(self.src),
                _ => t.name(self.src),
            })
        };
        let mut j = a;
        while j < b {
            let t = &self.toks[j];
            if t.is(self.src, "CHARACTER")
                && self.toks.get(j + 1).is_some_and(|n| n.is(self.src, "SET"))
            {
                cs = value(j + 2);
                j += 3;
            } else if t.is(self.src, "CHARSET") {
                cs = value(j + 1);
                j += 2;
            } else if t.is(self.src, "COLLATE") {
                co = value(j + 1);
                j += 2;
            } else {
                j += 1;
            }
        }
        (cs, co)
    }

    /// `WORD [=] value` in `[a, b)`.
    fn option_value(&self, a: usize, b: usize, word: &str) -> Option<String> {
        let j = (a..b).find(|&j| self.toks[j].is(self.src, word))?;
        let k = if self
            .toks
            .get(j + 1)
            .is_some_and(|t| t.is_punct(self.src, b'='))
        {
            j + 2
        } else {
            j + 1
        };
        self.toks.get(k).map(|t| t.name(self.src))
    }
}
