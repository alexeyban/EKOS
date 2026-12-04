//! RFC 0274 §2.5 — the BIRD-CRITIC sandbox on PostgreSQL.
//!
//! The second writable PostgreSQL session in EKOS (RFC 0164's `PgSandbox` is the first). It holds
//! benchmark data only, and nothing it runs lasts:
//!
//! - it connects to `<db>_ekos_sandbox` only, on a server that has BIRD's `<db>_template`
//!   marked as a template (a BIRD-CRITIC evaluation server) — anything else is refused;
//! - every run is one transaction that is rolled back, also when a statement fails, then
//!   `DISCARD ALL`;
//! - a statement that would end or escape the transaction ([`super::critic::refusal`]) is not run.
//!
//! The `postgres` driver panics inside an async runtime, so each database is served by a thread
//! that owns its client (RFC 0271's `PgDb` pattern).

use super::critic::{Sandbox, SandboxRun, StmtOutcome, is_measured_dml, refusal, split_statements};
use anyhow::{Result, anyhow, bail};
use postgres::{Client, NoTls, SimpleQueryMessage};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc;

type Job = Box<dyn FnOnce(&mut Client) + Send>;
/// A result set being read: columns, the rows kept, the row count.
type ResultSet = (Vec<String>, Vec<Vec<Option<String>>>, u64);

/// The suffix of the working copy a database's sandbox connects to.
pub const SANDBOX_SUFFIX: &str = "_ekos_sandbox";
/// Rows kept per result set.
const KEEP_ROWS: usize = 10;

/// `"name"`.
fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A BIRD database name: lower-case letters, digits and `_` only (they become identifiers).
fn check_db_id(db_id: &str) -> Result<()> {
    if db_id.is_empty()
        || !db_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        bail!("{db_id:?} is not a BIRD database name");
    }
    Ok(())
}

/// One connection per database, opened on first use.
pub struct PgSandbox {
    url: postgres::Config,
    dbs: Mutex<BTreeMap<String, mpsc::Sender<Job>>>,
}

impl PgSandbox {
    /// `url` names the evaluation server (any database; the sandbox picks its own per task).
    pub fn new(url: &str) -> Result<PgSandbox> {
        let url: postgres::Config = url
            .parse()
            .map_err(|e| anyhow!("the PostgreSQL URL does not parse: {e}"))?;
        Ok(PgSandbox {
            url,
            dbs: Mutex::new(BTreeMap::new()),
        })
    }

    /// Creates `<db>_ekos_sandbox` from `<db>_template` for each database that has none yet.
    /// Returns the copies created.
    pub fn create_copies(&self, db_ids: &[String]) -> Result<Vec<String>> {
        let mut cfg = self.url.clone();
        cfg.dbname("postgres");
        let ids: Vec<String> = db_ids.to_vec();
        on_thread(cfg, move |c| {
            let mut made = Vec::new();
            for db in &ids {
                check_db_id(db)?;
                let template = format!("{db}_template");
                let copy = format!("{db}{SANDBOX_SUFFIX}");
                if !is_template(c, &template)? {
                    bail!(
                        "the server has no template database {template}: is this BIRD-CRITIC's \
                         evaluation server, fully loaded?"
                    );
                }
                let exists = !c
                    .query("SELECT 1 FROM pg_database WHERE datname = $1", &[&copy])?
                    .is_empty();
                if !exists {
                    c.batch_execute(&format!(
                        "CREATE DATABASE {} TEMPLATE {}",
                        quote_ident(&copy),
                        quote_ident(&template)
                    ))?;
                    made.push(copy);
                }
            }
            Ok(made)
        })
    }

