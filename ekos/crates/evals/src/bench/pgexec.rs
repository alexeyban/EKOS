//! RFC 0271: a benchmark database on PostgreSQL — one schema of a server, read through a
//! read-only role.
//!
//! The `postgres` driver panics inside an async runtime (RFC 0243 §5), and `ekos eval bench run`
//! is async, so each database is served by its own thread that owns the client; calls are sent to
//! it as closures. The session is `search_path = <schema>`, `default_transaction_read_only = on`,
//! `TimeZone = UTC`, and every query runs under `statement_timeout`. A role that could write is
//! refused at connect time: the session setting can be undone by a statement, the role's missing
//! privilege cannot.
//!
//! Values are decoded to [`Cell`]s the way the official scorer's psycopg2 compares them (RFC 0271
//! §2.4): `bool` is an `int`, `float4` is the float its shortest text parses to, `numeric` is a
//! `Decimal` — equal to an `int` or `float` only when it is exactly that value — and dates and
//! times are never equal to text.

use super::sqlexec::{Cell, ExecError, Limits, Row};
use anyhow::{Result, anyhow};
use postgres::error::SqlState;
use postgres::types::{FromSql, Type};
use postgres::{Client, NoTls};
use std::sync::mpsc;
use std::time::Duration;

type Job = Box<dyn FnOnce(&mut Client) + Send>;

/// One schema of a PostgreSQL server, served by a dedicated thread.
pub struct PgDb {
    tx: mpsc::Sender<Job>,
    schema: String,
}

