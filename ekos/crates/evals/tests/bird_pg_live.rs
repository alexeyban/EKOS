//! RFC 0271 live suite: a benchmark database on PostgreSQL. Runs only with
//! `EKOS_BIRD_PG_ADMIN_URL` set to a superuser connection (e.g.
//! `postgresql://postgres:secret@127.0.0.1:55450/postgres`); it creates one schema and one
//! read-only role, and drops both at the end.

use ekos_evals::bench::context::{Profile, SchemaInfo, ValueIndex, raw_ddl};
use ekos_evals::bench::sqlexec::{Cell, Db, Dialect, ExecError, Limits, ex};
use ekos_sqlgen::probe::Probe;
use std::time::Duration;

const READER: &str = "ekos_live_reader";
const PASSWORD: &str = "ekos_live_reader";

struct Fixture {
    admin: postgres::Client,
    schema: String,
    reader_url: String,
    admin_url: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.admin.batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {} CASCADE; DROP ROLE IF EXISTS {READER};",
            self.schema
        ));
    }
}

fn fixture() -> Option<Fixture> {
    let admin_url = std::env::var("EKOS_BIRD_PG_ADMIN_URL").ok()?;
    let config: postgres::Config = admin_url.parse().expect("admin URL");
    let mut admin = config.connect(postgres::NoTls).expect("admin connects");
    let schema = format!("ekos_live_{}", std::process::id());
    admin
        .batch_execute(&format!(
            "DROP ROLE IF EXISTS {READER};
             CREATE ROLE {READER} LOGIN PASSWORD '{PASSWORD}';
             CREATE SCHEMA {schema};
             CREATE TABLE {schema}.customer (id integer PRIMARY KEY, name text, segment text,
                 height integer, joined date, seen timestamptz);
             CREATE TABLE {schema}.\"order\" (order_id integer PRIMARY KEY,
                 customer_id integer REFERENCES {schema}.customer (id),
                 amount numeric(10,2), ratio real, paid boolean, tags text);
             INSERT INTO {schema}.customer VALUES
                 (1, 'Ann', 'retail', 170, '2020-01-02', '2020-01-02 10:00:00+02'),
                 (2, 'Bob', 'retail', 0, '2021-03-04', NULL),
                 (3, 'Cy', 'corporate', 180, NULL, NULL),
                 (4, '', 'retail', 0, NULL, NULL);
             INSERT INTO {schema}.\"order\" VALUES
                 (10, 1, 2.50, 0.1, true, 'gift,fragile'),
                 (11, 1, 0.10, 2.5, false, 'gift'),
                 (12, 2, 7.00, NULL, NULL, 'fragile');
             GRANT USAGE ON SCHEMA {schema} TO {READER};
             GRANT SELECT ON ALL TABLES IN SCHEMA {schema} TO {READER};"
        ))
        .expect("fixture");
    let host = match &config.get_hosts()[0] {
        postgres::config::Host::Tcp(h) => h.clone(),
        #[cfg(unix)]
        postgres::config::Host::Unix(p) => p.display().to_string(),
    };
    let port = config.get_ports().first().copied().unwrap_or(5432);
    let db = config.get_dbname().unwrap_or("postgres");
    let reader_url = format!("postgresql://{READER}:{PASSWORD}@{host}:{port}/{db}");
    Some(Fixture {
        admin,
        schema,
        reader_url,
        admin_url,
    })
}

