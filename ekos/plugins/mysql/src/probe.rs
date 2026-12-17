//! RFC 0243 for MySQL and MariaDB: checking SQL against a live database for `ekos sql check
//! --database` — the text-to-SQL probes run through this plugin's read-only session.
//!
//! The locks, in order: the text must be one `SELECT` (`guard::single_select`, MySQL grammar)
//! before anything is sent; it runs inside `START TRANSACTION READ ONLY`, always rolled back, with
//! statement and lock time limits (`crate::session`); and a user whose grants allow writing is
//! refused unless the person running the check accepts the risk (`--allow-writable-role`).

use crate::MySqlConnection;
use crate::session::Session;
use ekos_sql_dialect_sdk::guard::single_select;
use ekos_sql_dialect_sdk::probe::{Preview, Probe};
use sqlparser::dialect::MySqlDialect;
use std::cell::RefCell;

/// A probe over one read-only session. Not `Send`: use it on the thread that connected.
pub struct MySqlProbe {
    session: RefCell<Session>,
}

impl MySqlProbe {
    /// Connects, makes the first of `databases` the default (unqualified names resolve there, as
    /// in the application), and checks the user's grants. `Err` says why the database will not
    /// be probed.
    pub fn connect(
        connection: &MySqlConnection,
        databases: &[String],
        allow_writable_role: bool,
    ) -> Result<MySqlProbe, String> {
        let mut session = Session::connect(connection)?;
        if let Some(db) = databases.first() {
            session.rows(&format!("USE {}", crate::catalog::ident(db)))?;
        }
        let grants: Vec<String> = session
            .rows("SHOW GRANTS")?
            .into_iter()
            .filter_map(|r| r.into_iter().next().flatten())
            .collect();
        let verdict = crate::catalog::write_check_result(&grants);
        if verdict["result"] != "refused_by_server" && !allow_writable_role {
            return Err(format!(
                "the user {} can write ({}), so generated SQL is not run there; connect as a \
                 read-only user (or pass --allow-writable-role to accept the risk)",
                connection.user, verdict["privileges"]
            ));
        }
        Ok(MySqlProbe {
            session: RefCell::new(session),
        })
    }
}

/// The text sent for `sql`: refused unless it is one `SELECT`, then cut to `max_rows + 1` rows by
/// wrapping it (MySQL accepts an `ORDER BY` inside a derived table).
pub fn probe_text(sql: &str, max_rows: usize) -> Result<String, String> {
    single_select(sql, &MySqlDialect {})?;
    let sql = sql.trim().trim_end_matches(';');
    Ok(format!(
        "SELECT * FROM ({sql}) AS ekos_probe LIMIT {}",
        max_rows + 1
    ))
}

impl Probe for MySqlProbe {
    fn preview(&self, sql: &str, max_rows: usize) -> Result<Preview, String> {
        let text = probe_text(sql, max_rows)?;
        let (columns, mut rows) = self.session.borrow_mut().query(&text)?;
        let truncated = rows.len() > max_rows;
        rows.truncate(max_rows);
        Ok(Preview {
            columns,
            rows,
            truncated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_select_is_ever_sent() {
        for write in [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET a = 1",
            "DELETE FROM t",
            "SELECT 1; DROP TABLE t",
            "CALL p()",
        ] {
            let e = probe_text(write, 5).unwrap_err();
            assert!(e.starts_with("not sent"), "{write}: {e}");
        }
        assert_eq!(
            probe_text("SELECT film_id FROM film ORDER BY film_id;", 5).unwrap(),
            "SELECT * FROM (SELECT film_id FROM film ORDER BY film_id) AS ekos_probe LIMIT 6"
        );
    }
}
