//! RFC 0323 §7: the model against live servers. Gated: `EKOS_MYSQL_LIVE=1`, with the servers of
//! `docker-compose.mysql.yml` (`EKOS_MYSQL_LIVE_URL`, `EKOS_MARIADB_LIVE_URL` override the
//! defaults).
//!
//! - **Property test:** seeded random DDL sequences run on the server and on the model; after
//!   every statement the server accepted, `information_schema` and the model must agree on every
//!   table — columns in order with type, length, precision, scale, fractional seconds,
//!   signedness, character set, collation, nullability and `ENUM` / `SET` values, and the primary
//!   key. A statement the server refuses is not given to the model.
//! - **Corpus:** Sakila's schema and Dolibarr's install scripts (`EKOS_MYSQL_CORPUS`, as for the
//!   recovery corpus test), replayed whole and compared table by table.
use ekos_ddl_replay::{ServerDefaults, SessionContext, TableDef, TableId, TableModel};
use mysql::prelude::Queryable;
use mysql::{Conn, Opts};

fn live() -> bool {
    std::env::var("EKOS_MYSQL_LIVE").is_ok_and(|v| v == "1")
}

/// The fixture's root password (`docker-compose.mysql.yml`), from the environment: a
/// password is never written in the source.
fn root_password() -> String {
    std::env::var("EKOS_MYSQL_ROOT_PW").unwrap_or_else(|_| {
        panic!("set EKOS_MYSQL_ROOT_PW (or EKOS_MYSQL_LIVE_URL / EKOS_MARIADB_LIVE_URL)")
    })
}

fn servers() -> Vec<(&'static str, String, ServerDefaults)> {
    let url = |var: &str, port: u16| {
        std::env::var(var)
            .unwrap_or_else(|_| format!("mysql://root:{}@127.0.0.1:{port}", root_password()))
    };
    vec![
        (
            "mysql",
            url("EKOS_MYSQL_LIVE_URL", 53306),
            ServerDefaults::mysql8(),
        ),
        (
            "mariadb",
            url("EKOS_MARIADB_LIVE_URL", 53307),
            ServerDefaults::mariadb11(),
        ),
    ]
}

/// One column as both sides state it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Col {
    name: String,
    data_type: String,
    length: Option<u64>,
    precision: Option<u32>,
    scale: Option<u32>,
    fsp: Option<u32>,
    unsigned: bool,
    charset: Option<String>,
    collation: Option<String>,
    nullable: bool,
    values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shape {
    columns: Vec<Col>,
    primary_key: Vec<String>,
}

fn of_model(t: &TableDef) -> Shape {
    Shape {
        columns: t
            .columns
            .iter()
            .map(|c| Col {
                name: c.name.clone(),
                data_type: c.data_type.clone(),
                length: c.length,
                precision: c.precision,
                scale: c.scale,
                fsp: c.fsp,
                unsigned: c.unsigned,
                charset: c.charset.clone(),
                collation: c.collation.clone(),
                nullable: c.nullable,
                values: c.values.clone(),
            })
            .collect(),
        primary_key: t.primary_key.clone(),
    }
}

/// `enum('a','b''c')` → `["a", "b'c"]`.
fn values_of(column_type: &str) -> Vec<String> {
    let Some(open) = column_type.find('(') else {
        return vec![];
    };
    let body = &column_type[open + 1..column_type.len().saturating_sub(1)];
    let mut out = vec![];
    let mut cur = String::new();
    let mut inside = false;
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if inside {
            if c == '\'' && chars.get(i + 1) == Some(&'\'') {
                cur.push('\'');
                i += 2;
                continue;
            }
            if c == '\'' {
                inside = false;
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        } else if c == '\'' {
            inside = true;
        }
        i += 1;
    }
    out
}

type ColumnRow = (
    String,
    String,
    String,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<String>,
    Option<String>,
    String,
);

