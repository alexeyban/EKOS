//! The MySQL / MariaDB catalog, read from `information_schema`, as RFC 0211's live-catalog objects.
//!
//! Text that leaves the database — view and routine definitions, comments, defaults, check
//! clauses — is redacted here, before anything becomes an artifact (RFC 0043).
//!
//! A routine's and an event's definition come from `SHOW CREATE PROCEDURE | FUNCTION | EVENT`
//! (the whole statement, `DEFINER` included), a trigger's is written from `information_schema
//! .TRIGGERS` as `CREATE TRIGGER … FOR EACH ROW <action>`: each is read by `ekos-mysqlpsm` at
//! recover.

use ekos_common::redaction::{RedactionConfig, redact};
use ekos_observation_sdk::live_catalog::{LiveObject, OwnerCatalog};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::session::Rows;

/// The catalog views read.
pub const FAMILY: &str = "information_schema";

/// Every query's rows, by name.
pub type CatalogRows = BTreeMap<String, Rows>;

/// A SQL string literal (backslashes doubled too: the default `sql_mode` reads them as escapes).
pub fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

/// A backtick-quoted name.
pub fn ident(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

fn in_list(databases: &[String]) -> String {
    databases
        .iter()
        .map(|d| literal(d))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The catalog queries, by name. `mariadb` picks MariaDB's form where the two differ.
pub fn queries(databases: &[String], mariadb: bool) -> Vec<(&'static str, String)> {
    let dbs = in_list(databases);
    let checks = if mariadb {
        // MariaDB's CHECK_CONSTRAINTS names the table; a name is unique per table only.
        format!(
            "SELECT CONSTRAINT_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, CHECK_CLAUSE \
             FROM information_schema.CHECK_CONSTRAINTS WHERE CONSTRAINT_SCHEMA IN ({dbs}) \
             ORDER BY 1, 2, 3"
        )
    } else {
        format!(
            "SELECT tc.TABLE_SCHEMA, tc.TABLE_NAME, tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE \
             FROM information_schema.TABLE_CONSTRAINTS tc JOIN information_schema.CHECK_CONSTRAINTS cc \
             ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
             WHERE tc.CONSTRAINT_TYPE = 'CHECK' AND tc.TABLE_SCHEMA IN ({dbs}) ORDER BY 1, 2, 3"
        )
    };
    vec![
        (
            "tables",
            format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE, TABLE_COLLATION, TABLE_COMMENT \
                 FROM information_schema.TABLES WHERE TABLE_SCHEMA IN ({dbs}) ORDER BY 1, 2"
            ),
        ),
        (
            "columns",
            format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, \
                 COLUMN_DEFAULT, EXTRA, COLUMN_COMMENT, CHARACTER_SET_NAME, COLLATION_NAME, \
                 GENERATION_EXPRESSION FROM information_schema.COLUMNS \
                 WHERE TABLE_SCHEMA IN ({dbs}) ORDER BY TABLE_SCHEMA, TABLE_NAME, ORDINAL_POSITION"
            ),
        ),
        (
            "views",
            format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME, VIEW_DEFINITION, SECURITY_TYPE \
                 FROM information_schema.VIEWS WHERE TABLE_SCHEMA IN ({dbs}) ORDER BY 1, 2"
            ),
        ),
        (
            "keys",
            format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, COLUMN_NAME \
                 FROM information_schema.STATISTICS WHERE TABLE_SCHEMA IN ({dbs}) AND NON_UNIQUE = 0 \
                 ORDER BY TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX"
            ),
        ),
        (
            "indexes",
            format!(
                "SELECT TABLE_SCHEMA, COUNT(DISTINCT TABLE_NAME, INDEX_NAME) \
                 FROM information_schema.STATISTICS WHERE TABLE_SCHEMA IN ({dbs}) GROUP BY 1"
            ),
        ),
        ("checks", checks),
        (
            "foreign_keys",
            format!(
                "SELECT k.TABLE_SCHEMA, k.TABLE_NAME, k.CONSTRAINT_NAME, k.REFERENCED_TABLE_SCHEMA, \
                 k.REFERENCED_TABLE_NAME, r.DELETE_RULE, k.COLUMN_NAME, k.REFERENCED_COLUMN_NAME \
                 FROM information_schema.KEY_COLUMN_USAGE k \
                 JOIN information_schema.REFERENTIAL_CONSTRAINTS r ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA \
                 AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND r.TABLE_NAME = k.TABLE_NAME \
                 WHERE k.TABLE_SCHEMA IN ({dbs}) AND k.REFERENCED_TABLE_NAME IS NOT NULL \
                 ORDER BY k.TABLE_SCHEMA, k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION"
            ),
        ),
        (
            "routines",
            format!(
                "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, ROUTINE_TYPE, ROUTINE_COMMENT \
                 FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA IN ({dbs}) \
                 AND ROUTINE_TYPE IN ('PROCEDURE', 'FUNCTION') ORDER BY 1, 2"
            ),
        ),
        (
            "triggers",
            format!(
                "SELECT TRIGGER_SCHEMA, TRIGGER_NAME, EVENT_OBJECT_TABLE, ACTION_TIMING, \
                 EVENT_MANIPULATION, ACTION_STATEMENT FROM information_schema.TRIGGERS \
                 WHERE TRIGGER_SCHEMA IN ({dbs}) ORDER BY 1, 2"
            ),
        ),
        (
            "events",
            format!(
                "SELECT EVENT_SCHEMA, EVENT_NAME, STATUS, EVENT_COMMENT \
                 FROM information_schema.EVENTS WHERE EVENT_SCHEMA IN ({dbs}) ORDER BY 1, 2"
            ),
        ),
    ]
}