    /// The sender for a database's thread, connecting on first use.
    fn sender(&self, db_id: &str) -> Result<mpsc::Sender<Job>> {
        let mut dbs = self
            .dbs
            .lock()
            .map_err(|_| anyhow!("sandbox lock poisoned"))?;
        if let Some(tx) = dbs.get(db_id) {
            return Ok(tx.clone());
        }
        check_db_id(db_id)?;
        let mut cfg = self.url.clone();
        cfg.dbname(&format!("{db_id}{SANDBOX_SUFFIX}"))
            .application_name("ekos-bird-critic-sandbox");
        let (tx, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let db = db_id.to_string();
        std::thread::Builder::new()
            .name(format!("critic-{db_id}"))
            .spawn(move || match open(&cfg, &db) {
                Ok(mut client) => {
                    let _ = ready_tx.send(Ok(()));
                    for job in rx {
                        job(&mut client);
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            })?;
        ready_rx
            .recv()
            .map_err(|_| anyhow!("the sandbox thread for {db_id} stopped"))?
            .map_err(|e| anyhow!("sandbox {db_id}: {e}"))?;
        dbs.insert(db_id.to_string(), tx.clone());
        Ok(tx)
    }

    fn call<T: Send + 'static>(
        &self,
        db_id: &str,
        f: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> Result<T> {
        let tx = self.sender(db_id)?;
        let (reply, answer) = mpsc::channel();
        tx.send(Box::new(move |c| {
            let _ = reply.send(f(c));
        }))
        .map_err(|_| anyhow!("the sandbox thread for {db_id} stopped"))?;
        answer
            .recv()
            .map_err(|_| anyhow!("the sandbox thread for {db_id} stopped"))
    }
}

/// Runs `f` with a client of its own on a fresh thread (for one-off administrative work).
fn on_thread<T: Send + 'static>(
    cfg: postgres::Config,
    f: impl FnOnce(&mut Client) -> Result<T> + Send + 'static,
) -> Result<T> {
    std::thread::spawn(move || {
        let mut c = cfg.connect(NoTls)?;
        f(&mut c)
    })
    .join()
    .map_err(|_| anyhow!("the PostgreSQL thread panicked"))?
}

fn is_template(c: &mut Client, name: &str) -> Result<bool> {
    Ok(!c
        .query(
            "SELECT 1 FROM pg_database WHERE datname = $1 AND datistemplate",
            &[&name],
        )?
        .is_empty())
}

/// Connects and checks this is a sandbox copy on a BIRD-CRITIC evaluation server (RFC §2.5).
fn open(cfg: &postgres::Config, db_id: &str) -> Result<Client> {
    let mut c = cfg.connect(NoTls)?;
    let current: String = c.query_one("SELECT current_database()", &[])?.get(0);
    let expected = format!("{db_id}{SANDBOX_SUFFIX}");
    if current != expected {
        bail!("connected to {current}, not the sandbox copy {expected}");
    }
    if !is_template(&mut c, &format!("{db_id}_template"))? {
        bail!(
            "the server has no template database {db_id}_template: the sandbox runs only on \
             BIRD-CRITIC's evaluation server"
        );
    }
    Ok(c)
}

fn describe(e: &postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => {
            let mut s = db.message().to_string();
            if let Some(d) = db.detail() {
                s.push_str(&format!(" ({d})"));
            }
            if let Some(h) = db.hint() {
                s.push_str(&format!(" Hint: {h}"));
            }
            s
        }
        None => e.to_string(),
    }
}

/// The first statement of `sql` a sandbox must not run, and why.
fn refused(sql: &str) -> Option<String> {
    split_statements(sql).iter().find_map(|s| {
        refusal(s).map(|r| {
            format!(
                "{r}: {}",
                s.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
            )
        })
    })
}

/// One entry: the simple-query protocol, so an entry holding several statements runs as
/// psycopg2's `execute` runs it; the outcome is its last result set, or the rows its last
/// command touched.
fn run_entry(c: &mut Client, sql: &str) -> StmtOutcome {
    if let Some(reason) = refused(sql) {
        return StmtOutcome::Refused { reason };
    }
    match c.simple_query(sql) {
        Err(e) => StmtOutcome::Error {
            message: describe(&e),
        },
        Ok(msgs) => {
            let mut last = StmtOutcome::Done { affected: 0 };
            let mut cur: Option<ResultSet> = None;
            for m in msgs {
                match m {
                    SimpleQueryMessage::RowDescription(cols) => {
                        cur = Some((
                            cols.iter().map(|c| c.name().to_string()).collect(),
                            Vec::new(),
                            0,
                        ));
                    }
                    SimpleQueryMessage::Row(row) => {
                        let entry = cur.get_or_insert_with(|| {
                            (
                                row.columns().iter().map(|c| c.name().to_string()).collect(),
                                Vec::new(),
                                0,
                            )
                        });
                        entry.2 += 1;
                        if entry.1.len() < KEEP_ROWS {
                            entry.1.push(
                                (0..row.len())
                                    .map(|i| row.get(i).map(str::to_string))
                                    .collect(),
                            );
                        }
                    }
                    SimpleQueryMessage::CommandComplete(n) => {
                        last = match cur.take() {
                            Some((columns, rows, total)) => StmtOutcome::Rows {
                                columns,
                                rows,
                                total,
                            },
                            None => StmtOutcome::Done { affected: n },
                        };
                    }
                    _ => {}
                }
            }
            last
        }
    }
}

/// `BEGIN`, the work, then always `ROLLBACK` and `DISCARD ALL`.
fn in_rolled_back_tx<T>(c: &mut Client, work: impl FnOnce(&mut Client) -> T) -> Result<T, String> {
    c.batch_execute(
        "BEGIN; SET LOCAL statement_timeout = '30s'; SET LOCAL lock_timeout = '5s'; \
         SET LOCAL idle_in_transaction_session_timeout = '60s'",
    )
    .map_err(|e| describe(&e))?;
    let out = work(c);
    // A failed statement leaves the transaction aborted; ROLLBACK ends it either way.
    c.batch_execute("ROLLBACK").map_err(|e| describe(&e))?;
    c.batch_execute("DISCARD ALL").map_err(|e| describe(&e))?;
    Ok(out)
}

/// Runs the setup; `Err` names the first entry that failed.
fn setup(c: &mut Client, setup: &[String]) -> Result<(), String> {
    for s in setup {
        match run_entry(c, s) {
            StmtOutcome::Error { message } => return Err(message),
            StmtOutcome::Refused { reason } => return Err(format!("not run: {reason}")),
            _ => {}
        }
    }
    Ok(())
}

impl Sandbox for PgSandbox {
    fn run(&self, db_id: &str, setup_sql: &[String], statements: &[String]) -> SandboxRun {
        let setup_sql = setup_sql.to_vec();
        let stmts = statements.to_vec();
        let n = stmts.len();
        let r = self.call(db_id, move |c| {
            in_rolled_back_tx(c, |c| {
                if let Err(e) = setup(c, &setup_sql) {
                    return SandboxRun {
                        setup_error: Some(e),
                        statements: vec![StmtOutcome::Skipped; stmts.len()],
                    };
                }
                let mut out = Vec::new();
                let mut failed = false;
                for s in &stmts {
                    if failed {
                        out.push(StmtOutcome::Skipped);
                        continue;
                    }
                    let o = run_entry(c, s);
                    failed = o.is_error();
                    out.push(o);
                }
                SandboxRun {
                    setup_error: None,
                    statements: out,
                }
            })
        });
        match r {
            Ok(Ok(run)) => run,
            Ok(Err(e)) => sandbox_failure(n, e),
            Err(e) => sandbox_failure(n, e.to_string()),
        }
    }