fn of_server(conn: &mut Conn, db: &str, table: &str) -> Shape {
    let rows: Vec<ColumnRow> = conn
        .exec(
            "SELECT COLUMN_NAME, DATA_TYPE, COLUMN_TYPE, CHARACTER_MAXIMUM_LENGTH, NUMERIC_PRECISION, \
             NUMERIC_SCALE, DATETIME_PRECISION, CHARACTER_SET_NAME, COLLATION_NAME, IS_NULLABLE \
             FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY ORDINAL_POSITION",
            (db, table),
        )
        .unwrap();
    let columns = rows
        .into_iter()
        .map(
            |(
                name,
                data_type,
                column_type,
                chars,
                precision,
                scale,
                fsp,
                charset,
                collation,
                nullable,
            )| {
                let data_type = data_type.to_ascii_lowercase();
                let ct = column_type.to_ascii_lowercase();
                let length = match data_type.as_str() {
                    "char" | "varchar" | "binary" | "varbinary" => chars,
                    "bit" => precision,
                    "tinyint" if ct.starts_with("tinyint(1)") => Some(1),
                    _ => None,
                };
                let (precision, scale) = if data_type == "decimal" {
                    (precision.map(|p| p as u32), scale.map(|s| s as u32))
                } else {
                    (None, None)
                };
                let fsp = matches!(data_type.as_str(), "time" | "datetime" | "timestamp")
                    .then(|| fsp.unwrap_or(0) as u32);
                Col {
                    name,
                    values: if matches!(data_type.as_str(), "enum" | "set") {
                        values_of(&column_type)
                    } else {
                        vec![]
                    },
                    data_type,
                    length,
                    precision,
                    scale,
                    fsp,
                    unsigned: ct.contains("unsigned"),
                    charset,
                    collation,
                    nullable: nullable == "YES",
                }
            },
        )
        .collect();
    let primary_key: Vec<String> = conn
        .exec(
            "SELECT COLUMN_NAME FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? \
             AND TABLE_NAME = ? AND INDEX_NAME = 'PRIMARY' ORDER BY SEQ_IN_INDEX",
            (db, table),
        )
        .unwrap();
    Shape {
        columns,
        primary_key,
    }
}

fn server_tables(conn: &mut Conn, db: &str) -> Vec<String> {
    conn.exec(
        "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE' ORDER BY 1",
        (db,),
    )
    .unwrap()
}

/// Every table on the server equals the model's, and the model holds no other.
fn compare(conn: &mut Conn, model: &TableModel, db: &str, after: &str) {
    // Sorted here: the server orders by its collation (MariaDB's `uca1400` puts `_` elsewhere).
    let mut names = server_tables(conn, db);
    names.sort();
    let mut held: Vec<String> = model
        .tables()
        .filter(|t| t.id.database == db)
        .map(|t| t.id.table.clone())
        .collect();
    held.sort();
    assert_eq!(held, names, "tables after: {after}");
    for name in names {
        let want = of_server(conn, db, &name);
        let got = of_model(model.table(&TableId::new(db, &name)).unwrap());
        assert_eq!(got, want, "{db}.{name} after: {after}");
    }
}

/// xorshift64*: a seeded sequence, the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

const TYPES: &[&str] = &[
    "INT",
    "INTEGER",
    "TINYINT",
    "TINYINT(1)",
    "BOOL",
    "SMALLINT UNSIGNED",
    "MEDIUMINT",
    "BIGINT",
    "BIGINT UNSIGNED",
    "INT(11) ZEROFILL",
    "DECIMAL",
    "DECIMAL(12,2)",
    "NUMERIC(8)",
    "FLOAT",
    "DOUBLE",
    "REAL",
    "DOUBLE PRECISION",
    "BIT",
    "BIT(7)",
    "CHAR",
    "CHAR(10)",
    "VARCHAR(30)",
    "VARCHAR(255) CHARACTER SET latin1",
    "VARCHAR(20) COLLATE utf8mb4_bin",
    "NATIONAL VARCHAR(10)",
    "NCHAR(4)",
    "BINARY(8)",
    "VARBINARY(16)",
    "TINYTEXT",
    "TEXT",
    "MEDIUMTEXT",
    "LONGTEXT",
    "TEXT CHARACTER SET latin1",
    "BLOB",
    "DATE",
    "TIME",
    "TIME(3)",
    "DATETIME",
    "DATETIME(6)",
    "TIMESTAMP(2) NULL",
    "YEAR",
    "ENUM('a','b','c')",
    "SET('x','y')",
    "JSON",
    "VARCHAR(10) BINARY",
    "CHAR(3) CHARACTER SET ascii",
];

fn column_def(r: &mut Rng, name: &str) -> String {
    let mut d = format!("`{name}` {}", r.pick(TYPES));
    if r.chance(30) {
        d.push_str(" NOT NULL");
    } else if r.chance(10) {
        d.push_str(" NULL");
    }
    if r.chance(10) {
        d.push_str(" COMMENT 'c'");
    }
    d
}