/// `"name"`, PostgreSQL's quoting.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl PgDb {
    /// Connects to `url` with `search_path` = `schema`, and checks the role cannot write there.
    pub fn connect(url: &str, schema: &str) -> Result<PgDb> {
        let config: postgres::Config = url
            .parse()
            .map_err(|e| anyhow!("the PostgreSQL URL does not parse: {e}"))?;
        let (tx, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let s = schema.to_string();
        std::thread::Builder::new()
            .name(format!("pg-{schema}"))
            .spawn(move || match open_session(&config, &s) {
                Ok(mut client) => {
                    let _ = ready_tx.send(Ok(()));
                    // Ends when the last sender (the `PgDb`) is dropped.
                    for job in rx {
                        job(&mut client);
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })?;
        ready_rx
            .recv()
            .map_err(|_| anyhow!("the PostgreSQL thread for {schema} stopped"))?
            .map_err(|e| anyhow!("PostgreSQL, schema {schema}: {e}"))?;
        Ok(PgDb {
            tx,
            schema: schema.to_string(),
        })
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// Runs `f` on the database thread and waits for its answer.
    fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (reply, answer) = mpsc::channel();
        self.tx
            .send(Box::new(move |c: &mut Client| {
                let _ = reply.send(f(c));
            }))
            .map_err(|_| "the PostgreSQL thread stopped".to_string())?;
        answer
            .recv()
            .map_err(|_| "the PostgreSQL thread stopped".to_string())
    }

    /// One statement, every row fetched, under `limits`.
    pub fn query(&self, sql: &str, limits: Limits) -> Result<Vec<Row>, ExecError> {
        let sql = sql.to_string();
        self.run(move |c| query_on(c, &sql, limits).map(|(_, rows)| rows))
            .map_err(ExecError::Sql)?
    }

    /// The first `max_rows` rows of one statement, with its column names, as text.
    pub fn preview(
        &self,
        sql: &str,
        max_rows: usize,
        timeout: Duration,
    ) -> Result<ekos_sql_dialect_sdk::probe::Preview, String> {
        use ekos_sql_dialect_sdk::RowLimit;
        use ekos_sql_dialect_sdk::guard::{single_select, wrap_rows};
        single_select(sql, &sqlparser::dialect::PostgreSqlDialect {})?;
        let wrapped = wrap_rows(sql, RowLimit::LimitOrFetch, max_rows + 1);
        let limits = Limits {
            timeout,
            max_rows: max_rows + 1,
        };
        let (columns, rows) = self
            .run(move |c| query_on(c, &wrapped, limits))?
            .map_err(error_text)?;
        let truncated = rows.len() > max_rows;
        Ok(ekos_sql_dialect_sdk::probe::Preview {
            columns,
            rows: rows
                .into_iter()
                .take(max_rows)
                .map(|r| r.into_iter().map(Cell::text).collect())
                .collect(),
            truncated,
        })
    }

    /// Base tables of the schema, by name.
    pub fn tables(&self) -> Result<Vec<String>> {
        let schema = self.schema.clone();
        let rows = self
            .run(move |c| {
                c.query(
                    "SELECT c.relname::text FROM pg_class c \
                     JOIN pg_namespace n ON n.oid = c.relnamespace \
                     WHERE n.nspname = $1 AND c.relkind IN ('r', 'p') ORDER BY c.relname",
                    &[&schema],
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows.iter().map(|r| r.get::<_, String>(0)).collect())
    }

    /// `(name, declared type, primary-key position)` per column of `table`, in column order.
    pub fn columns(&self, table: &str) -> Result<Vec<(String, String, i64)>> {
        let (schema, table) = (self.schema.clone(), table.to_string());
        let rows = self
            .run(move |c| {
                c.query(
                    // `indkey` is an int2vector, whose subscripts start at 0: the position
                    // comes from WITH ORDINALITY, never array_position.
                    "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod), \
                     COALESCE((SELECT k.n FROM unnest(i.indkey) WITH ORDINALITY AS k(att, n) \
                       WHERE k.att = a.attnum), 0)::bigint \
                     FROM pg_attribute a \
                     JOIN pg_class t ON t.oid = a.attrelid \
                     JOIN pg_namespace n ON n.oid = t.relnamespace \
                     LEFT JOIN pg_index i ON i.indrelid = t.oid AND i.indisprimary \
                     WHERE n.nspname = $1 AND t.relname = $2 AND a.attnum > 0 \
                     AND NOT a.attisdropped ORDER BY a.attnum",
                    &[&schema, &table],
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect())
    }

    /// `(column, referenced table, referenced column)` per foreign-key column of `table`.
    pub fn foreign_keys(&self, table: &str) -> Result<Vec<(String, String, Option<String>)>> {
        let (schema, table) = (self.schema.clone(), table.to_string());
        let rows = self
            .run(move |c| {
                c.query(
                    "SELECT a.attname::text, cf.relname::text, af.attname::text \
                     FROM pg_constraint k \
                     JOIN pg_class t ON t.oid = k.conrelid \
                     JOIN pg_namespace n ON n.oid = t.relnamespace \
                     JOIN pg_class cf ON cf.oid = k.confrelid \
                     CROSS JOIN LATERAL unnest(k.conkey, k.confkey) WITH ORDINALITY \
                       AS u(src, dst, ord) \
                     JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = u.src \
                     JOIN pg_attribute af ON af.attrelid = k.confrelid AND af.attnum = u.dst \
                     WHERE k.contype = 'f' AND n.nspname = $1 AND t.relname = $2 \
                     ORDER BY k.conname, u.ord",
                    &[&schema, &table],
                )
            })
            .map_err(|e| anyhow!(e))??;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), Some(r.get(2))))
            .collect())
    }
}

/// An error as the text a caller reports.
fn error_text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn open_session(config: &postgres::Config, schema: &str) -> Result<Client, String> {
    let mut c = config.connect(NoTls).map_err(error_text)?;
    let found = c
        .query_opt("SELECT 1 FROM pg_namespace WHERE nspname = $1", &[&schema])
        .map_err(error_text)?;
    if found.is_none() {
        return Err(format!(
            "the database has no schema {schema:?} — load the benchmark with one schema per \
             database (ekos-text2sql-bird: pg/load-minidev.sh)"
        ));
    }
    c.batch_execute(&format!(
        "SET search_path = {}; SET default_transaction_read_only = on; SET TimeZone = 'UTC'; \
         SET application_name = 'ekos-eval-bench'",
        quote_ident(schema)
    ))
    .map_err(error_text)?;
    let writable = write_privileges(&mut c, schema)?;
    if !writable.is_empty() {
        return Err(format!(
            "the role can write to schema {schema:?} ({}); connect as a role with SELECT only \
             (bird_reader)",
            writable.join(", ")
        ));
    }
    Ok(c)
}

/// What the session's role may change in `schema`; empty for a read-only role.
fn write_privileges(c: &mut Client, schema: &str) -> Result<Vec<String>, String> {
    let row = c
        .query_one(
            "SELECT has_schema_privilege(current_user, $1, 'CREATE'), \
             COALESCE(bool_or(has_table_privilege(current_user, t.oid, \
               'INSERT, UPDATE, DELETE, TRUNCATE')), false), \
             (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) \
             FROM pg_class t JOIN pg_namespace n ON n.oid = t.relnamespace \
             WHERE n.nspname = $1 AND t.relkind IN ('r', 'p')",
            &[&schema],
        )
        .map_err(error_text)?;
    let mut out = Vec::new();
    if row.get::<_, bool>(0) {
        out.push("CREATE on the schema".to_string());
    }
    if row.get::<_, bool>(1) {
        out.push("INSERT/UPDATE/DELETE/TRUNCATE on a table".to_string());
    }
    if row.get::<_, Option<bool>>(2).unwrap_or(false) {
        out.push("superuser".to_string());
    }
    Ok(out)
}

/// Runs one statement under `limits` and decodes every row.
fn query_on(
    c: &mut Client,
    sql: &str,
    limits: Limits,
) -> Result<(Vec<String>, Vec<Row>), ExecError> {
    let ms = limits.timeout.as_millis().clamp(1, i32::MAX as u128);
    c.batch_execute(&format!("SET statement_timeout = {ms}"))
        .map_err(exec_error)?;
    let stmt = c.prepare(sql).map_err(exec_error)?;
    let columns: Vec<String> = stmt
        .columns()
        .iter()
        .map(|c| c.name().to_string())
        .collect();
    let types: Vec<Type> = stmt.columns().iter().map(|c| c.type_().clone()).collect();
    let rows = c.query(&stmt, &[]).map_err(exec_error)?;
    if rows.len() > limits.max_rows {
        return Err(ExecError::TooManyRows);
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut cells = Vec::with_capacity(types.len());
        for (i, ty) in types.iter().enumerate() {
            let raw: Raw<'_> = row.try_get(i).map_err(|e| ExecError::Sql(e.to_string()))?;
            cells.push(decode(ty, raw.0).map_err(ExecError::Sql)?);
        }
        out.push(cells);
    }
    Ok((columns, out))
}

/// The server's message, as a model or a person needs it: severity, text, and the hint.
fn exec_error(e: postgres::Error) -> ExecError {
    if e.code() == Some(&SqlState::QUERY_CANCELED) {
        return ExecError::Timeout;
    }
    match e.as_db_error() {
        Some(db) => {
            let mut text = format!("{}: {}", db.severity(), db.message());
            if let Some(hint) = db.hint() {
                text.push_str(&format!(" (HINT: {hint})"));
            }
            ExecError::Sql(text)
        }
        None => ExecError::Sql(e.to_string()),
    }
}

/// A value's bytes in binary format, whatever its type; `None` for NULL.
struct Raw<'a>(Option<&'a [u8]>);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Raw(Some(raw)))
    }
    fn from_sql_null(_: &Type) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Raw(None))
    }
    fn accepts(_: &Type) -> bool {
        true
    }
}

