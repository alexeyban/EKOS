//! `MySqlAnalyzerPass` — RFC 0323 §5.1: every stored program in a MySQL or MariaDB `.sql` file,
//! read by `ekos-mysqlpsm` into RFC 0163's procedural IR and written exactly the way
//! `PlSqlAnalyzerPass` and `TSqlAnalyzerPass` write theirs: one `Custom("Procedure")` with its
//! computed fidelity, one `Custom("ProcedureStatement")` per statement with its footprint,
//! `Contains` edges carrying the branch.
//!
//! - A trigger becomes a `Procedure` named after it (`returns: trigger`) and a `Custom("Trigger")`
//!   keyed `(file, table, name)` whose `function` names that body — the shape RFC 0210 gives an
//!   Oracle trigger. A MySQL trigger fires once per row (`FOR EACH ROW`), over `NEW` / `OLD`.
//! - An event becomes a `Procedure` named after it and a `Custom("ScheduledEvent")` keyed
//!   `(file, name)` carrying its schedule.
//! - A routine's `COMMENT '…'` characteristic is its description, as `COMMENT ON FUNCTION` is in
//!   PostgreSQL.
//!
//! Deterministic and side-effect-free, no LLM. Runs on files resolved to `mysql` or `mariadb`, on
//! the text as written (redacted): spans and lines cite the file.

use crate::plpgsql_analyzer::{ParsedRoutine, PlPgSqlStats, recover_parsed_routines};
use crate::sql_objects::{clip, file_kir_id};
use async_trait::async_trait;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{
    KirEvidence, KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind,
    SourceLocation,
};
use ekos_mysqlpsm::{Flavor, Routine, RoutineKind, read_script};
use ekos_plpgsql::line_of;
use serde_json::json;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Bumped whenever this pass's output changes for the same input.
pub(crate) const LOGIC_VERSION: &str = "mysql-analyzer/1";
const MAX_FRAGMENT: usize = 4096;

/// Per-file counters, for `ekos recover`'s summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MySqlStats {
    /// The routine counters, as for PL/pgSQL.
    pub routines: PlPgSqlStats,
    /// `Trigger` objects written.
    pub triggers: usize,
    /// `ScheduledEvent` objects written.
    pub events: usize,
    /// Statements in the file.
    pub statements: usize,
    /// Definitions whose header was not read.
    pub skipped: usize,
}

pub struct MySqlAnalyzerPass {
    pass_id: String,
    source_path: String,
    sql: String,
    flavor: Flavor,
    file_key: Option<String>,
    stats: Arc<Mutex<MySqlStats>>,
}

impl MySqlAnalyzerPass {
    pub fn new(source_path: impl Into<String>, sql: impl Into<String>, dialect_name: &str) -> Self {
        let source_path = source_path.into();
        Self {
            pass_id: format!("mysql-analyzer:{source_path}"),
            sql: sql.into(),
            source_path,
            flavor: Flavor::of(dialect_name),
            file_key: None,
            stats: Arc::new(Mutex::new(MySqlStats::default())),
        }
    }

    /// Attach every routine, trigger and event to its `File` object (`Contains`).
    pub fn with_file(mut self, file_key: impl Into<String>) -> Self {
        self.file_key = Some(file_key.into());
        self
    }

    pub fn stats_handle(&self) -> Arc<Mutex<MySqlStats>> {
        Arc::clone(&self.stats)
    }

    /// Files resolved to the MySQL dialect under either of its names.
    pub fn applies_to(dialect_name: &str) -> bool {
        matches!(dialect_name, "mysql" | "mariadb")
    }
}

#[async_trait]
impl CompilerPass for MySqlAnalyzerPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    fn cache_inputs(&self) -> Vec<String> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(LOGIC_VERSION.as_bytes());
        hasher.update(crate::plpgsql_analyzer::LOGIC_VERSION.as_bytes());
        hasher.update(crate::sql_predicates::PREDICATES_VERSION.as_bytes());
        hasher.update(format!("{:?}", self.flavor).as_bytes());
        hasher.update(self.source_path.as_bytes());
        hasher.update(self.file_key.as_deref().unwrap_or_default().as_bytes());
        hasher.update(self.sql.as_bytes());
        vec![hex::encode(hasher.finalize())]
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        let (graph, stats) = recover_mysql(
            &self.source_path,
            &self.sql,
            self.flavor,
            self.file_key.as_deref(),
        );
        *self.stats.lock().unwrap() = stats.clone();
        if graph.objects.is_empty() {
            return Ok(());
        }
        let knowledge = ekos_artifact::KnowledgeArtifact::new(&self.pass_id, vec![], graph);
        let json = serde_json::to_value(&knowledge)
            .map_err(|e| PassError::failed(format!("serialize KnowledgeArtifact: {e}")))?;
        ctx.artifact_store
            .write(&knowledge.id, &json)
            .map_err(|e| PassError::failed(format!("write artifact: {e}")))?;
        tracing::info!(
            pass = %self.pass_id,
            routines = stats.routines.routines,
            complete = stats.routines.complete,
            partial = stats.routines.partial,
            triggers = stats.triggers,
            events = stats.events,
            "mysql-analyzer complete"
        );
        Ok(())
    }
}

