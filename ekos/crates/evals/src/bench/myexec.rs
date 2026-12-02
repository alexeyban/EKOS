//! RFC 0272: a benchmark database on MySQL — one database of a server, read through a user with
//! SELECT only.
//!
//! Like PostgreSQL (RFC 0271), each database is served by its own thread that owns the
//! connection; calls are sent to it as closures. The session is `USE <db>`,
//! `SET SESSION TRANSACTION READ ONLY`, `time_zone = '+00:00'`, and every query runs under
//! `max_execution_time`. The connection's character set is utf8mb4, as pymysql's is: under
//! latin1 a gold query with `COLLATE utf8mb4_bin` fails (Mini-Dev questions 327 and 329). A user
//! holding any privilege other than `SELECT` / `USAGE` is refused at connect time.
//!
//! Values are read over the text protocol, as the official scorer's pymysql reads them, and
//! decoded by column type to the [`Cell`] whose equality is pymysql's: integers are `int`,
//! `DECIMAL` is a `Decimal`, `FLOAT` / `DOUBLE` are `float(text)`, `DATE` / `DATETIME` / `TIME`
//! are never equal to text, and a binary string is bytes.

use super::pgexec::{decimal_cell, normalise_decimal};
use super::sqlexec::{Cell, ExecError, Limits, Row};
use anyhow::{Result, anyhow};
use mysql::consts::ColumnType;
use mysql::prelude::Queryable;
use mysql::{Conn, Opts, OptsBuilder, Value};
use std::sync::mpsc;
use std::time::Duration;

type Job = Box<dyn FnOnce(&mut Conn) + Send>;

/// MySQL's `binary` character set: a column in it holds bytes, not text.
const BINARY_CHARSET: u16 = 63;
/// The server's error for a statement stopped by `max_execution_time`.
const ER_QUERY_TIMEOUT: u16 = 3024;

/// One database of a MySQL server, served by a dedicated thread.
pub struct MyDb {
    tx: mpsc::Sender<Job>,
    database: String,
}

/// `` `name` ``, MySQL's quoting.
pub fn quote_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