fn be<const N: usize>(raw: &[u8]) -> Result<[u8; N], String> {
    raw.get(..N)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| "a value shorter than its type".to_string())
}

/// One binary value → the cell psycopg2's value would be equal to.
pub fn decode(ty: &Type, raw: Option<&[u8]>) -> Result<Cell, String> {
    let Some(raw) = raw else {
        return Ok(Cell::Null);
    };
    Ok(match *ty {
        Type::BOOL => Cell::Int(i64::from(raw.first().copied().unwrap_or(0) != 0)),
        Type::INT2 => Cell::Int(i16::from_be_bytes(be(raw)?).into()),
        Type::INT4 => Cell::Int(i32::from_be_bytes(be(raw)?).into()),
        Type::INT8 => Cell::Int(i64::from_be_bytes(be(raw)?)),
        Type::OID => Cell::Int(u32::from_be_bytes(be(raw)?).into()),
        Type::FLOAT4 => Cell::real(float4_as_python(f32::from_be_bytes(be(raw)?))),
        Type::FLOAT8 => Cell::real(f64::from_be_bytes(be(raw)?)),
        Type::NUMERIC => decimal_cell(&numeric_text(raw)?),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => {
            Cell::Text(String::from_utf8_lossy(raw).into_owned())
        }
        Type::BYTEA => Cell::Blob(raw.to_vec()),
        Type::DATE => Cell::Date(date_text(i32::from_be_bytes(be(raw)?))),
        Type::TIME => Cell::Time(time_text(i64::from_be_bytes(be(raw)?))),
        Type::TIMESTAMP => Cell::Timestamp(timestamp_text(i64::from_be_bytes(be(raw)?))),
        Type::TIMESTAMPTZ => Cell::Timestamp(format!(
            "{}+00:00",
            timestamp_text(i64::from_be_bytes(be(raw)?))
        )),
        ref other => return Err(format!("cannot compare a value of type {other}")),
    })
}

