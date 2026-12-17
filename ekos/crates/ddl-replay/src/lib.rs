//! RFC 0323 §4 — MySQL and MariaDB table structure, changed by replaying DDL in order.
//!
//! A [`TableModel`] holds databases, tables, ordered columns and keys, and applies one DDL
//! statement at a time with the rules the server applies silently: `FIRST` / `AFTER` positions,
//! character sets inherited from table, database and server, type aliases and default lengths
//! (`BOOL` is `TINYINT(1)`, `DECIMAL` is `DECIMAL(10,0)`), primary-key columns made `NOT NULL`,
//! `CHANGE` / `MODIFY` restating a whole column. It answers "what did this table look like after
//! statement N" — what ekos-cdc needs to decode binlog rows, which carry columns by position only.
//!
//! The contract with ekos-cdc:
//!
//! 1. after any DDL sequence, a table's columns (order, type, length, precision, signedness,
//!    character set and collation, nullability, `ENUM` / `SET` values) and primary key equal the
//!    server's `information_schema` after the same sequence — checked against live servers by
//!    `tests/live.rs`;
//! 2. [`TableModel::apply`] is deterministic and does no I/O;
//! 3. a [`ModelSnapshot`] round-trips, so a connector stores it at an offset and resumes;
//! 4. [`ReplayError`] is never papered over: a statement not understood marks the tables it names
//!    as of unknown shape, and the caller stops for them.
//!
//! No dependency on the ledger or any recovery pass: only on `ekos-mysqlpsm`'s lexer and script
//! reader.
pub mod model;
pub mod types;

pub use model::{DatabaseDef, ModelSnapshot, TableModel};
pub use types::{
    ChangeKind, ColumnDef, KeyDef, ReplayError, ServerDefaults, SessionContext, TableChange,
    TableDef, TableId,
};