/// The statement that gives one routine's or event's whole definition; the text is its third
/// column (`Create Procedure`, `Create Function`, `Create Event`).
pub fn show_create(kind: &str, database: &str, name: &str) -> String {
    format!("SHOW CREATE {kind} {}.{}", ident(database), ident(name))
}

/// P0: InnoDB's row estimates (approximate, as MySQL documents them).
pub fn row_estimates(databases: &[String]) -> String {
    format!(
        "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_ROWS FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA IN ({}) AND TABLE_TYPE = 'BASE TABLE'",
        in_list(databases)
    )
}

/// Privileges that let a session change data or definitions. Anything else a grant lists
/// (`SELECT`, `SHOW VIEW`, `PROCESS`, `REPLICATION CLIENT`, …) only reads.
const WRITING: &[&str] = &[
    "ALL",
    "ALL PRIVILEGES",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "DROP",
    "ALTER",
    "INDEX",
    "EXECUTE",
    "CREATE ROUTINE",
    "ALTER ROUTINE",
    "CREATE VIEW",
    "TRIGGER",
    "EVENT",
    "FILE",
    "SUPER",
    "CREATE TEMPORARY TABLES",
    "REFERENCES",
    "GRANT OPTION",
];

/// `GRANT SELECT, INSERT ON `shop`.* TO …` → `["SELECT", "INSERT"]`. A role grant
/// (`GRANT `role` TO …`) is reported as itself, so it is never taken for read-only.
pub fn granted(line: &str) -> Vec<String> {
    let Some(rest) = line.strip_prefix("GRANT ") else {
        return vec![];
    };
    let Some((privs, _)) = rest.split_once(" ON ") else {
        return vec![format!(
            "role {}",
            rest.split(" TO ").next().unwrap_or(rest)
        )];
    };
    privs
        .split(',')
        .map(|p| p.trim().to_ascii_uppercase())
        .filter(|p| !p.is_empty())
        .collect()
}