/// psycopg2 reads `float4` as text: PostgreSQL prints the shortest text that reads back as the
/// same `float4`, and Python parses that text as a double. Rust's `f32` `Display` is that same
/// shortest text.
pub fn float4_as_python(f: f32) -> f64 {
    f.to_string().parse::<f64>().unwrap_or(f64::from(f))
}

/// The binary `numeric` format: digit count, weight, sign, display scale, base-10000 digits.
/// Returns the normalised decimal text (no leading zeros, no trailing fractional zeros, no `-0`)
/// or `NaN` / `Infinity` / `-Infinity`.
pub fn numeric_text(raw: &[u8]) -> Result<String, String> {
    let word = |i: usize| -> Result<u16, String> { Ok(u16::from_be_bytes(be(&raw[i..])?)) };
    if raw.len() < 8 {
        return Err("a numeric value shorter than its header".into());
    }
    let ndigits = word(0)? as usize;
    let weight = word(2)? as i16 as i64;
    let sign = word(4)?;
    match sign {
        0xC000 => return Ok("NaN".into()),
        0xD000 => return Ok("Infinity".into()),
        0xF000 => return Ok("-Infinity".into()),
        _ => {}
    }
    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        digits.push(word(8 + 2 * i)?);
    }
    // Base-10000 group at position i stands for 10000^(weight - i).
    let mut int_part = String::new();
    let mut frac_part = String::new();
    let last_power = weight.min(-1).min(weight - ndigits as i64 + 1);
    for p in (last_power..=weight.max(0)).rev() {
        let i = weight - p;
        let g = if i >= 0 && (i as usize) < digits.len() {
            digits[i as usize]
        } else {
            0
        };
        if p >= 0 {
            int_part.push_str(&format!("{g:04}"));
        } else {
            frac_part.push_str(&format!("{g:04}"));
        }
    }
    let int_part = int_part.trim_start_matches('0');
    let frac_part = frac_part.trim_end_matches('0');
    let int_part = if int_part.is_empty() { "0" } else { int_part };
    let mut text = int_part.to_string();
    if !frac_part.is_empty() {
        text.push('.');
        text.push_str(frac_part);
    }
    if sign == 0x4000 && text != "0" {
        text.insert(0, '-');
    }
    Ok(text)
}

