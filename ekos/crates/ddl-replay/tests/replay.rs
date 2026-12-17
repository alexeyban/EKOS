//! RFC 0323 §4: the table model, rule by rule.
use ekos_ddl_replay::{
    ChangeKind, ReplayError, ServerDefaults, SessionContext, TableId, TableModel,
};

fn model() -> (TableModel, SessionContext) {
    let mut m = TableModel::new(ServerDefaults::mysql8());
    let ctx = SessionContext::in_database("shop");
    m.apply("CREATE DATABASE shop CHARACTER SET latin1", &ctx)
        .unwrap();
    (m, ctx)
}

fn id(t: &str) -> TableId {
    TableId::new("shop", t)
}

#[test]
fn create_resolves_aliases_defaults_and_character_sets() {
    let (mut m, ctx) = model();
    let ch = m
        .apply(
            "CREATE TABLE `orders` (
               id SERIAL,
               flag BOOL NOT NULL,
               amount NUMERIC,
               code CHAR,
               note VARCHAR(40) COLLATE latin1_bin,
               title VARCHAR(20) CHARACTER SET utf8mb4,
               kind ENUM('a','b') DEFAULT 'a',
               at DATETIME(3),
               raw VARCHAR(10) CHARACTER SET binary,
               PRIMARY KEY (amount)
             ) ENGINE=InnoDB",
            &ctx,
        )
        .unwrap();
    assert_eq!(ch[0].kind, ChangeKind::Created);
    let t = m.table(&id("orders")).unwrap();
    let c = |n: &str| t.column(n).unwrap();
    assert_eq!(
        (
            c("id").data_type.as_str(),
            c("id").unsigned,
            c("id").nullable
        ),
        ("bigint", true, false)
    );
    assert_eq!(t.keys[0].columns, ["id"], "SERIAL is UNIQUE");
    assert_eq!(
        (c("flag").data_type.as_str(), c("flag").length),
        ("tinyint", Some(1))
    );
    assert_eq!(
        (
            c("amount").precision,
            c("amount").scale,
            c("amount").nullable
        ),
        (Some(10), Some(0), false)
    );
    assert_eq!(c("code").length, Some(1));
    assert_eq!(
        c("code").collation.as_deref(),
        Some("latin1_swedish_ci"),
        "from the database"
    );
    assert_eq!(c("note").charset.as_deref(), Some("latin1"));
    assert_eq!(c("title").collation.as_deref(), Some("utf8mb4_0900_ai_ci"));
    assert_eq!(c("kind").values, ["a", "b"]);
    assert_eq!(c("at").fsp, Some(3));
    assert_eq!(
        (c("raw").data_type.as_str(), c("raw").charset.as_ref()),
        ("varbinary", None)
    );
    assert_eq!(t.engine.as_deref(), Some("InnoDB"));
    assert_eq!(t.row_key(), ["amount"]);
}

#[test]
fn alter_positions_restates_and_renames() {
    let (mut m, ctx) = model();
    m.apply("CREATE TABLE t (a INT PRIMARY KEY, b INT, c INT)", &ctx)
        .unwrap();
    m.apply(
        "ALTER TABLE t ADD COLUMN z INT FIRST, ADD y INT AFTER a, MODIFY c BIGINT UNSIGNED NOT NULL AFTER z, CHANGE b bb VARCHAR(5), DROP COLUMN y",
        &ctx,
    )
    .unwrap();
    let t = m.table(&id("t")).unwrap();
    let names: Vec<&str> = t.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["z", "c", "a", "bb"]);
    assert_eq!(t.column("c").unwrap().data_type, "bigint");
    assert!(t.column("c").unwrap().unsigned && !t.column("c").unwrap().nullable);
    m.apply(
        "ALTER TABLE t RENAME COLUMN bb TO b2, ADD UNIQUE KEY uk (b2), RENAME TO t2",
        &ctx,
    )
    .unwrap();
    assert!(m.table(&id("t")).is_none());
    let t2 = m.table(&id("t2")).unwrap();
    assert_eq!(t2.keys[0].columns, ["b2"]);
    m.apply("ALTER TABLE t2 DROP PRIMARY KEY, DROP INDEX uk", &ctx)
        .unwrap();
    let t2 = m.table(&id("t2")).unwrap();
    assert!(t2.primary_key.is_empty() && t2.keys.is_empty());
    assert!(
        !t2.column("a").unwrap().nullable,
        "NOT NULL stays when the key goes"
    );
}