    fn plan_cost(
        &self,
        db_id: &str,
        setup_sql: &[String],
        statements: &[String],
    ) -> Result<f64, String> {
        let setup_sql = setup_sql.to_vec();
        let stmts = statements.to_vec();
        self.call(db_id, move |c| {
            in_rolled_back_tx(c, |c| {
                setup(c, &setup_sql)?;
                let mut total = 0.0;
                for s in &stmts {
                    if let Some(reason) = refused(s) {
                        return Err(format!("not run: {reason}"));
                    }
                    if !is_measured_dml(s) {
                        if let StmtOutcome::Error { message } = run_entry(c, s) {
                            return Err(message);
                        }
                        continue;
                    }
                    let rows = c
                        .simple_query(&format!("EXPLAIN (FORMAT JSON) {s}"))
                        .map_err(|e| describe(&e))?;
                    let plan = rows.iter().find_map(|m| match m {
                        SimpleQueryMessage::Row(r) => r.get(0).map(str::to_string),
                        _ => None,
                    });
                    let v: serde_json::Value = plan
                        .as_deref()
                        .and_then(|p| serde_json::from_str(p).ok())
                        .ok_or("EXPLAIN returned no plan")?;
                    total += v[0]["Plan"]["Total Cost"].as_f64().unwrap_or(0.0);
                }
                Ok(total)
            })?
        })
        .map_err(|e| format!("{e:#}"))?
    }
}

fn sandbox_failure(n: usize, e: String) -> SandboxRun {
    SandboxRun {
        setup_error: Some(format!("the sandbox failed: {e}")),
        statements: vec![StmtOutcome::Skipped; n],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_names_that_could_break_an_identifier_are_refused() {
        assert!(check_db_id("financial").is_ok());
        assert!(check_db_id("formula_1").is_ok());
        for bad in ["", "Financial", "a\"b", "a;b", "a b"] {
            assert!(check_db_id(bad).is_err(), "{bad}");
        }
    }

    /// A database of its own made into a template, as BIRD's server has them, so the sandbox
    /// runs end to end without BIRD's data. Needs a superuser URL in
    /// `EKOS_BIRD_CRITIC_ADMIN_URL` (CI's coverage job has a PostgreSQL service for it).
    #[test]
    fn fixture_sandbox_runs_rolls_back_refuses_and_prices() {
        let Ok(url) = std::env::var("EKOS_BIRD_CRITIC_ADMIN_URL") else {
            return;
        };
        let db = "ekosfx";
        let admin: postgres::Config = url.parse().unwrap();
        let mut a = admin.clone();
        a.dbname("postgres");
        on_thread(a.clone(), move |c| {
            for d in ["ekosfx_ekos_sandbox", "ekosfx_template"] {
                c.batch_execute(&format!(
                    "UPDATE pg_database SET datistemplate = false WHERE datname = '{d}'"
                ))?;
                c.batch_execute(&format!("DROP DATABASE IF EXISTS {d}"))?;
            }
            c.batch_execute("CREATE DATABASE ekosfx_template")?;
            Ok(())
        })
        .unwrap();
        let mut t = admin.clone();
        t.dbname("ekosfx_template");
        on_thread(t, |c| {
            c.batch_execute(
                "CREATE TABLE loan (id int PRIMARY KEY, amount int, note text);
                 INSERT INTO loan SELECT g, g * 10, NULL FROM generate_series(1, 50) g;",
            )?;
            Ok(())
        })
        .unwrap();
        on_thread(a.clone(), |c| {
            c.batch_execute(
                "UPDATE pg_database SET datistemplate = true WHERE datname = 'ekosfx_template'",
            )?;
            Ok(())
        })
        .unwrap();

        let sb = PgSandbox::new(&url).unwrap();
        // Before the copy exists, the sandbox refuses to connect.
        assert!(sb.run(db, &[], &["SELECT 1".into()]).setup_error.is_some());
        let sb = PgSandbox::new(&url).unwrap();
        assert_eq!(
            sb.create_copies(&[db.to_string()]).unwrap(),
            vec!["ekosfx_ekos_sandbox".to_string()]
        );
        assert!(sb.create_copies(&[db.to_string()]).unwrap().is_empty());
        assert!(sb.create_copies(&["nosuchdb".to_string()]).is_err());

        let run = sb.run(
            db,
            &["CREATE TABLE extra (a int)".into()],
            &[
                "SELECT id, note FROM loan ORDER BY id".into(),
                "DELETE FROM loan WHERE id > 10".into(),
                "INSERT INTO extra VALUES (1); SELECT count(*) FROM loan".into(),
                "VACUUM loan".into(),
                "SELECT no_such_column FROM loan".into(),
                "SELECT 1".into(),
            ],
        );
        assert_eq!(run.setup_error, None);
        match &run.statements[0] {
            StmtOutcome::Rows {
                columns,
                rows,
                total,
            } => {
                assert_eq!(columns, &["id", "note"]);
                assert_eq!(rows.len(), KEEP_ROWS);
                assert_eq!(rows[0], vec![Some("1".to_string()), None]);
                assert_eq!(*total, 50);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(run.statements[1], StmtOutcome::Done { affected: 40 });
        assert!(
            matches!(&run.statements[2], StmtOutcome::Rows { rows, .. } if rows[0][0].as_deref() == Some("10"))
        );
        assert!(matches!(run.statements[3], StmtOutcome::Refused { .. }));
        assert!(run.statements[4].is_error());
        assert_eq!(run.statements[5], StmtOutcome::Skipped);
        assert_eq!(run.first_error().map(|e| e.0), Some(4));

        // Everything was rolled back.
        let after = sb.run(
            db,
            &[],
            &[
                "SELECT count(*) FROM loan".into(),
                "SELECT * FROM extra".into(),
            ],
        );
        assert!(
            matches!(&after.statements[0], StmtOutcome::Rows { rows, .. } if rows[0][0].as_deref() == Some("50"))
        );
        assert!(after.statements[1].is_error());

        // A failing or refused setup stops the run.
        let bad = sb.run(db, &["SELECT nope".into()], &["SELECT 1".into()]);
        assert!(bad.setup_error.is_some());
        assert_eq!(bad.statements, vec![StmtOutcome::Skipped]);
        let refused_setup = sb.run(db, &["COMMIT".into()], &["SELECT 1".into()]);
        assert!(refused_setup.setup_error.unwrap().contains("not run"));

        let cost = sb
            .plan_cost(
                db,
                &[],
                &[
                    "CREATE INDEX i ON loan (amount)".into(),
                    "SELECT * FROM loan WHERE amount = 30".into(),
                ],
            )
            .unwrap();
        assert!(cost > 0.0);
        assert!(sb.plan_cost(db, &[], &["COMMIT".into()]).is_err());
        assert!(sb.plan_cost(db, &[], &["SELECT nope".into()]).is_err());
        assert!(sb.plan_cost(db, &[], &["CREATE TABLE x (".into()]).is_err());
        assert!(
            sb.plan_cost(db, &["SELECT nope".into()], &["SELECT 1".into()])
                .is_err()
        );

        drop(sb);
        on_thread(a, |c| {
            // One statement per call: DROP DATABASE refuses an implicit transaction block.
            for sql in [
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname IN \
                 ('ekosfx_ekos_sandbox', 'ekosfx_template') AND pid <> pg_backend_pid()",
                "UPDATE pg_database SET datistemplate = false WHERE datname = 'ekosfx_template'",
                "DROP DATABASE IF EXISTS ekosfx_ekos_sandbox",
                "DROP DATABASE IF EXISTS ekosfx_template",
            ] {
                c.batch_execute(sql)?;
            }
            Ok(())
        })
        .unwrap();
    }

    /// RFC §4, live: `EKOS_BIRD_CRITIC_LIVE=1` with `EKOS_BIRD_CRITIC_URL` naming the compose
    /// server, after `ekos eval critic prepare --server` made the copies.
    #[test]
    fn live_writes_are_rolled_back_and_escapes_refused() {
        if std::env::var("EKOS_BIRD_CRITIC_LIVE").as_deref() != Ok("1") {
            return;
        }
        let url = std::env::var("EKOS_BIRD_CRITIC_URL").expect("EKOS_BIRD_CRITIC_URL");
        let sb = PgSandbox::new(&url).unwrap();
        let db = "financial";
        let count = |sb: &PgSandbox| match &sb
            .run(db, &[], &["SELECT count(*) FROM loan".into()])
            .statements[0]
        {
            StmtOutcome::Rows { rows, .. } => rows[0][0].clone().unwrap(),
            other => panic!("{other:?}"),
        };
        let before = count(&sb);
        let run = sb.run(
            db,
            &["CREATE TABLE ekos_probe (a int)".into()],
            &[
                "DELETE FROM loan".into(),
                "INSERT INTO ekos_probe VALUES (1)".into(),
                "COMMIT".into(),
                "SELECT count(*) FROM loan".into(),
            ],
        );
        assert_eq!(run.setup_error, None);
        assert!(matches!(run.statements[0], StmtOutcome::Done { affected } if affected > 0));
        assert!(matches!(run.statements[2], StmtOutcome::Refused { .. }));
        assert!(
            matches!(&run.statements[3], StmtOutcome::Rows { rows, .. } if rows[0][0].as_deref() == Some("0"))
        );
        assert_eq!(count(&sb), before);
        let gone = sb.run(db, &[], &["SELECT * FROM ekos_probe".into()]);
        assert!(gone.statements[0].is_error());
        // A COMMIT inside a DO block cannot end the outer transaction.
        let r = sb.run(
            db,
            &[],
            &["DO $$ BEGIN DELETE FROM loan; COMMIT; END $$".into()],
        );
        assert!(r.statements[0].is_error(), "{r:?}");
        assert_eq!(count(&sb), before);
        let cost = sb
            .plan_cost(db, &[], &["SELECT * FROM loan".into()])
            .unwrap();
        assert!(cost > 0.0);
        // The template itself is never a sandbox target.
        let mut cfg: postgres::Config = url.parse().unwrap();
        cfg.dbname("financial_template");
        assert!(open(&cfg, db).is_err());
    }
}