/// Decimal text as a server prints it (`2.50`, `-0.00`, `007`) → the normal form
/// [`decimal_cell`] reads: no leading zeros, no trailing fractional zeros, no `-0`.
pub fn normalise_decimal(text: &str) -> String {
    let t = text.trim();
    let (neg, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (int_part, frac_part) = body.split_once('.').unwrap_or((body, ""));
    let int_part = int_part.trim_start_matches('0');
    let frac_part = frac_part.trim_end_matches('0');
    let mut out = if int_part.is_empty() {
        "0".to_string()
    } else {
        int_part.to_string()
    };
    if !frac_part.is_empty() {
        out.push('.');
        out.push_str(frac_part);
    }
    if neg && out != "0" {
        out.insert(0, '-');
    }
    out
}

/// A `Decimal` as Python compares it: equal to an `int` when integral, to a `float` when it is
/// exactly a binary fraction a double holds, else only to an equal `Decimal`.
pub fn decimal_cell(text: &str) -> Cell {
    let (neg, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (int_part, frac_part) = body.split_once('.').unwrap_or((body, ""));
    let not_digit = |c: char| !c.is_ascii_digit();
    if int_part.contains(not_digit) || frac_part.contains(not_digit) {
        return Cell::Decimal(text.to_string());
    }
    let sign = if neg { -1 } else { 1 };
    if frac_part.is_empty() {
        return match int_part.parse::<i64>() {
            Ok(v) => Cell::Int(sign * v),
            Err(_) => Cell::Decimal(text.to_string()),
        };
    }
    // value = n / 10^k = (n / 5^k) / 2^k: a binary fraction exactly when 5^k divides n.
    let k = frac_part.len() as u32;
    let Ok(n) = format!("{int_part}{frac_part}").parse::<u128>() else {
        return Cell::Decimal(text.to_string());
    };
    let Some(five_k) = 5u128.checked_pow(k) else {
        return Cell::Decimal(text.to_string());
    };
    if n % five_k != 0 || k > 1000 {
        return Cell::Decimal(text.to_string());
    }
    let m = n / five_k;
    if m >= 1u128 << 53 {
        return Cell::Decimal(text.to_string());
    }
    let v = (m as f64) / 2f64.powi(k as i32);
    Cell::real(if neg { -v } else { v })
}

const POSTGRES_EPOCH_DAYS: i64 = 10_957; // 2000-01-01 − 1970-01-01

fn date_text(days: i32) -> String {
    match days {
        i32::MAX => "infinity".into(),
        i32::MIN => "-infinity".into(),
        d => chrono::DateTime::from_timestamp((POSTGRES_EPOCH_DAYS + i64::from(d)) * 86_400, 0)
            .map(|t| t.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| format!("date {d}")),
    }
}

fn time_text(micros: i64) -> String {
    let secs = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let base = format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    );
    if frac == 0 {
        base
    } else {
        format!("{base}.{frac:06}")
    }
}

fn timestamp_text(micros: i64) -> String {
    match micros {
        i64::MAX => "infinity".into(),
        i64::MIN => "-infinity".into(),
        m => {
            let unix = m + POSTGRES_EPOCH_DAYS * 86_400 * 1_000_000;
            let secs = unix.div_euclid(1_000_000);
            let frac = unix.rem_euclid(1_000_000);
            let Some(t) = chrono::DateTime::from_timestamp(secs, 0) else {
                return format!("timestamp {m}");
            };
            let base = t.format("%Y-%m-%d %H:%M:%S").to_string();
            if frac == 0 {
                base
            } else {
                format!("{base}.{frac:06}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The binary form of a numeric written as base-10000 groups.
    fn numeric(weight: i16, sign: u16, dscale: u16, groups: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((groups.len() as u16).to_be_bytes());
        out.extend(weight.to_be_bytes());
        out.extend(sign.to_be_bytes());
        out.extend(dscale.to_be_bytes());
        for g in groups {
            out.extend(g.to_be_bytes());
        }
        out
    }

    #[test]
    fn numeric_text_reads_the_binary_format() {
        assert_eq!(
            numeric_text(&numeric(0, 0, 2, &[12, 3400])).unwrap(),
            "12.34"
        );
        assert_eq!(numeric_text(&numeric(1, 0, 0, &[1, 0])).unwrap(), "10000");
        assert_eq!(numeric_text(&numeric(-1, 0, 4, &[1])).unwrap(), "0.0001");
        assert_eq!(
            numeric_text(&numeric(-2, 0, 8, &[5])).unwrap(),
            "0.00000005"
        );
        assert_eq!(
            numeric_text(&numeric(0, 0x4000, 1, &[3, 5000])).unwrap(),
            "-3.5"
        );
        assert_eq!(numeric_text(&numeric(0, 0, 0, &[])).unwrap(), "0");
        assert_eq!(numeric_text(&numeric(0, 0x4000, 2, &[])).unwrap(), "0");
        assert_eq!(numeric_text(&numeric(0, 0xC000, 0, &[])).unwrap(), "NaN");
        // 1.50 is stored with display scale 2; the text is normalised.
        assert_eq!(numeric_text(&numeric(0, 0, 2, &[1, 5000])).unwrap(), "1.5");
    }

    #[test]
    fn a_decimal_equals_what_python_says_it_equals() {
        // Decimal('5') == 5 and Decimal('5.0') == 5.
        assert_eq!(decimal_cell("5"), Cell::Int(5));
        assert_eq!(decimal_cell("-12"), Cell::Int(-12));
        // Decimal('2.5') == 2.5: exactly a binary fraction.
        assert_eq!(decimal_cell("2.5"), Cell::real(2.5));
        assert_eq!(decimal_cell("-0.375"), Cell::real(-0.375));
        // Decimal('0.1') != 0.1: not a binary fraction, stays a Decimal.
        assert_eq!(decimal_cell("0.1"), Cell::Decimal("0.1".into()));
        assert_ne!(decimal_cell("0.1"), Cell::real(0.1));
        assert_eq!(decimal_cell("33.333333"), Cell::Decimal("33.333333".into()));
    }

    #[test]
    fn decimal_text_is_normalised() {
        assert_eq!(normalise_decimal("2.50"), "2.5");
        assert_eq!(normalise_decimal("-0.00"), "0");
        assert_eq!(normalise_decimal("007"), "7");
        assert_eq!(normalise_decimal("-0.10"), "-0.1");
    }

    #[test]
    fn float4_is_the_double_its_shortest_text_reads_as() {
        assert_eq!(float4_as_python(0.1f32), 0.1f64);
        assert_eq!(float4_as_python(2.5f32), 2.5f64);
        assert_ne!(f64::from(0.1f32), 0.1f64);
    }

    #[test]
    fn dates_and_times_are_iso_text() {
        assert_eq!(date_text(0), "2000-01-01");
        assert_eq!(date_text(-1), "1999-12-31");
        assert_eq!(timestamp_text(0), "2000-01-01 00:00:00");
        assert_eq!(timestamp_text(1_500_000), "2000-01-01 00:00:01.500000");
        assert_eq!(time_text(3_723_000_000), "01:02:03");
        let date = decode(&Type::DATE, Some(&0i32.to_be_bytes())).unwrap();
        assert_eq!(date, Cell::Date("2000-01-01".into()));
        assert_ne!(date, Cell::Text("2000-01-01".into()));
        let tz = decode(&Type::TIMESTAMPTZ, Some(&0i64.to_be_bytes())).unwrap();
        let naive = decode(&Type::TIMESTAMP, Some(&0i64.to_be_bytes())).unwrap();
        assert_ne!(tz, naive, "an aware datetime never equals a naive one");
    }

    #[test]
    fn bool_is_an_int_and_null_is_null() {
        assert_eq!(decode(&Type::BOOL, Some(&[1])).unwrap(), Cell::Int(1));
        assert_eq!(decode(&Type::BOOL, None).unwrap(), Cell::Null);
        assert!(decode(&Type::INTERVAL, Some(&[0; 16])).is_err());
    }
}
