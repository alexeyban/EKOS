//! RFC 0272 live suite: a benchmark database on MySQL. Runs only with
//! `EKOS_BIRD_MYSQL_ADMIN_URL` set to an administrator connection (e.g.
//! `mysql://root:secret@127.0.0.1:55451`); it creates one database and one read-only user, and
//! drops both at the end.

use ekos_evals::bench::context::{Profile, SchemaInfo, ValueIndex, raw_ddl};
use ekos_evals::bench::sqlexec::{Cell, Db, Dialect, ExecError, Limits, ex};
use ekos_sqlgen::probe::Probe;
use mysql::prelude::Queryable;
use std::time::Duration;

const READER: &str = "ekos_live_reader";
const PASSWORD: &str = "ekos_live_reader";

struct Fixture {
    admin: mysql::Conn,
    database: String,
    reader_url: String,
    admin_url: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.admin.query_drop(format!(
            "DROP DATABASE IF EXISTS `{}`; DROP USER IF EXISTS '{READER}'@'%'",
            self.database
        ));
    }
}

fn fixture() -> Option<Fixture> {
    let admin_url = std::env::var("EKOS_BIRD_MYSQL_ADMIN_URL").ok()?;
    let opts = mysql::Opts::from_url(&admin_url).expect("admin URL");
    let (host, port) = (opts.get_ip_or_hostname().to_string(), opts.get_tcp_port());
    let mut admin = mysql::Conn::new(opts).expect("admin connects");
    let database = format!("ekos_live_{}", std::process::id());
    admin
        .query_drop(format!(
            "DROP USER IF EXISTS '{READER}'@'%';
             CREATE USER '{READER}'@'%' IDENTIFIED BY '{PASSWORD}';
             CREATE DATABASE `{database}` CHARACTER SET utf8mb4;
             CREATE TABLE `{database}`.customer (id int PRIMARY KEY, name text, segment text,
                 height int, joined date, seen datetime(3));
             CREATE TABLE `{database}`.`order` (order_id int PRIMARY KEY, customer_id int,
                 amount decimal(10,2), ratio float, paid tinyint(1), tags text,
                 FOREIGN KEY (customer_id) REFERENCES `{database}`.customer (id));
             INSERT INTO `{database}`.customer VALUES
                 (1, 'Ann', 'retail', 170, '2020-01-02', '2020-01-02 10:00:00.500'),
                 (2, 'Bob', 'Retail', 0, '2021-03-04', NULL),
                 (3, 'Cy', 'corporate', 180, NULL, NULL),
                 (4, '', 'retail', 0, NULL, NULL);
             INSERT INTO `{database}`.`order` VALUES
                 (10, 1, 2.50, 0.1, 1, 'gift,fragile'),
                 (11, 1, 0.10, 2.5, 0, 'gift'),
                 (12, 2, 7.00, NULL, NULL, 'fragile');
             GRANT SELECT ON `{database}`.* TO '{READER}'@'%';"
        ))
        .expect("fixture");
    let reader_url = format!("mysql://{READER}:{PASSWORD}@{host}:{port}");
    Some(Fixture {
        admin,
        database,
        reader_url,
        admin_url,
    })
}