#[test]
fn a_postgres_benchmark_database_reads_scores_and_refuses_writes() {
    let Some(f) = fixture() else {
        eprintln!("EKOS_BIRD_PG_ADMIN_URL not set: skipped");
        return;
    };

    // A role that can write is refused (the superuser here).
    let err = Db::postgres(&f.admin_url, &f.schema)
        .err()
        .expect("a writable role is refused")
        .to_string();
    assert!(err.contains("can write"), "{err}");
    // A schema that does not exist is named.
    let err = Db::postgres(&f.reader_url, "no_such_schema")
        .err()
        .expect("missing schema")
        .to_string();
    assert!(err.contains("no schema"), "{err}");

    let db = Db::postgres(&f.reader_url, &f.schema).expect("the reader connects");
    assert_eq!(db.dialect(), Dialect::Postgres);
    assert!(db.connection().is_err(), "no SQLite handle on PostgreSQL");

    // The catalogue.
    let schema = SchemaInfo::read(&db).unwrap();
    assert_eq!(schema.table_names, vec!["customer", "order"]);
    let order = &schema.tables["order"];
    assert_eq!(order[0], ("order_id".into(), "integer".into(), 1));
    assert_eq!(order[2].1, "numeric(10,2)");
    assert_eq!(
        db.foreign_keys("order").unwrap(),
        vec![("customer_id".into(), "customer".into(), Some("id".into()))]
    );
    let ddl = raw_ddl(&db).unwrap();
    assert!(ddl.contains("CREATE TABLE \"order\" ("), "{ddl}");
    assert!(
        ddl.contains("FOREIGN KEY (\"customer_id\") REFERENCES \"customer\" (\"id\")"),
        "{ddl}"
    );

    // Profiles and the value index.
    let profile = Profile::build(&db, &schema).unwrap();
    let name = profile.column("customer", "name").unwrap();
    assert_eq!((name.nulls, name.empty, name.distinct), (0, 1, 4));
    let height = profile.column("customer", "height").unwrap();
    assert_eq!(height.sentinels, vec![("0".to_string(), 2)]);
    let tags = profile.column("order", "tags").unwrap();
    assert!(tags.list_valued, "{tags:?}");
    assert_eq!(profile.table("order").unwrap().rows, 3);
    let values = ValueIndex::build(&db, &schema).unwrap();
    let segments = values
        .columns
        .iter()
        .find(|(t, c, _)| t == "customer" && c == "segment")
        .unwrap();
    assert_eq!(segments.2, vec!["corporate", "retail"]);

    // Cells compare as psycopg2's values do.
    let l = Limits::default();
    let one = |sql: &str| db.query(sql, l).unwrap()[0][0].clone();
    assert_eq!(one("SELECT 2.5::numeric"), one("SELECT 2.5::float8"));
    assert_ne!(one("SELECT 0.1::numeric"), one("SELECT 0.1::float8"));
    assert_eq!(one("SELECT 0.10::numeric"), one("SELECT 0.1::numeric"));
    assert_eq!(one("SELECT 5.0::numeric"), Cell::Int(5));
    assert_eq!(
        one("SELECT ratio FROM \"order\" WHERE order_id = 10"),
        Cell::real(0.1)
    );
    assert_eq!(
        one("SELECT paid FROM \"order\" WHERE order_id = 10"),
        Cell::Int(1)
    );
    assert_eq!(
        one("SELECT joined FROM customer WHERE id = 1"),
        Cell::Date("2020-01-02".into())
    );
    assert_ne!(
        one("SELECT joined FROM customer WHERE id = 1"),
        one("SELECT '2020-01-02'::text")
    );
    assert_eq!(
        one("SELECT seen FROM customer WHERE id = 1"),
        Cell::Timestamp("2020-01-02 08:00:00+00:00".into())
    );
    let a = db.query("SELECT customer_id FROM \"order\"", l).unwrap();
    let b = db
        .query("SELECT DISTINCT id FROM customer WHERE id < 3", l)
        .unwrap();
    assert!(ex(&a, &b));

    // Errors, writes and time.
    let err = db.query("SELECT nope FROM customer", l).unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
    let err = db.query("DELETE FROM customer", l).unwrap_err();
    assert!(matches!(err, ExecError::Sql(_)), "{err:?}");
    let short = Limits {
        timeout: Duration::from_millis(200),
        max_rows: 10,
    };
    assert_eq!(
        db.query("SELECT pg_sleep(2)", short).unwrap_err(),
        ExecError::Timeout
    );
    assert!(
        db.query("SELECT 1", l).is_ok(),
        "the session survives a timeout"
    );

    // The checks' probe: one SELECT only, rows as text.
    let probe = ekos_evals::bench::sqlexec::DbProbe {
        db: &db,
        timeout: Duration::from_secs(5),
    };
    assert!(probe.preview("DELETE FROM customer", 5).is_err());
    let p = probe
        .preview("SELECT id, joined FROM customer ORDER BY id", 2)
        .unwrap();
    assert_eq!(p.columns, vec!["id", "joined"]);
    assert_eq!(
        p.rows[0],
        vec![Some("1".to_string()), Some("2020-01-02".to_string())]
    );
    assert!(p.truncated);
}