/// RFC 0211's write check from `SHOW GRANTS` lines: refused unless a grant lists a writing
/// privilege or a role.
pub fn write_check_result(grants: &[String]) -> Value {
    let writing: Vec<String> = grants
        .iter()
        .flat_map(|g| granted(g))
        .filter(|p| p.starts_with("role ") || WRITING.contains(&p.as_str()))
        .collect();
    if writing.is_empty() {
        ekos_observation_sdk::live_catalog::write_check(Err(
            "the user's grants allow reading only".into()
        ))
    } else {
        let mut v = ekos_observation_sdk::live_catalog::write_check(Ok(()));
        v["privileges"] = json!(writing);
        v
    }
}

/// What `information_schema` hides from a user whose grants lack the privilege: MySQL lists a
/// trigger only to a user with `TRIGGER` and an event only to one with `EVENT` — rights that also
/// create them. The census cannot count what it cannot see, so this is said, never left silent.
pub fn not_visible(grants: &[String]) -> Vec<String> {
    let held: Vec<String> = grants.iter().flat_map(|g| granted(g)).collect();
    let has = |p: &str| {
        held.iter()
            .any(|h| h == p || h == "ALL" || h == "ALL PRIVILEGES")
    };
    let mut out = vec![];
    if !has("TRIGGER") {
        out.push(
            "triggers (MySQL lists them only to a user with the TRIGGER privilege)".to_string(),
        );
    }
    if !has("EVENT") {
        out.push("events (MySQL lists them only to a user with the EVENT privilege)".to_string());
    }
    out
}

fn cell(row: &[Option<String>], i: usize) -> Option<&str> {
    row.get(i).and_then(|c| c.as_deref())
}

fn text(row: &[Option<String>], i: usize) -> String {
    cell(row, i).unwrap_or_default().to_string()
}

/// `enum('a','b''c')` → `["a", "b'c"]`.
pub fn values_of(column_type: &str) -> Vec<String> {
    let Some(open) = column_type.find('(') else {
        return vec![];
    };
    let body = &column_type[open + 1..column_type.len().saturating_sub(1)];
    let mut out = vec![];
    let mut cur = String::new();
    let mut inside = false;
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match (inside, c) {
            (true, '\'') if chars.peek() == Some(&'\'') => {
                cur.push('\'');
                chars.next();
            }
            (true, '\'') => {
                inside = false;
                out.push(std::mem::take(&mut cur));
            }
            (true, _) => cur.push(c),
            (false, '\'') => inside = true,
            _ => {}
        }
    }
    out
}

type Key = (String, String);

/// One row of cells.
type Row = Vec<Option<String>>;

/// One column's entry, in the shape the catalog analyzer reads.
fn column(row: &[Option<String>], redaction: &RedactionConfig) -> Value {
    let column_type = text(row, 3);
    let extra = text(row, 6).to_ascii_lowercase();
    let mut col = json!({
        "name": text(row, 2),
        "data_type": column_type,
        "nullable": text(row, 4) == "YES",
    });
    if let Some(d) = cell(row, 5) {
        col["default"] = redact(d, redaction).into();
    }
    if extra.contains("auto_increment") {
        col["identity"] = "AUTO_INCREMENT".into();
    }
    if let Some(on) = extra.find("on update ") {
        col["on_update"] = extra[on + 10..].trim().into();
    }
    if let Some(g) = cell(row, 10).filter(|g| !g.is_empty()) {
        col["generated"] = redact(g, redaction).into();
    }
    if let Some(c) = cell(row, 7).filter(|c| !c.is_empty()) {
        col["comment"] = redact(c, redaction).into();
    }
    for (i, key) in [(8, "charset"), (9, "collation")] {
        if let Some(v) = cell(row, i) {
            col[key] = v.into();
        }
    }
    let base = column_type.split('(').next().unwrap_or_default().trim();
    if base.eq_ignore_ascii_case("enum") || base.eq_ignore_ascii_case("set") {
        col["values"] = json!(values_of(&column_type));
    }
    col
}