#[test]
fn a_mysql_benchmark_database_reads_scores_and_refuses_writes() {
    let Some(f) = fixture() else {
        eprintln!("EKOS_BIRD_MYSQL_ADMIN_URL not set: skipped");
        return;
    };

    // A user that can write is refused (the administrator here).
    let err = Db::mysql(&f.admin_url, &f.database)
        .err()
        .expect("a writable user is refused")
        .to_string();
    assert!(err.contains("can change data"), "{err}");

    let db = Db::mysql(&f.reader_url, &f.database).expect("the reader connects");
    assert_eq!(db.dialect(), Dialect::Mysql);

    // The catalogue.
    let schema = SchemaInfo::read(&db).unwrap();
    assert_eq!(schema.table_names, vec!["customer", "order"]);
    assert_eq!(
        schema.tables["order"][0],
        ("order_id".into(), "int".into(), 1)
    );
    assert_eq!(
        db.foreign_keys("order").unwrap(),
        vec![("customer_id".into(), "customer".into(), Some("id".into()))]
    );
    let ddl = raw_ddl(&db).unwrap();
    assert!(ddl.contains("CREATE TABLE `order` ("), "{ddl}");

    // Profiles and the value index: text counted byte for byte, not by the ci collation.
    let profile = Profile::build(&db, &schema).unwrap();
    let segment = profile.column("customer", "segment").unwrap();
    assert_eq!(segment.distinct, 3, "'retail' and 'Retail' are two values");
    let name = profile.column("customer", "name").unwrap();
    assert_eq!((name.nulls, name.empty), (0, 1));
    assert_eq!(
        profile.column("customer", "height").unwrap().sentinels,
        vec![("0".to_string(), 2)]
    );
    assert!(profile.column("order", "tags").unwrap().list_valued);
    let values = ValueIndex::build(&db, &schema).unwrap();
    let segments = values
        .columns
        .iter()
        .find(|(t, c, _)| t == "customer" && c == "segment")
        .unwrap();
    assert_eq!(segments.2, vec!["Retail", "corporate", "retail"]);

    // Cells compare as pymysql's values do.
    let l = Limits::default();
    let one = |sql: &str| db.query(sql, l).unwrap()[0][0].clone();
    assert_eq!(
        one("SELECT amount FROM `order` WHERE order_id = 10"),
        Cell::real(2.5)
    );
    assert_eq!(
        one("SELECT amount FROM `order` WHERE order_id = 11"),
        Cell::Decimal("0.1".into())
    );
    assert_eq!(
        one("SELECT ratio FROM `order` WHERE order_id = 10"),
        Cell::real(0.1)
    );
    assert_eq!(
        one("SELECT paid FROM `order` WHERE order_id = 10"),
        Cell::Int(1)
    );
    assert_eq!(
        one("SELECT joined FROM customer WHERE id = 1"),
        Cell::Date("2020-01-02".into())
    );
    assert_eq!(
        one("SELECT seen FROM customer WHERE id = 1"),
        Cell::Timestamp("2020-01-02 10:00:00.500000".into())
    );
    assert_eq!(one("SELECT COUNT(*) FROM customer"), Cell::Int(4));
    // AVG of integers is a DECIMAL (87.5000): a Decimal equal to the float 87.5.
    assert_eq!(one("SELECT AVG(height) FROM customer"), Cell::real(87.5));
    let a = db.query("SELECT customer_id FROM `order`", l).unwrap();
    let b = db
        .query("SELECT DISTINCT id FROM customer WHERE id < 3", l)
        .unwrap();
    assert!(ex(&a, &b));
    // utf8mb4 on the connection, as pymysql: a utf8mb4 collation is accepted.
    assert!(
        db.query("SELECT name COLLATE utf8mb4_bin FROM customer", l)
            .is_ok()
    );

    // Errors, writes and time.
    let err = db.query("SELECT nope FROM customer", l).unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
    let err = db.query("DELETE FROM customer", l).unwrap_err();
    assert!(matches!(err, ExecError::Sql(_)), "{err:?}");
    let short = Limits {
        timeout: Duration::from_millis(300),
        max_rows: 10,
    };
    let slow = "SELECT COUNT(*) FROM customer a, customer b, customer c, customer d, customer e, \
                customer f, customer g, customer h, customer i, customer j, customer k WHERE SLEEP(0.01) = 0";
    assert_eq!(db.query(slow, short).unwrap_err(), ExecError::Timeout);
    assert!(
        db.query("SELECT 1", l).is_ok(),
        "the session survives a timeout"
    );

    // The checks' probe: one SELECT only; duplicate column names are fine (no wrapping).
    let probe = ekos_evals::bench::sqlexec::DbProbe {
        db: &db,
        timeout: Duration::from_secs(5),
    };
    assert!(probe.preview("DELETE FROM customer", 5).is_err());
    let p = probe
        .preview(
            "SELECT o.customer_id, c.id FROM `order` o JOIN customer c ON c.id = o.customer_id \
             ORDER BY o.order_id",
            2,
        )
        .unwrap();
    assert_eq!(p.columns, vec!["customer_id", "id"]);
    assert_eq!(
        p.rows[0],
        vec![Some("1".to_string()), Some("1".to_string())]
    );
    assert!(p.truncated);
}