fn id(seed: String) -> KirId {
    KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, seed.as_bytes()))
}

/// Recover every stored program, trigger and event in one file. Pure.
pub fn recover_mysql(
    source_path: &str,
    sql: &str,
    flavor: Flavor,
    file_key: Option<&str>,
) -> (KirGraph, MySqlStats) {
    let script = read_script(sql, flavor);
    recover_mysql_routines(
        source_path,
        sql,
        file_key,
        &script.routines,
        MySqlStats {
            statements: script.statements,
            skipped: script.skipped.len(),
            ..Default::default()
        },
    )
}

/// [`recover_mysql`] over routines already read — shared with the live catalog, whose text is
/// `SHOW CREATE` output rather than a file.
pub(crate) fn recover_mysql_routines(
    source_path: &str,
    sql: &str,
    file_key: Option<&str>,
    routines: &[Routine],
    mut stats: MySqlStats,
) -> (KirGraph, MySqlStats) {
    let parsed = routines
        .iter()
        .map(|r| ParsedRoutine {
            ir: r.ir.clone(),
            offset: r.offset,
            text: &sql[r.offset..r.offset + r.len],
            header_len: Some(r.header_len),
        })
        .collect();
    let (mut graph, counts) = recover_parsed_routines(source_path, sql, file_key, parsed);
    stats.routines = counts;
    let file_id = file_key.map(file_kir_id);
    for r in routines {
        describe(&mut graph, source_path, sql, r);
        if add_binding(&mut graph, source_path, sql, r, file_id) {
            match r.kind {
                RoutineKind::Trigger => stats.triggers += 1,
                RoutineKind::Event => stats.events += 1,
                _ => {}
            }
        }
    }
    (graph, stats)
}

/// The routine's kind, definer, characteristics and `COMMENT`, on its `Procedure` object.
fn describe(graph: &mut KirGraph, source_path: &str, sql: &str, r: &Routine) {
    let start = r.offset;
    let Some(pos) = graph.objects.iter().position(|o| {
        matches!(&o.kind, ObjectKind::Custom(k) if k == "Procedure")
            && o.properties.get("span_start") == Some(&json!(start))
    }) else {
        return;
    };
    let kind = match r.kind {
        RoutineKind::Procedure => "procedure",
        RoutineKind::Function => "function",
        RoutineKind::Trigger => "trigger",
        RoutineKind::Event => "event",
    };
    let mut evidence = None;
    if let Some(text) = r.comment.as_deref().filter(|t| !t.trim().is_empty()) {
        let mut ev = KirEvidence::new(
            SourceLocation {
                path: source_path.to_string(),
                line: Some(line_of(sql, start)),
                column: None,
            },
            clip(&format!("COMMENT '{text}'"), MAX_FRAGMENT),
        );
        ev.id = id(format!("mysql:routine-comment:{source_path}:{start}"));
        evidence = Some(graph.add_evidence(ev));
    }
    let obj = &mut graph.objects[pos];
    obj.properties.insert("routine_kind".into(), json!(kind));
    if let Some(d) = &r.definer {
        obj.properties.insert("definer".into(), json!(d));
    }
    if !r.characteristics.is_empty() {
        obj.properties
            .insert("characteristics".into(), json!(r.characteristics));
    }
    if let (Some(text), Some(ev)) = (&r.comment, evidence) {
        obj.properties.insert("description".into(), json!(text));
        obj.evidence.push(ev);
    }
}

