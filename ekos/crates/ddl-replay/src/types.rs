//! The table model's types: what a MySQL table looks like, as the server stores it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A table: database and name, as written (compared per `lower_case_table_names`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TableId {
    pub database: String,
    pub table: String,
}

impl TableId {
    pub fn new(database: impl Into<String>, table: impl Into<String>) -> Self {
        Self {
            database: database.into(),
            table: table.into(),
        }
    }
}

impl std::fmt::Display for TableId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.database, self.table)
    }
}

/// One column, in `information_schema.COLUMNS` terms.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    /// `DATA_TYPE`: the base type, lower case (`int`, `varchar`, `decimal`, `enum`, …), aliases
    /// resolved (`integer` → `int`, `bool` → `tinyint`).
    pub data_type: String,
    /// `CHARACTER_MAXIMUM_LENGTH` for `char`, `varchar`, `binary`, `varbinary`; the bit count for
    /// `bit`; the display width of `tinyint(1)` (MySQL keeps only that one).
    pub length: Option<u64>,
    /// `NUMERIC_PRECISION` / `NUMERIC_SCALE` for `decimal`.
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    /// `DATETIME_PRECISION` for `time`, `datetime`, `timestamp`.
    pub fsp: Option<u32>,
    pub unsigned: bool,
    pub zerofill: bool,
    /// For a character column: its character set and collation, resolved.
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub nullable: bool,
    /// `ENUM` / `SET` values, in order.
    pub values: Vec<String>,
    /// The default as written (a literal without its quotes, or an expression).
    pub default: Option<String>,
    pub auto_increment: bool,
    /// `GENERATED ALWAYS AS (…) VIRTUAL|STORED`: the expression.
    pub generated: Option<String>,
    /// An integer or `YEAR` type's display width as the statement wrote it (`int(11)`, `year(4)`).
    /// MySQL 8 shows it only for `tinyint(1)` (that is `length`); MariaDB's `SHOW CREATE TABLE` writes
    /// it for every integer, and a connector describing columns as written needs it (ekos-cdc, RFC 0306).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_width: Option<u64>,
}

impl ColumnDef {
    /// Whether the type holds characters (and so has a character set).
    pub fn is_character(&self) -> bool {
        matches!(
            self.data_type.as_str(),
            "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext" | "enum" | "set"
        )
    }
}

/// An index that constrains: the primary key or a unique key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyDef {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

/// A table's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableDef {
    pub id: TableId,
    /// In the server's order: binlog rows are decoded by position.
    pub columns: Vec<ColumnDef>,
    pub primary_key: Vec<String>,
    /// Every other index, by name (unique or not; only unique ones identify rows).
    pub keys: Vec<KeyDef>,
    pub charset: String,
    pub collation: String,
    pub engine: Option<String>,
}

impl TableDef {
    pub fn column(&self, name: &str) -> Option<&ColumnDef> {
        self.columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The columns that identify a row: the primary key, else the first unique key whose columns
    /// are all `NOT NULL` (MySQL's own choice for a table without one). Empty when neither.
    pub fn row_key(&self) -> Vec<String> {
        if !self.primary_key.is_empty() {
            return self.primary_key.clone();
        }
        self.keys
            .iter()
            .find(|k| {
                k.unique
                    && k.columns
                        .iter()
                        .all(|c| self.column(c).is_some_and(|c| !c.nullable))
            })
            .map(|k| k.columns.clone())
            .unwrap_or_default()
    }
}

/// What one statement did to one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Created,
    Altered,
    Renamed,
    Dropped,
}

/// One table changed by a statement, with its shape before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableChange {
    pub kind: ChangeKind,
    pub id: TableId,
    pub before: Option<TableDef>,
    pub after: Option<TableDef>,
}