/// The catalog of every listed database. `texts` holds `SHOW CREATE` output by
/// `(database, KIND, name)`.
pub fn normalize(
    databases: &[String],
    rows: &CatalogRows,
    texts: &BTreeMap<(String, String, String), String>,
    redaction: &RedactionConfig,
) -> Vec<OwnerCatalog> {
    let empty = Rows::new();
    let get = |name: &str| rows.get(name).unwrap_or(&empty);
    let mut owners: BTreeMap<String, OwnerCatalog> = databases
        .iter()
        .map(|d| {
            (
                d.clone(),
                OwnerCatalog {
                    owner: d.clone(),
                    family: FAMILY.into(),
                    ..Default::default()
                },
            )
        })
        .collect();
    let mut columns: BTreeMap<Key, Vec<Value>> = BTreeMap::new();
    for row in get("columns") {
        if let Some(c) = owners.get_mut(&text(row, 0)) {
            c.columns += 1;
            columns
                .entry((text(row, 0), text(row, 1)))
                .or_default()
                .push(column(row, redaction));
        }
    }
    add_tables(&mut owners, get("tables"), &mut columns, redaction);
    add_views(&mut owners, get("views"), redaction);
    for row in get("indexes") {
        if let (Some(c), Some(n)) = (owners.get_mut(&text(row, 0)), cell(row, 1)) {
            c.census.entry("INDEX".into()).or_default().valid += n.parse::<usize>().unwrap_or(0);
        }
    }
    add_keys(&mut owners, get("keys"));
    add_checks(&mut owners, get("checks"), redaction);
    add_foreign_keys(&mut owners, get("foreign_keys"));
    add_routines(&mut owners, rows, texts, redaction);
    owners.into_values().collect()
}

fn add_tables(
    owners: &mut BTreeMap<String, OwnerCatalog>,
    rows: &Rows,
    columns: &mut BTreeMap<Key, Vec<Value>>,
    redaction: &RedactionConfig,
) {
    // schema, name, type, engine, collation, comment
    for row in rows {
        let (schema, name, kind) = (text(row, 0), text(row, 1), text(row, 2));
        let Some(c) = owners.get_mut(&schema) else {
            continue;
        };
        let census = match kind.as_str() {
            "VIEW" | "SYSTEM VIEW" => "VIEW",
            "SEQUENCE" => "SEQUENCE",
            _ => "TABLE",
        };
        c.census.entry(census.into()).or_default().valid += 1;
        if census != "TABLE" {
            continue;
        }
        let cols = columns
            .remove(&(schema.clone(), name.clone()))
            .unwrap_or_default();
        let mut detail = json!({ "columns": cols });
        for (i, key) in [(3, "engine"), (4, "collation")] {
            if let Some(v) = cell(row, i) {
                detail[key] = v.into();
            }
        }
        if let Some(v) = cell(row, 5).filter(|v| !v.is_empty()) {
            detail["comment"] = redact(v, redaction).into();
        }
        if kind == "SYSTEM VERSIONED" {
            detail["temporal"] = "SYSTEM_VERSIONED".into();
        }
        c.objects.push(LiveObject {
            kind: "table".into(),
            owner: schema,
            name,
            status: None,
            detail,
        });
    }
}

fn add_views(
    owners: &mut BTreeMap<String, OwnerCatalog>,
    rows: &Rows,
    redaction: &RedactionConfig,
) {
    // schema, name, definition, security type
    for row in rows {
        let Some(c) = owners.get_mut(&text(row, 0)) else {
            continue;
        };
        let mut detail = json!({ "text": redact(&text(row, 2), redaction), "language": "mysql" });
        if let Some(s) = cell(row, 3) {
            detail["security"] = s.into();
        }
        c.objects.push(LiveObject {
            kind: "view".into(),
            owner: c.owner.clone(),
            name: text(row, 1),
            status: None,
            detail,
        });
    }
}