/// A trigger's or event's binding object. `false` when `r` is a procedure or function.
fn add_binding(
    graph: &mut KirGraph,
    source_path: &str,
    sql: &str,
    r: &Routine,
    file_id: Option<KirId>,
) -> bool {
    let name = &r.ir.signature.name;
    let line = line_of(sql, r.offset);
    let header = &sql[r.offset..r.offset + r.header_len.min(r.len)];
    let end = r.offset + r.len;
    let (kind, key, mut props) = match (&r.trigger, &r.event) {
        (Some(t), _) => (
            "Trigger",
            format!("trigger:{source_path}:{}:{name}", t.table),
            vec![
                ("table", json!(t.table)),
                ("function", json!(name)),
                ("timing", json!(t.timing)),
                ("events", json!(t.events)),
                // `FOR EACH ROW`: MySQL has no statement-level triggers.
                ("level", json!("ROW")),
                ("condition", serde_json::Value::Null),
                ("constraint", json!(false)),
                ("parsed", json!(true)),
                ("language", json!(ekos_mysqlpsm::LANGUAGE)),
                ("order", json!(t.order)),
            ],
        ),
        (None, Some(e)) => (
            "ScheduledEvent",
            format!("scheduled-event:{source_path}:{name}"),
            vec![
                ("function", json!(name)),
                ("schedule", json!(e.schedule)),
                ("on_completion", json!(e.on_completion)),
                ("status", json!(e.status)),
                ("language", json!(ekos_mysqlpsm::LANGUAGE)),
            ],
        ),
        _ => return false,
    };
    let mut evidence = KirEvidence::new(
        SourceLocation {
            path: source_path.to_string(),
            line: Some(line),
            column: None,
        },
        clip(header.trim_end(), MAX_FRAGMENT),
    );
    evidence.id = id(format!("{key}:evidence"));
    let evidence_id = graph.add_evidence(evidence);
    let mut obj = KirObject::new(name.clone(), ObjectKind::Custom(kind.into()));
    obj.id = id(key);
    props.extend([
        ("source_path", json!(source_path)),
        ("line", json!(line)),
        ("span_start", json!(r.offset)),
        ("span_end", json!(end)),
        (
            "source_span",
            json!({"start_line": line, "end_line": line_of(sql, end)}),
        ),
    ]);
    if let Some(c) = &r.comment {
        props.push(("description", json!(c)));
    }
    for (k, v) in props {
        obj.properties.insert(k.into(), v);
    }
    obj.evidence.push(evidence_id);
    if let Some(file_id) = file_id {
        graph.add_relationship(KirRelationship::deterministic(
            RelationshipKind::Contains,
            file_id,
            obj.id,
            "",
        ));
    }
    graph.add_object(obj);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const SRC: &str = "-- Sakila-shaped\nDELIMITER //\nCREATE DEFINER=`root`@`%` PROCEDURE rewards_report(IN min_purchases TINYINT UNSIGNED, OUT n INT)\n    READS SQL DATA\n    COMMENT 'Best customers'\nproc: BEGIN\n    DECLARE last_month_start DATE;\n    IF min_purchases = 0 THEN\n        SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'zero';\n        LEAVE proc;\n    END IF;\n    CREATE TEMPORARY TABLE tmpCustomer (customer_id SMALLINT UNSIGNED NOT NULL PRIMARY KEY);\n    INSERT INTO tmpCustomer (customer_id) SELECT p.customer_id FROM payment AS p GROUP BY customer_id;\n    SELECT COUNT(*) FROM tmpCustomer INTO n;\n    CALL log_report(n);\nEND //\nCREATE TRIGGER customer_create_date BEFORE INSERT ON customer FOR EACH ROW SET NEW.create_date = NOW() //\nCREATE EVENT purge ON SCHEDULE EVERY 1 DAY DO DELETE FROM rental_log WHERE at < NOW() //\nDELIMITER ;\n";

    fn custom<'a>(g: &'a KirGraph, kind: &str) -> Vec<&'a KirObject> {
        g.objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == kind))
            .collect()
    }

    fn strings(v: &Value) -> Vec<String> {
        serde_json::from_value(v.clone()).unwrap()
    }

    #[test]
    fn routines_triggers_and_events_are_written_like_plsql_ones() {
        let (g, stats) = recover_mysql("db/sakila.sql", SRC, Flavor::MySql, Some("db/sakila.sql"));
        let procs = custom(&g, "Procedure");
        let names: Vec<&str> = procs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["rewards_report", "customer_create_date", "purge"]);
        let p = procs[0];
        assert_eq!(p.properties["language"], "mysql");
        assert_eq!(p.properties["fidelity"], "statements");
        assert_eq!(p.properties["line"], 3);
        assert_eq!(p.properties["description"], "Best customers");
        assert_eq!(p.properties["routine_kind"], "procedure");
        assert_eq!(p.properties["definer"], "`root`@`%`");
        assert_eq!(
            p.properties["footprint"],
            "parsed",
            "{:?}",
            p.properties.get("footprint_errors")
        );
        assert!(strings(&p.properties["reads"]).contains(&"payment".to_string()));
        assert!(strings(&p.properties["calls"]).contains(&"log_report".to_string()));
        assert_eq!(stats.routines.complete, 3);

        let t = custom(&g, "Trigger")[0];
        assert_eq!(t.properties["table"], "customer");
        assert_eq!(t.properties["function"], "customer_create_date");
        assert_eq!(t.properties["level"], "ROW");
        assert_eq!(t.properties["events"], json!(["INSERT"]));
        let e = custom(&g, "ScheduledEvent")[0];
        assert_eq!(e.properties["schedule"], "EVERY 1 DAY");
        assert_eq!(strings(&procs[2].properties["writes"]), ["rental_log"]);
        assert_eq!((stats.triggers, stats.events), (1, 1));
        let contained = g
            .relationships
            .iter()
            .filter(|r| {
                r.kind == RelationshipKind::Contains && r.from == file_kir_id("db/sakila.sql")
            })
            .count();
        assert_eq!(
            contained, 5,
            "three routines, a trigger and an event hang off the file"
        );
    }

    #[test]
    fn output_is_deterministic() {
        let (a, _) = recover_mysql("p.sql", SRC, Flavor::MySql, Some("p.sql"));
        let (b, _) = recover_mysql("p.sql", SRC, Flavor::MySql, Some("p.sql"));
        let ids = |g: &KirGraph| g.objects.iter().map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
    }

    #[test]
    fn only_mysql_files() {
        assert!(MySqlAnalyzerPass::applies_to("mysql"));
        assert!(MySqlAnalyzerPass::applies_to("mariadb"));
        assert!(!MySqlAnalyzerPass::applies_to("postgres"));
    }
}