/// Why a statement was not applied. Never papered over: the caller decides (ekos-cdc stops
/// decoding the table instead of using a stale shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "error")]
pub enum ReplayError {
    /// The statement changes table shape and was not understood. `tables` it names are marked
    /// unknown.
    Unparsed {
        reason: String,
        tables: Vec<TableId>,
    },
    /// The shape is not in the text (`CREATE TABLE … SELECT`): read it from the catalog.
    NeedsCatalog { id: TableId },
    /// The statement names a table the model does not hold.
    UnknownTable { id: TableId },
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unparsed { reason, tables } => {
                let names: Vec<String> = tables.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "not understood ({reason}); unknown shape: {}",
                    names.join(", ")
                )
            }
            Self::NeedsCatalog { id } => write!(f, "{id}: its shape is not in the statement"),
            Self::UnknownTable { id } => write!(f, "{id}: not in the model"),
        }
    }
}

impl std::error::Error for ReplayError {}

/// The server's defaults the model resolves against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerDefaults {
    /// `character_set_server` / `collation_server`.
    pub charset: String,
    pub collation: String,
    /// Each character set's default collation (`latin1` → `latin1_swedish_ci`), with the
    /// server's overrides (MariaDB's `character_set_collations`) applied.
    pub collations: BTreeMap<String, String>,
    /// `lower_case_table_names`: 0 compares names as written; 1 and 2 without case.
    pub lower_case_table_names: u8,
    /// MariaDB: `JSON` is an alias of `LONGTEXT`.
    pub mariadb: bool,
}

impl ServerDefaults {
    fn with(charset: &str, collation: &str, utf8mb4: &str, mariadb: bool) -> Self {
        let collations = [
            ("utf8mb4", utf8mb4),
            ("utf8mb3", "utf8mb3_general_ci"),
            ("latin1", "latin1_swedish_ci"),
            ("ascii", "ascii_general_ci"),
            ("binary", "binary"),
            ("ucs2", "ucs2_general_ci"),
            ("utf16", "utf16_general_ci"),
            ("utf16le", "utf16le_general_ci"),
            ("utf32", "utf32_general_ci"),
            ("latin2", "latin2_general_ci"),
            ("cp1250", "cp1250_general_ci"),
            ("cp1251", "cp1251_general_ci"),
            ("cp1252", "latin1_swedish_ci"),
            ("greek", "greek_general_ci"),
            ("hebrew", "hebrew_general_ci"),
            ("sjis", "sjis_japanese_ci"),
            ("ujis", "ujis_japanese_ci"),
            ("gbk", "gbk_chinese_ci"),
            ("gb2312", "gb2312_chinese_ci"),
            ("big5", "big5_chinese_ci"),
            ("euckr", "euckr_korean_ci"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        Self {
            charset: charset.into(),
            collation: collation.into(),
            collations,
            lower_case_table_names: 0,
            mariadb,
        }
    }

    /// MySQL 8.0 and 8.4 out of the box.
    pub fn mysql8() -> Self {
        Self::with("utf8mb4", "utf8mb4_0900_ai_ci", "utf8mb4_0900_ai_ci", false)
    }

    /// MariaDB 11.4 out of the box (`character_set_collations = utf8mb4=utf8mb4_uca1400_ai_ci`).
    pub fn mariadb11() -> Self {
        Self::with(
            "utf8mb4",
            "utf8mb4_uca1400_ai_ci",
            "utf8mb4_uca1400_ai_ci",
            true,
        )
    }

    /// MariaDB 10.11 out of the box.
    pub fn mariadb10() -> Self {
        Self::with("utf8mb4", "utf8mb4_general_ci", "utf8mb4_general_ci", true)
    }

    /// The default collation of `charset`.
    pub fn collation_of(&self, charset: &str) -> String {
        self.collations
            .get(charset)
            .cloned()
            .unwrap_or_else(|| format!("{charset}_general_ci"))
    }

    /// Whether two table or database names are the same name on this server.
    pub fn same_name(&self, a: &str, b: &str) -> bool {
        if self.lower_case_table_names == 0 {
            a == b
        } else {
            a.eq_ignore_ascii_case(b)
        }
    }
}

/// What the session that ran a statement had in force.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionContext {
    /// The default database (`USE db`; a binlog query event carries it).
    pub database: Option<String>,
}

impl SessionContext {
    pub fn in_database(database: impl Into<String>) -> Self {
        Self {
            database: Some(database.into()),
        }
    }
}