fn add_keys(owners: &mut BTreeMap<String, OwnerCatalog>, rows: &Rows) {
    // schema, table, index, column (in key order)
    let mut keys: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
    for row in rows {
        keys.entry((text(row, 0), text(row, 1), text(row, 2)))
            .or_default()
            .push(text(row, 3));
    }
    for ((schema, table, name), cols) in keys {
        let Some(c) = owners.get_mut(&schema) else {
            continue;
        };
        c.objects.push(LiveObject {
            kind: if name == "PRIMARY" {
                "primary_key"
            } else {
                "unique_constraint"
            }
            .into(),
            owner: schema,
            name: format!("{table}.{name}"),
            status: None,
            detail: json!({ "table": table, "columns": cols, "validated": true }),
        });
    }
}

fn add_checks(
    owners: &mut BTreeMap<String, OwnerCatalog>,
    rows: &Rows,
    redaction: &RedactionConfig,
) {
    // schema, table, name, clause
    for row in rows {
        let Some(c) = owners.get_mut(&text(row, 0)) else {
            continue;
        };
        let table = text(row, 1);
        c.objects.push(LiveObject {
            kind: "check_constraint".into(),
            owner: c.owner.clone(),
            name: format!("{table}.{}", text(row, 2)),
            status: None,
            detail: json!({
                "table": table,
                "columns": [],
                "validated": true,
                "condition": redact(&text(row, 3), redaction),
            }),
        });
    }
}

fn add_foreign_keys(owners: &mut BTreeMap<String, OwnerCatalog>, rows: &Rows) {
    // schema, table, name, ref schema, ref table, delete rule, column, referenced column
    let mut fks: BTreeMap<(String, String, String), Vec<&Row>> = BTreeMap::new();
    for row in rows {
        fks.entry((text(row, 0), text(row, 1), text(row, 2)))
            .or_default()
            .push(row);
    }
    for ((schema, table, name), cols) in fks {
        let Some(c) = owners.get_mut(&schema) else {
            continue;
        };
        let first = cols[0];
        c.objects.push(LiveObject {
            kind: "foreign_key".into(),
            owner: schema,
            name: format!("{table}.{name}"),
            status: None,
            detail: json!({
                "table": table,
                "columns": cols.iter().map(|r| text(r, 6)).collect::<Vec<_>>(),
                "references_owner": text(first, 3),
                "references_table": text(first, 4),
                "references_columns": cols.iter().map(|r| text(r, 7)).collect::<Vec<_>>(),
                "validated": true,
                "on_delete": text(first, 5),
            }),
        });
    }
}

/// Procedures, functions and events with their `SHOW CREATE` text; triggers written from
/// `information_schema.TRIGGERS`.
fn add_routines(
    owners: &mut BTreeMap<String, OwnerCatalog>,
    rows: &CatalogRows,
    texts: &BTreeMap<(String, String, String), String>,
    redaction: &RedactionConfig,
) {
    let empty = Rows::new();
    let push = |owners: &mut BTreeMap<String, OwnerCatalog>,
                (schema, kind, name): (String, &str, String),
                text_of: Option<String>,
                comment: Option<&str>,
                status: Option<String>| {
        let Some(c) = owners.get_mut(&schema) else {
            return;
        };
        c.census.entry(kind.to_ascii_uppercase()).or_default().valid += 1;
        let mut detail = json!({ "language": "mysql" });
        match text_of {
            Some(t) => detail["text"] = redact(&t, redaction).into(),
            // `SHOW CREATE` gives NULL to a user who may not read the definition.
            None => detail["text_unavailable"] = true.into(),
        }
        if let Some(v) = comment.filter(|v| !v.is_empty()) {
            detail["comment"] = redact(v, redaction).into();
        }
        c.objects.push(LiveObject {
            kind: kind.into(),
            owner: schema,
            name,
            status,
            detail,
        });
    };
    for row in rows.get("routines").unwrap_or(&empty) {
        let (schema, name, ty) = (text(row, 0), text(row, 1), text(row, 2));
        let kind = if ty == "FUNCTION" {
            "function"
        } else {
            "procedure"
        };
        let t = texts
            .get(&(schema.clone(), ty.clone(), name.clone()))
            .cloned();
        push(owners, (schema, kind, name), t, cell(row, 3), None);
    }
    for row in rows.get("triggers").unwrap_or(&empty) {
        // schema, name, table, timing, event, action
        let t = format!(
            "CREATE TRIGGER {} {} {} ON {} FOR EACH ROW {}",
            ident(&text(row, 1)),
            text(row, 3),
            text(row, 4),
            ident(&text(row, 2)),
            text(row, 5)
        );
        push(
            owners,
            (text(row, 0), "trigger", text(row, 1)),
            Some(t),
            None,
            None,
        );
    }
    for row in rows.get("events").unwrap_or(&empty) {
        let (schema, name) = (text(row, 0), text(row, 1));
        let t = texts
            .get(&(schema.clone(), "EVENT".into(), name.clone()))
            .cloned();
        let status = cell(row, 2).filter(|s| *s != "ENABLED").map(str::to_string);
        push(owners, (schema, "event", name), t, cell(row, 3), status);
    }
}

