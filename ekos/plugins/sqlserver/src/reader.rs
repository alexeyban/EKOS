//! RFC 0322: the source side of a reconciliation (RFC 0156) over this crate's read-only
//! [`Session`]: every query inside a transaction that is always rolled back, in SQL Server's
//! canonical-form dialect (`ekos_migrate_validate::sqlserver`).

use crate::SqlServerConnection;
use crate::session::Session;
use ekos_migrate_validate::{Dialect, EngineReader, ReadError};
use std::cell::RefCell;

/// A reconciliation reader: [`EngineReader`] takes `&self`, so the session sits in a `RefCell`.
pub struct SqlServerReader {
    session: RefCell<Session>,
    label: String,
}

impl SqlServerReader {
    pub fn connect(conn: &SqlServerConnection, run_id: &str) -> Result<Self, String> {
        Ok(Self {
            session: RefCell::new(Session::connect(conn, run_id)?),
            label: format!("sqlserver:{}", conn.label()),
        })
    }

    /// The session, for the caller's own catalog reads.
    pub fn session(&self) -> std::cell::RefMut<'_, Session> {
        self.session.borrow_mut()
    }
}

impl EngineReader for SqlServerReader {
    fn dialect(&self) -> Dialect {
        ekos_migrate_validate::sqlserver::dialect()
    }

    fn label(&self) -> &str {
        &self.label
    }

    /// Rows as text; SQL `NULL` is the empty string, as the PostgreSQL reader gives it.
    fn query(&self, sql: &str) -> Result<Vec<Vec<String>>, ReadError> {
        let rows = self
            .session
            .borrow_mut()
            .rows(sql)
            .map_err(|message| ReadError::Query {
                engine: self.label.clone(),
                message,
            })?;
        Ok(rows
            .into_iter()
            .map(|r| r.into_iter().map(Option::unwrap_or_default).collect())
            .collect())
    }
}