/// A random statement for the current tables, or `None` when nothing fits.
fn statement(r: &mut Rng, model: &TableModel, db: &str, n: &mut usize) -> Option<String> {
    let tables: Vec<TableDef> = model
        .tables()
        .filter(|t| t.id.database == db)
        .cloned()
        .collect();
    let fresh = |n: &mut usize, p: &str| {
        *n += 1;
        format!("{p}{n}")
    };
    if tables.is_empty() || r.chance(12) {
        let name = fresh(n, "t");
        let cols = 1 + r.below(5);
        let mut defs: Vec<String> = (0..cols).map(|i| column_def(r, &format!("c{i}"))).collect();
        let pk = r.chance(60);
        if pk {
            defs.insert(0, "`id` INT NOT NULL AUTO_INCREMENT".into());
            defs.push("PRIMARY KEY (`id`)".into());
        }
        let opts = r.pick(&[
            "",
            " DEFAULT CHARSET=latin1",
            " CHARACTER SET utf8mb4 COLLATE utf8mb4_bin",
            " ENGINE=InnoDB",
        ]);
        return Some(format!("CREATE TABLE `{name}` ({}){opts}", defs.join(", ")));
    }
    let t = &tables[r.below(tables.len())];
    let tn = &t.id.table;
    let col = |r: &mut Rng| t.columns[r.below(t.columns.len())].name.clone();
    let position = |r: &mut Rng| -> String {
        match r.below(4) {
            0 => " FIRST".into(),
            1 => format!(" AFTER `{}`", t.columns[r.below(t.columns.len())].name),
            _ => String::new(),
        }
    };
    Some(match r.below(13) {
        0 | 1 => {
            let c = fresh(n, "a");
            format!(
                "ALTER TABLE `{tn}` ADD COLUMN {}{}",
                column_def(r, &c),
                position(r)
            )
        }
        2 if t.columns.len() > 1 => format!("ALTER TABLE `{tn}` DROP COLUMN `{}`", col(r)),
        3 => format!(
            "ALTER TABLE `{tn}` MODIFY `{}` {}{}",
            col(r),
            r.pick(TYPES),
            position(r)
        ),
        4 => {
            let (old, new) = (col(r), fresh(n, "r"));
            format!(
                "ALTER TABLE `{tn}` CHANGE COLUMN `{old}` {}{}",
                column_def(r, &new),
                position(r)
            )
        }
        5 => format!(
            "ALTER TABLE `{tn}` RENAME COLUMN `{}` TO `{}`",
            col(r),
            fresh(n, "m")
        ),
        6 => format!(
            "ALTER TABLE `{tn}` ADD UNIQUE KEY `{}` (`{}`)",
            fresh(n, "uk"),
            col(r)
        ),
        7 if !t.primary_key.is_empty() => format!("ALTER TABLE `{tn}` DROP PRIMARY KEY"),
        7 => format!("ALTER TABLE `{tn}` ADD PRIMARY KEY (`{}`)", col(r)),
        8 => format!(
            "ALTER TABLE `{tn}` CONVERT TO CHARACTER SET {}",
            r.pick(&["utf8mb4", "latin1", "utf8mb3 COLLATE utf8mb3_bin"])
        ),
        9 => format!(
            "ALTER TABLE `{tn}` DEFAULT CHARSET={}",
            r.pick(&["latin1", "utf8mb4"])
        ),
        10 => format!("RENAME TABLE `{tn}` TO `{}`", fresh(n, "t")),
        11 => format!("CREATE TABLE `{}` LIKE `{tn}`", fresh(n, "t")),
        12 if tables.len() > 1 => format!("DROP TABLE `{tn}`"),
        _ => format!(
            "ALTER TABLE `{tn}` ADD COLUMN {}",
            column_def(r, &fresh(n, "a"))
        ),
    })
}

#[test]
fn random_ddl_sequences_match_information_schema() {
    if !live() {
        eprintln!("EKOS_MYSQL_LIVE not set: skipped");
        return;
    }
    for (label, url, defaults) in servers() {
        let mut conn = Conn::new(Opts::from_url(&url).unwrap()).unwrap();
        let (mut accepted, mut refused) = (0, 0);
        for seed in 1..=8u64 {
            let db = format!("ddl_replay_{seed}");
            conn.query_drop(format!("DROP DATABASE IF EXISTS `{db}`"))
                .unwrap();
            let create = format!(
                "CREATE DATABASE `{db}` CHARACTER SET {}",
                if seed % 2 == 0 { "latin1" } else { "utf8mb4" }
            );
            conn.query_drop(&create).unwrap();
            let mut model = TableModel::new(defaults.clone());
            let ctx = SessionContext::in_database(&db);
            model.apply(&create, &ctx).unwrap();
            conn.query_drop(format!("USE `{db}`")).unwrap();
            let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut n = 0;
            for _ in 0..60 {
                let Some(sql) = statement(&mut r, &model, &db, &mut n) else {
                    continue;
                };
                if conn.query_drop(&sql).is_err() {
                    refused += 1;
                    continue;
                }
                accepted += 1;
                if let Err(e) = model.apply(&sql, &ctx) {
                    panic!("{label} seed {seed}: the server accepted `{sql}`, the model: {e}");
                }
                compare(
                    &mut conn,
                    &model,
                    &db,
                    &format!("{label} seed {seed}: {sql}"),
                );
            }
            conn.query_drop(format!("DROP DATABASE `{db}`")).unwrap();
        }
        println!(
            "{label}: {accepted} statements accepted and matched, {refused} refused by the server"
        );
        assert!(
            accepted > 300,
            "{label}: too few statements ran ({accepted})"
        );
    }
}

