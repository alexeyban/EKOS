//! RFC 0323: the source side of a reconciliation (RFC 0156) over this crate's read-only
//! [`Session`] (one read-only transaction, UTC), in MySQL's canonical-form dialect
//! (`ekos_migrate_validate::mysql`).

use crate::MySqlConnection;
use crate::session::Session;
use ekos_migrate_validate::{Dialect, EngineReader, ReadError};
use std::cell::RefCell;

/// A reconciliation reader: [`EngineReader`] takes `&self`, so the session sits in a `RefCell`.
pub struct MySqlReader {
    session: RefCell<Session>,
    label: String,
}

impl MySqlReader {
    pub fn connect(conn: &MySqlConnection) -> Result<Self, String> {
        Ok(Self {
            session: RefCell::new(Session::connect(conn)?),
            label: conn.label(),
        })
    }

    /// The session, for the caller's own catalog reads.
    pub fn session(&self) -> std::cell::RefMut<'_, Session> {
        self.session.borrow_mut()
    }
}

impl EngineReader for MySqlReader {
    fn dialect(&self) -> Dialect {
        ekos_migrate_validate::mysql::dialect()
    }

    fn label(&self) -> &str {
        &self.label
    }

    /// Rows as text; SQL `NULL` is the empty string, as the other readers give it.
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