/// RFC 0157's rule for live catalogs: what the census counted, the read must hold. Tables, views,
/// procedures, functions, triggers and events.
pub fn reconcile(catalogs: &[OwnerCatalog]) -> Result<(), String> {
    for c in catalogs {
        let listed = c.listed();
        for (census, kind) in [
            ("TABLE", "table"),
            ("VIEW", "view"),
            ("PROCEDURE", "procedure"),
            ("FUNCTION", "function"),
            ("TRIGGER", "trigger"),
            ("EVENT", "event"),
        ] {
            let counted = c.census.get(census).map_or(0, |n| n.valid);
            let read = listed.get(kind).copied().unwrap_or(0);
            if counted != read {
                return Err(format!(
                    "database {}: information_schema counts {counted} {census} object(s) but the \
                     catalog read {read}; refusing a partial catalog",
                    c.owner
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<Option<String>> {
        cells
            .iter()
            .map(|c| (*c != "∅").then(|| c.to_string()))
            .collect()
    }

    fn fixture() -> (CatalogRows, BTreeMap<(String, String, String), String>) {
        let mut rows = CatalogRows::new();
        rows.insert(
            "tables".into(),
            vec![
                row(&[
                    "shop",
                    "film",
                    "BASE TABLE",
                    "InnoDB",
                    "utf8mb4_0900_ai_ci",
                    "Films",
                ]),
                row(&["shop", "film_list", "VIEW", "∅", "∅", "VIEW"]),
            ],
        );
        rows.insert(
            "columns".into(),
            vec![
                row(&[
                    "shop",
                    "film",
                    "film_id",
                    "smallint unsigned",
                    "NO",
                    "∅",
                    "auto_increment",
                    "",
                    "∅",
                    "∅",
                    "",
                ]),
                row(&[
                    "shop",
                    "film",
                    "rating",
                    "enum('G','PG-13')",
                    "YES",
                    "G",
                    "",
                    "MPAA rating",
                    "utf8mb4",
                    "utf8mb4_0900_ai_ci",
                    "",
                ]),
                row(&[
                    "shop",
                    "film",
                    "last_update",
                    "timestamp",
                    "NO",
                    "CURRENT_TIMESTAMP",
                    "DEFAULT_GENERATED on update CURRENT_TIMESTAMP",
                    "",
                    "∅",
                    "∅",
                    "",
                ]),
            ],
        );
        rows.insert(
            "views".into(),
            vec![row(&[
                "shop",
                "film_list",
                "select `shop`.`film`.`film_id` AS `film_id` from `shop`.`film`",
                "DEFINER",
            ])],
        );
        rows.insert(
            "keys".into(),
            vec![row(&["shop", "film", "PRIMARY", "film_id"])],
        );
        rows.insert("indexes".into(), vec![row(&["shop", "2"])]);
        rows.insert("foreign_keys".into(), vec![]);
        rows.insert("checks".into(), vec![]);
        rows.insert(
            "routines".into(),
            vec![row(&["shop", "film_in_stock", "PROCEDURE", ""])],
        );
        rows.insert(
            "triggers".into(),
            vec![row(&[
                "shop",
                "upd_film",
                "film",
                "AFTER",
                "UPDATE",
                "BEGIN\n  UPDATE film_text SET title = NEW.title WHERE film_id = OLD.film_id;\nEND",
            ])],
        );
        rows.insert("events".into(), vec![]);
        let texts = [(
            ("shop".to_string(), "PROCEDURE".to_string(), "film_in_stock".to_string()),
            "CREATE DEFINER=`root`@`%` PROCEDURE `film_in_stock`(IN p INT)\nREADS SQL DATA\nBEGIN\n  SELECT 1;\nEND".to_string(),
        )]
        .into();
        (rows, texts)
    }

    #[test]
    fn catalog_rows_become_live_objects_that_reconcile() {
        let (rows, texts) = fixture();
        let cats = normalize(&["shop".into()], &rows, &texts, &RedactionConfig::default());
        let c = &cats[0];
        reconcile(&cats).unwrap();
        assert_eq!(c.census["TABLE"].valid, 1);
        assert_eq!(c.census["VIEW"].valid, 1);
        assert_eq!(c.census["INDEX"].valid, 2);
        let film = c.objects.iter().find(|o| o.kind == "table").unwrap();
        assert_eq!(film.detail["comment"], "Films");
        let cols = film.detail["columns"].as_array().unwrap();
        assert_eq!(cols[0]["identity"], "AUTO_INCREMENT");
        assert_eq!(cols[1]["values"], json!(["G", "PG-13"]));
        assert_eq!(cols[1]["comment"], "MPAA rating");
        assert_eq!(cols[2]["on_update"], "current_timestamp");
        let t = c.objects.iter().find(|o| o.kind == "trigger").unwrap();
        assert!(
            t.detail["text"]
                .as_str()
                .unwrap()
                .starts_with("CREATE TRIGGER `upd_film` AFTER UPDATE ON `film` FOR EACH ROW BEGIN")
        );
        let p = c.objects.iter().find(|o| o.kind == "procedure").unwrap();
        assert!(
            p.detail["text"]
                .as_str()
                .unwrap()
                .contains("PROCEDURE `film_in_stock`")
        );
    }

    #[test]
    fn a_short_catalog_is_refused() {
        let (rows, texts) = fixture();
        let mut cats = normalize(&["shop".into()], &rows, &texts, &RedactionConfig::default());
        cats[0].objects.retain(|o| o.kind != "trigger");
        assert!(reconcile(&cats).unwrap_err().contains("TRIGGER"));
    }

    #[test]
    fn grants_decide_the_write_check() {
        let ro =
            write_check_result(
                &["GRANT SELECT, SHOW VIEW, PROCESS ON *.* TO `ekos_ro`@`%`".into()],
            );
        assert_eq!(ro["result"], "refused_by_server");
        let rw = write_check_result(&[
            "GRANT USAGE ON *.* TO `app`@`%`".into(),
            "GRANT SELECT, INSERT ON `shop`.* TO `app`@`%`".into(),
        ]);
        assert_eq!(rw["result"], "user_can_write");
        assert_eq!(rw["privileges"], json!(["INSERT"]));
        let role = write_check_result(&["GRANT `admin`@`%` TO `app`@`%`".into()]);
        assert_eq!(role["result"], "user_can_write");
        assert_eq!(
            not_visible(&["GRANT SELECT ON *.* TO `r`@`%`".into()]).len(),
            2
        );
        assert!(not_visible(&["GRANT ALL PRIVILEGES ON *.* TO `root`@`%`".into()]).is_empty());
    }

    #[test]
    fn literals_names_and_enum_values() {
        assert_eq!(literal("it's a\\b"), "'it''s a\\\\b'");
        assert_eq!(ident("we`ird"), "`we``ird`");
        assert_eq!(values_of("enum('a','b''c','')"), ["a", "b'c", ""]);
        assert_eq!(
            show_create("PROCEDURE", "shop", "p"),
            "SHOW CREATE PROCEDURE `shop`.`p`"
        );
    }
}