#[test]
fn convert_rename_like_drop_and_snapshot() {
    let (mut m, ctx) = model();
    m.apply("CREATE TABLE a (s TEXT, v VARCHAR(10))", &ctx)
        .unwrap();
    m.apply("ALTER TABLE a CONVERT TO CHARACTER SET utf8mb4", &ctx)
        .unwrap();
    let a = m.table(&id("a")).unwrap();
    assert_eq!(
        a.column("s").unwrap().data_type,
        "mediumtext",
        "TEXT grows with a wider charset"
    );
    assert_eq!(
        a.column("v").unwrap().collation.as_deref(),
        Some("utf8mb4_0900_ai_ci")
    );
    m.apply("CREATE TABLE b LIKE a", &ctx).unwrap();
    m.apply("RENAME TABLE b TO other.b2", &ctx).unwrap();
    assert!(m.table(&TableId::new("other", "b2")).is_some());
    let snap = m.snapshot();
    let back =
        TableModel::restore(serde_json::from_str(&serde_json::to_string(&snap).unwrap()).unwrap());
    assert_eq!(back, m);
    let ch = m.apply("DROP TABLE IF EXISTS a, missing", &ctx).unwrap();
    assert_eq!(ch.len(), 1);
    assert!(
        m.apply("CREATE VIEW v AS SELECT 1", &ctx)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn what_is_not_understood_is_an_error_and_marks_the_table() {
    let (mut m, ctx) = model();
    m.apply("CREATE TABLE t (a INT)", &ctx).unwrap();
    let e = m.apply("ALTER TABLE t FROBNICATE a", &ctx).unwrap_err();
    assert!(matches!(e, ReplayError::Unparsed { .. }));
    assert!(m.is_unknown(&id("t")));
    assert!(matches!(
        m.apply("CREATE TABLE s AS SELECT * FROM t", &ctx),
        Err(ReplayError::NeedsCatalog { .. })
    ));
    assert!(matches!(
        m.apply("ALTER TABLE nope ADD c INT", &ctx),
        Err(ReplayError::UnknownTable { .. })
    ));
}

#[test]
fn introduced_literal_defaults_read_as_information_schema_shows_them() {
    let (mut m, ctx) = model();
    m.apply(
        "CREATE TABLE lit (id int PRIMARY KEY, b bit(3) DEFAULT b'101', h varbinary(4) DEFAULT x'0A0B',
           n varchar(5) DEFAULT N'abc', u varchar(5) CHARACTER SET utf8mb4 DEFAULT _utf8mb4'xyz', m int DEFAULT -1)",
        &ctx,
    )
    .unwrap();
    m.apply("ALTER TABLE lit ALTER COLUMN b SET DEFAULT b'11'", &ctx)
        .unwrap();
    let t = m.table(&id("lit")).unwrap();
    let d = |c: &str| t.column(c).unwrap().default.clone();
    assert_eq!(d("b").as_deref(), Some("b'11'"));
    assert_eq!(d("h").as_deref(), Some("x'0A0B'"));
    assert_eq!(d("n").as_deref(), Some("abc"));
    assert_eq!(d("u").as_deref(), Some("xyz"));
    assert_eq!(d("m").as_deref(), Some("-1"));
    assert_eq!(t.columns.len(), 6);
}

#[test]
fn integer_display_widths_are_kept_as_written() {
    let (mut m, ctx) = model();
    m.apply(
        "CREATE TABLE w (a int(11) NOT NULL, b int, c tinyint(1), d year(4), e bigint(20) unsigned)",
        &ctx,
    )
    .unwrap();
    let t = m.table(&id("w")).unwrap();
    let w = |c: &str| t.column(c).unwrap().display_width;
    assert_eq!(
        (w("a"), w("b"), w("c"), w("d"), w("e")),
        (Some(11), None, Some(1), Some(4), Some(20))
    );
    // `length` keeps MySQL 8's information_schema meaning: only tinyint(1).
    assert_eq!(t.column("a").unwrap().length, None);
}