fn read(p: &std::path::Path) -> String {
    String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned()
}

/// Run a script on the server statement by statement, as an installer does, and give the model
/// each statement the server accepted (`USE` followed). A statement the server refuses is skipped
/// on both sides — Dolibarr's own installer tolerates duplicate keys the same way.
fn replay_both(
    conn: &mut Conn,
    model: &mut TableModel,
    ctx: &mut SessionContext,
    src: &str,
    label: &str,
) -> (usize, usize) {
    let flavor = ekos_mysqlpsm::Flavor::MySql;
    // As a client sends it: comments and markers removed.
    let text =
        ekos_mysqlpsm::lex::mask_comments(&ekos_mysqlpsm::script::same_length(src, flavor), flavor);
    let (mut accepted, mut refused) = (0, 0);
    for u in ekos_mysqlpsm::script::read(src, flavor).units {
        let stmt = text[u.code..u.end].trim();
        if stmt.is_empty() {
            continue;
        }
        if conn.query_drop(stmt).is_err() {
            refused += 1;
            continue;
        }
        accepted += 1;
        let toks = ekos_mysqlpsm::lex::tokens(stmt, flavor);
        if toks.first().is_some_and(|t| t.is(stmt, "USE")) {
            ctx.database = toks.get(1).map(|t| t.name(stmt));
            continue;
        }
        if ekos_mysqlpsm::defines_routine(stmt, flavor) {
            continue;
        }
        if let Err(e) = model.apply(stmt, ctx) {
            panic!(
                "{label}: the server accepted `{}`, the model: {e}",
                stmt.chars().take(200).collect::<String>()
            );
        }
    }
    (accepted, refused)
}

#[test]
fn corpus_schemas_replay_to_the_servers_tables() {
    if !live() {
        eprintln!("EKOS_MYSQL_LIVE not set: skipped");
        return;
    }
    let Some(root) = std::env::var_os("EKOS_MYSQL_CORPUS").map(std::path::PathBuf::from) else {
        eprintln!("EKOS_MYSQL_CORPUS not set: skipped");
        return;
    };
    for (label, url, defaults) in servers() {
        let mut conn = Conn::new(Opts::from_url(&url).unwrap()).unwrap();
        // Sakila: the schema script creates and uses its own database, renamed here so the
        // fixture's `sakila` (with its data) is never touched.
        let db = "ddl_replay_sakila";
        let mut model = TableModel::new(defaults.clone());
        let mut ctx = SessionContext::default();
        let sakila = read(&root.join("sakila/sakila-schema.sql"))
            .replace(
                "SCHEMA IF EXISTS sakila;",
                &format!("SCHEMA IF EXISTS {db};"),
            )
            .replace("CREATE SCHEMA sakila;", &format!("CREATE SCHEMA {db};"))
            .replace("USE sakila;", &format!("USE {db};"))
            .replace("sakila.", &format!("{db}."));
        replay_both(&mut conn, &mut model, &mut ctx, &sakila, label);
        compare(
            &mut conn,
            &model,
            db,
            &format!("{label}: sakila-schema.sql"),
        );
        conn.query_drop(format!("DROP DATABASE {db}")).unwrap();

        // Dolibarr's installer: every table script, then every key script, in name order.
        let db = "dolibarr_replay";
        conn.query_drop(format!("DROP DATABASE IF EXISTS {db}"))
            .unwrap();
        conn.query_drop(format!("CREATE DATABASE {db}")).unwrap();
        conn.query_drop(format!("USE {db}")).unwrap();
        let mut model = TableModel::new(defaults.clone());
        let mut ctx = SessionContext::in_database(db);
        model.apply(&format!("CREATE DATABASE {db}"), &ctx).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(root.join("dolibarr/tables"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .collect();
        files.sort();
        let (keys, tables): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|p| p.to_string_lossy().ends_with(".key.sql"));
        let (mut statements, mut refused) = (0, 0);
        for p in tables.iter().chain(&keys) {
            let (a, r) = replay_both(
                &mut conn,
                &mut model,
                &mut ctx,
                &read(p),
                &format!("{label} {}", p.display()),
            );
            statements += a;
            refused += r;
        }
        compare(&mut conn, &model, db, &format!("{label}: Dolibarr install"));
        println!(
            "{label}: sakila and Dolibarr ({} tables, {statements} statements, {refused} refused by the server) match",
            model.tables().count()
        );
        conn.query_drop(format!("DROP DATABASE {db}")).unwrap();
    }
}