impl MyDb {
    /// Connects to `url` (`mysql://user:password@host:port`), makes `database` the current
    /// database, and checks the user can only read.
    pub fn connect(url: &str, database: &str) -> Result<MyDb> {
        let opts = Opts::from_url(url).map_err(|e| anyhow!("the MySQL URL does not parse: {e}"))?;
        let (tx, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let db = database.to_string();
        std::thread::Builder::new()
            .name(format!("mysql-{database}"))
            .spawn(move || match open_session(opts, &db) {
                Ok(mut conn) => {
                    let _ = ready_tx.send(Ok(()));
                    for job in rx {
                        job(&mut conn);
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })?;
        ready_rx
            .recv()
            .map_err(|_| anyhow!("the MySQL thread for {database} stopped"))?
            .map_err(|e| anyhow!("MySQL, database {database}: {e}"))?;
        Ok(MyDb {
            tx,
            database: database.to_string(),
        })
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Conn) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (reply, answer) = mpsc::channel();
        self.tx
            .send(Box::new(move |c: &mut Conn| {
                let _ = reply.send(f(c));
            }))
            .map_err(|_| "the MySQL thread stopped".to_string())?;
        answer
            .recv()
            .map_err(|_| "the MySQL thread stopped".to_string())
    }

    /// One statement, every row fetched, under `limits`.
    pub fn query(&self, sql: &str, limits: Limits) -> Result<Vec<Row>, ExecError> {
        let sql = sql.to_string();
        self.run(move |c| query_on(c, &sql, limits, None).map(|(_, rows, _)| rows))
            .map_err(ExecError::Sql)?
    }

    /// The first `max_rows` rows of one statement, with its column names, as text. The query is
    /// not wrapped in a subquery: MySQL refuses a derived table with two columns of one name,
    /// which a join selecting `a.id, b.id` has.
    pub fn preview(
        &self,
        sql: &str,
        max_rows: usize,
        timeout: Duration,
    ) -> Result<ekos_sql_dialect_sdk::probe::Preview, String> {
        ekos_sql_dialect_sdk::guard::single_select(sql, &sqlparser::dialect::MySqlDialect {})?;
        let sql = sql.to_string();
        let limits = Limits {
            timeout,
            max_rows: usize::MAX,
        };
        let (columns, rows, truncated) = self
            .run(move |c| query_on(c, &sql, limits, Some(max_rows)))?
            .map_err(error_text)?;
        Ok(ekos_sql_dialect_sdk::probe::Preview {
            columns,
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(Cell::text).collect())
                .collect(),
            truncated,
        })
    }

    /// Base tables of the database, by name.
    pub fn tables(&self) -> Result<Vec<String>> {
        let db = self.database.clone();
        let rows: Vec<String> = self
            .run(move |c| {
                c.exec(
                    "SELECT TABLE_NAME FROM information_schema.TABLES \
                     WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME",
                    (db,),
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows)
    }

    /// `(name, declared type, primary-key position)` per column of `table`, in column order.
    pub fn columns(&self, table: &str) -> Result<Vec<(String, String, i64)>> {
        let (db, table) = (self.database.clone(), table.to_string());
        let rows: Vec<(String, String, i64)> = self
            .run(move |c| {
                c.exec(
                    "SELECT c.COLUMN_NAME, c.COLUMN_TYPE, COALESCE(k.ORDINAL_POSITION, 0) \
                     FROM information_schema.COLUMNS c \
                     LEFT JOIN information_schema.KEY_COLUMN_USAGE k \
                       ON k.TABLE_SCHEMA = c.TABLE_SCHEMA AND k.TABLE_NAME = c.TABLE_NAME \
                      AND k.COLUMN_NAME = c.COLUMN_NAME AND k.CONSTRAINT_NAME = 'PRIMARY' \
                     WHERE c.TABLE_SCHEMA = ? AND c.TABLE_NAME = ? ORDER BY c.ORDINAL_POSITION",
                    (db, table),
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows)
    }

    /// `(column, referenced table, referenced column)` per foreign-key column of `table`.
    pub fn foreign_keys(&self, table: &str) -> Result<Vec<(String, String, Option<String>)>> {
        let (db, table) = (self.database.clone(), table.to_string());
        let rows: Vec<(String, String, String)> = self
            .run(move |c| {
                c.exec(
                    "SELECT COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
                     FROM information_schema.KEY_COLUMN_USAGE \
                     WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
                       AND REFERENCED_TABLE_NAME IS NOT NULL \
                     ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION",
                    (db, table),
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows.into_iter().map(|(a, b, c)| (a, b, Some(c))).collect())
    }
}

fn error_text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn open_session(opts: Opts, database: &str) -> Result<Conn, String> {
    let builder = OptsBuilder::from_opts(opts)
        .db_name(Some(database))
        .init(vec![
            "SET NAMES utf8mb4",
            "SET SESSION TRANSACTION READ ONLY",
            "SET SESSION time_zone = '+00:00'",
        ]);
    let mut c = Conn::new(builder).map_err(error_text)?;
    let writable = write_privileges(&mut c)?;
    if !writable.is_empty() {
        return Err(format!(
            "the user can change data ({}); connect as a user with SELECT only (bird_reader)",
            writable.join(", ")
        ));
    }
    Ok(c)
}

/// Privileges of the session's user other than `SELECT` and `USAGE`, from `SHOW GRANTS`.
fn write_privileges(c: &mut Conn) -> Result<Vec<String>, String> {
    let grants: Vec<String> = c.query("SHOW GRANTS").map_err(error_text)?;
    let mut out = Vec::new();
    for g in grants {
        for p in granted(&g) {
            if p != "SELECT" && p != "USAGE" && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

/// `GRANT SELECT, INSERT ON `db`.* TO …` → `["SELECT", "INSERT"]`. A role grant
/// (`GRANT `role` TO …`) is reported as itself, so it is never taken for read-only.
pub fn granted(line: &str) -> Vec<String> {
    let Some(rest) = line.strip_prefix("GRANT ") else {
        return Vec::new();
    };
    let Some((privs, _)) = rest.split_once(" ON ") else {
        return vec![format!(
            "role {}",
            rest.split(" TO ").next().unwrap_or(rest)
        )];
    };
    privs
        .split(',')
        .map(|p| p.trim().to_uppercase())
        .filter(|p| !p.is_empty())
        .collect()
}

/// Runs one statement under `limits` and decodes the rows; with `stop_after`, reads at most that
/// many rows and says whether more followed.
fn query_on(
    c: &mut Conn,
    sql: &str,
    limits: Limits,
    stop_after: Option<usize>,
) -> Result<(Vec<String>, Vec<Row>, bool), ExecError> {
    let ms = limits.timeout.as_millis().clamp(1, u32::MAX as u128);
    c.query_drop(format!("SET SESSION max_execution_time = {ms}"))
        .map_err(exec_error)?;
    let mut result = c.query_iter(sql).map_err(exec_error)?;
    let columns = result.columns();
    let cols = columns.as_ref();
    let names: Vec<String> = cols.iter().map(|c| c.name_str().to_string()).collect();
    let kinds: Vec<(ColumnType, bool)> = cols
        .iter()
        .map(|c| (c.column_type(), c.character_set() == BINARY_CHARSET))
        .collect();
    let mut out = Vec::new();
    let mut truncated = false;
    for row in result.by_ref() {
        let row = row.map_err(exec_error)?;
        if stop_after.is_some_and(|n| out.len() >= n) {
            truncated = true;
            break;
        }
        if out.len() >= limits.max_rows {
            return Err(ExecError::TooManyRows);
        }
        let values = row.unwrap();
        let mut cells = Vec::with_capacity(values.len());
        for (v, (kind, binary)) in values.into_iter().zip(&kinds) {
            cells.push(decode(*kind, *binary, v).map_err(ExecError::Sql)?);
        }
        out.push(cells);
    }
    // Dropping the iterator reads the rest of the result off the connection.
    drop(result);
    Ok((names, out, truncated))
}

fn exec_error(e: mysql::Error) -> ExecError {
    match &e {
        mysql::Error::MySqlError(m) if m.code == ER_QUERY_TIMEOUT => ExecError::Timeout,
        mysql::Error::MySqlError(m) => ExecError::Sql(format!("ERROR {}: {}", m.code, m.message)),
        _ => ExecError::Sql(e.to_string()),
    }
}

/// One text-protocol value → the cell pymysql's value would be equal to.
pub fn decode(kind: ColumnType, binary: bool, v: Value) -> Result<Cell, String> {
    let bytes = match v {
        Value::NULL => return Ok(Cell::Null),
        Value::Bytes(b) => b,
        Value::Int(i) => return Ok(Cell::Int(i)),
        Value::UInt(u) => {
            return Ok(i64::try_from(u).map_or(Cell::Decimal(u.to_string()), Cell::Int));
        }
        Value::Float(f) => return Ok(Cell::real(f64::from(f))),
        Value::Double(d) => return Ok(Cell::real(d)),
        other => return Err(format!("unexpected binary value {other:?}")),
    };
    let text = || String::from_utf8_lossy(&bytes).into_owned();
    use ColumnType::*;
    Ok(match kind {
        MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_LONG | MYSQL_TYPE_INT24
        | MYSQL_TYPE_LONGLONG | MYSQL_TYPE_YEAR => {
            let t = text();
            t.trim()
                .parse::<i64>()
                .map(Cell::Int)
                .unwrap_or_else(|_| decimal_cell(&normalise_decimal(&t)))
        }
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => decimal_cell(&normalise_decimal(&text())),
        MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => {
            let t = text();
            Cell::real(
                t.trim()
                    .parse::<f64>()
                    .map_err(|_| format!("not a number: {t}"))?,
            )
        }
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => Cell::Date(text()),
        MYSQL_TYPE_DATETIME
        | MYSQL_TYPE_TIMESTAMP
        | MYSQL_TYPE_DATETIME2
        | MYSQL_TYPE_TIMESTAMP2 => Cell::Timestamp(fraction_trimmed(&text())),
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => Cell::Time(fraction_trimmed(&text())),
        MYSQL_TYPE_BIT => Cell::Blob(bytes),
        _ if binary => Cell::Blob(bytes),
        _ => Cell::Text(text()),
    })
}

/// `10:00:00.500000` and `10:00:00.5` are one `datetime` in Python: the fraction is written
/// with six digits, or not at all when it is zero.
fn fraction_trimmed(t: &str) -> String {
    match t.split_once('.') {
        Some((base, frac)) if frac.trim_end_matches('0').is_empty() => base.to_string(),
        Some((base, frac)) => format!("{base}.{:0<6}", frac),
        None => t.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_read_privilege_by_privilege() {
        assert_eq!(granted("GRANT USAGE ON *.* TO `r`@`%`"), vec!["USAGE"]);
        assert_eq!(
            granted("GRANT SELECT, INSERT ON `shop`.* TO `r`@`%`"),
            vec!["SELECT", "INSERT"]
        );
        assert_eq!(
            granted("GRANT `admin`@`%` TO `r`@`%`"),
            vec!["role `admin`@`%`"]
        );
    }

    #[test]
    fn text_values_decode_as_pymysql_compares_them() {
        let b = |s: &str| Value::Bytes(s.as_bytes().to_vec());
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_LONG, false, b("42")).unwrap(),
            Cell::Int(42)
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_NEWDECIMAL, false, b("2.50")).unwrap(),
            Cell::real(2.5)
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_NEWDECIMAL, false, b("0.10")).unwrap(),
            Cell::Decimal("0.1".into())
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_DOUBLE, false, b("0.1")).unwrap(),
            Cell::real(0.1)
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_DATE, false, b("2020-01-02")).unwrap(),
            Cell::Date("2020-01-02".into())
        );
        assert_eq!(
            decode(
                ColumnType::MYSQL_TYPE_DATETIME,
                false,
                b("2020-01-02 10:00:00.500")
            )
            .unwrap(),
            Cell::Timestamp("2020-01-02 10:00:00.500000".into())
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_BLOB, true, b("ab")).unwrap(),
            Cell::Blob(b"ab".to_vec())
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_BLOB, false, b("ab")).unwrap(),
            Cell::Text("ab".into())
        );
        assert_eq!(
            decode(ColumnType::MYSQL_TYPE_LONG, false, Value::NULL).unwrap(),
            Cell::Null
        );
    }
}
