//! The read-only session every MySQL read goes through.
//!
//! - one transaction, `START TRANSACTION READ ONLY`, always rolled back: a consistent snapshot of
//!   the catalog, and the server refuses any write inside it;
//! - a statement time limit (`max_execution_time` on MySQL, `max_statement_time` on MariaDB) and a
//!   lock wait limit, so a read never hangs on a busy server;
//! - `utf8mb4` on the wire, so text arrives as the server stores it.
//!
//! The `mysql` crate's synchronous client: no async runtime, like `ekos-pg-live`.

use crate::MySqlConnection;
use mysql::prelude::Queryable;
use mysql::{Conn, OptsBuilder, Value};

/// Rows of cells; `None` for SQL NULL.
pub type Rows = Vec<Vec<Option<String>>>;

/// The statement time limit, in seconds.
const STATEMENT_SECONDS: u64 = 120;

/// Which server answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// `SELECT VERSION()`.
    pub version: String,
    pub mariadb: bool,
}

/// One read-only session.
pub struct Session {
    conn: Conn,
    pub server: Server,
    lost: bool,
}

/// A cell as text: what the catalog and the profile read.
pub fn text(v: Value) -> Option<String> {
    match v {
        Value::NULL => None,
        Value::Bytes(b) => Some(String::from_utf8_lossy(&b).into_owned()),
        Value::Int(i) => Some(i.to_string()),
        Value::UInt(u) => Some(u.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Double(d) => Some(d.to_string()),
        Value::Date(y, mo, d, h, mi, s, us) => Some(if us > 0 {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}")
        } else {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
        }),
        Value::Time(neg, days, h, mi, s, us) => {
            let sign = if neg { "-" } else { "" };
            let h = u64::from(h) + u64::from(days) * 24;
            Some(if us > 0 {
                format!("{sign}{h:02}:{mi:02}:{s:02}.{us:06}")
            } else {
                format!("{sign}{h:02}:{mi:02}:{s:02}")
            })
        }
    }
}

/// Whether an error means the connection is gone (the remaining reads would all fail).
pub fn session_lost(message: &str) -> bool {
    [
        "server has gone away",
        "Lost connection",
        "broken pipe",
        "IoError",
        "connection reset",
    ]
    .iter()
    .any(|m| message.contains(m))
}

impl Session {
    /// Connect with the password from the environment variable the connection names, and open
    /// the read-only transaction.
    pub fn connect(c: &MySqlConnection) -> Result<Session, String> {
        let password = std::env::var(&c.password_env)
            .map_err(|_| format!("the password variable {} is not set", c.password_env))?;
        let opts = OptsBuilder::new()
            .ip_or_hostname(Some(c.host.clone()))
            .tcp_port(c.port)
            .user(Some(c.user.clone()))
            .pass(Some(password))
            .prefer_socket(false);
        let mut conn = Conn::new(opts).map_err(|e| format!("connecting to {}: {e}", c.label()))?;
        let version: Option<String> = conn
            .query_first("SELECT VERSION()")
            .map_err(|e| format!("reading the server version: {e}"))?;
        let version = version.unwrap_or_default();
        let mariadb = version.to_ascii_lowercase().contains("mariadb");
        let limit = if mariadb {
            format!("SET SESSION max_statement_time = {STATEMENT_SECONDS}")
        } else {
            format!(
                "SET SESSION max_execution_time = {}",
                STATEMENT_SECONDS * 1000
            )
        };
        for setup in [
            "SET NAMES utf8mb4",
            // A `TIMESTAMP` (stored as UTC) reads as UTC, as the canonical form expects.
            "SET time_zone = '+00:00'",
            &limit,
            "SET SESSION lock_wait_timeout = 10",
            "SET SESSION TRANSACTION READ ONLY",
            "START TRANSACTION READ ONLY",
        ] {
            conn.query_drop(setup)
                .map_err(|e| format!("opening the read-only session ({setup}): {e}"))?;
        }
        Ok(Session {
            conn,
            server: Server { version, mariadb },
            lost: false,
        })
    }

    /// Every row of `sql`, cells as text.
    pub fn rows(&mut self, sql: &str) -> Result<Rows, String> {
        let result: Result<Vec<mysql::Row>, _> = self.conn.query(sql);
        match result {
            Ok(rows) => Ok(rows
                .into_iter()
                .map(|r| r.unwrap().into_iter().map(text).collect())
                .collect()),
            Err(e) => {
                let m = e.to_string();
                self.lost |= session_lost(&m);
                Err(m)
            }
        }
    }

    /// Column names and rows of `sql`, for a probe preview.
    pub fn query(&mut self, sql: &str) -> Result<(Vec<String>, Rows), String> {
        let mut result = self.conn.query_iter(sql).map_err(|e| format!("{e}"))?;
        let columns: Vec<String> = result
            .columns()
            .as_ref()
            .iter()
            .map(|c| c.name_str().into_owned())
            .collect();
        let mut rows = vec![];
        for row in result.by_ref() {
            let row = row.map_err(|e| format!("{e}"))?;
            rows.push(row.unwrap().into_iter().map(text).collect());
        }
        Ok((columns, rows))
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Nothing was written; the snapshot is let go.
        let _ = self.conn.query_drop("ROLLBACK");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_read_as_text() {
        assert_eq!(text(Value::NULL), None);
        assert_eq!(text(Value::Bytes(b"abc".to_vec())).as_deref(), Some("abc"));
        assert_eq!(text(Value::Int(-4)).as_deref(), Some("-4"));
        assert_eq!(
            text(Value::Date(2026, 12, 17, 9, 5, 0, 0)).as_deref(),
            Some("2026-12-17 09:05:00")
        );
        assert_eq!(
            text(Value::Time(true, 1, 2, 3, 4, 500)).as_deref(),
            Some("-26:03:04.000500")
        );
        assert!(session_lost("MySQL server has gone away"));
        assert!(!session_lost("Unknown column 'x'"));
    }
}
