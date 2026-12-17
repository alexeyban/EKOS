//! `TSqlAnalyzerPass` — RFC 0321 §2.3: every T-SQL routine in a SQL Server `.sql` file, read by
//! `ekos-tsql` into RFC 0163's procedural IR and written exactly the way `PlSqlAnalyzerPass` writes
//! a PL/SQL routine: one `Custom("Procedure")` with its computed fidelity, one
//! `Custom("ProcedureStatement")` per statement with its footprint, `Contains` edges carrying the
//! branch.
//!
//! A DML trigger becomes a `Procedure` named after it (`returns: trigger`) and a `Custom("Trigger")`
//! keyed `(file, table, name)` whose `function` names that body, the shape RFC 0210 gives an Oracle
//! trigger. A T-SQL trigger fires once per statement, over `inserted` / `deleted`, so its `level`
//! is `STATEMENT`.
//!
//! Deterministic and side-effect-free, no LLM. Runs on files resolved to `mssql`, `tsql` or
//! `synapse`, on the text as written (redacted): spans and lines cite the file.

use crate::plpgsql_analyzer::{ParsedRoutine, PlPgSqlStats, recover_parsed_routines};
use crate::sql_objects::{clip, file_kir_id};
use async_trait::async_trait;
use ekos_compiler_core::pass::{CompilerPass, PassContext, PassError};
use ekos_kir::{
    KirEvidence, KirGraph, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind,
    SourceLocation,
};
use ekos_plpgsql::line_of;
use ekos_tsql::{Routine, read_script};
use serde_json::json;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Bumped whenever this pass's output changes for the same input.
pub(crate) const LOGIC_VERSION: &str = "tsql-analyzer/1";
const MAX_FRAGMENT: usize = 4096;

/// Per-file counters, for `ekos recover`'s summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TSqlStats {
    /// The routine counters, as for PL/pgSQL.
    pub routines: PlPgSqlStats,
    /// `Trigger` objects written.
    pub triggers: usize,
    /// `GO`-separated batches read.
    pub batches: usize,
    /// Procedural batches that define nothing (deployment logic): counted, not recovered.
    pub anonymous_batches: usize,
    /// Routine definitions whose header was not read.
    pub skipped: usize,
}

pub struct TSqlAnalyzerPass {
    pass_id: String,
    source_path: String,
    sql: String,
    file_key: Option<String>,
    stats: Arc<Mutex<TSqlStats>>,
}

impl TSqlAnalyzerPass {
    pub fn new(source_path: impl Into<String>, sql: impl Into<String>) -> Self {
        let source_path = source_path.into();
        Self {
            pass_id: format!("tsql-analyzer:{source_path}"),
            sql: sql.into(),
            source_path,
            file_key: None,
            stats: Arc::new(Mutex::new(TSqlStats::default())),
        }
    }

    /// Attach every routine and trigger to its `File` object (`Contains`).
    pub fn with_file(mut self, file_key: impl Into<String>) -> Self {
        self.file_key = Some(file_key.into());
        self
    }

    pub fn stats_handle(&self) -> Arc<Mutex<TSqlStats>> {
        Arc::clone(&self.stats)
    }

    /// Files resolved to SQL Server's dialects (the registry's three keys for `MsSqlDialect`).
    pub fn applies_to(dialect_name: &str) -> bool {
        matches!(dialect_name, "mssql" | "tsql" | "synapse")
    }
}

#[async_trait]
impl CompilerPass for TSqlAnalyzerPass {
    fn name(&self) -> &str {
        &self.pass_id
    }

    fn cache_inputs(&self) -> Vec<String> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(LOGIC_VERSION.as_bytes());
        hasher.update(crate::plpgsql_analyzer::LOGIC_VERSION.as_bytes());
        hasher.update(crate::sql_predicates::PREDICATES_VERSION.as_bytes());
        hasher.update(self.source_path.as_bytes());
        hasher.update(self.file_key.as_deref().unwrap_or_default().as_bytes());
        hasher.update(self.sql.as_bytes());
        vec![hex::encode(hasher.finalize())]
    }

    async fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError> {
        let (graph, stats) = recover_tsql(&self.source_path, &self.sql, self.file_key.as_deref());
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
            "tsql-analyzer complete"
        );
        Ok(())
    }
}

/// Recover every T-SQL routine and trigger in one file. Pure.
pub fn recover_tsql(source_path: &str, sql: &str, file_key: Option<&str>) -> (KirGraph, TSqlStats) {
    let script = read_script(sql);
    let parsed = script
        .routines
        .iter()
        .map(|r| ParsedRoutine {
            ir: r.ir.clone(),
            offset: r.offset,
            text: &sql[r.offset..r.offset + r.len],
            header_len: Some(r.header_len),
        })
        .collect();
    let (mut graph, routines) = recover_parsed_routines(source_path, sql, file_key, parsed);
    let mut stats = TSqlStats {
        routines,
        batches: script.batches,
        anonymous_batches: script.anonymous_batches,
        skipped: script.skipped.len(),
        ..Default::default()
    };
    let file_id = file_key.map(file_kir_id);
    for r in &script.routines {
        if add_trigger(&mut graph, source_path, sql, r, file_id) {
            stats.triggers += 1;
        }
    }
    (graph, stats)
}

/// The values a T-SQL trigger binding carries, shared by the file and catalog readers.
pub(crate) fn trigger_properties(
    table: &str,
    function: &str,
    timing: &str,
    events: &[String],
) -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("table", json!(table)),
        ("function", json!(function)),
        ("timing", json!(timing)),
        ("events", json!(events)),
        // A T-SQL DML trigger fires once per statement, over `inserted` / `deleted`.
        ("level", json!("STATEMENT")),
        ("condition", serde_json::Value::Null),
        ("constraint", json!(false)),
        ("parsed", json!(true)),
        ("language", json!("tsql")),
    ]
}

/// A trigger's binding, in `TriggerAnalyzerPass`'s shape. `false` when `r` is not a DML trigger.
fn add_trigger(
    graph: &mut KirGraph,
    source_path: &str,
    sql: &str,
    r: &Routine,
    file_id: Option<KirId>,
) -> bool {
    let Some(t) = &r.trigger else {
        return false;
    };
    let name = &r.ir.signature.name;
    let key = format!("{source_path}:{}:{name}", t.table);
    let id = |seed: String| KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, seed.as_bytes()));
    let line = line_of(sql, r.offset);
    let header = &sql[r.offset..r.offset + r.header_len.min(r.len)];
    let mut evidence = KirEvidence::new(
        SourceLocation {
            path: source_path.to_string(),
            line: Some(line),
            column: None,
        },
        clip(header.trim_end(), MAX_FRAGMENT),
    );
    evidence.id = id(format!("trigger-evidence:{key}"));
    let evidence_id = graph.add_evidence(evidence);

    let mut obj = KirObject::new(name.clone(), ObjectKind::Custom("Trigger".into()));
    obj.id = id(format!("trigger:{key}"));
    let end = r.offset + r.len;
    let mut props = trigger_properties(&t.table, name, &t.timing, &t.events);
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

    const SRC: &str = "SET ANSI_NULLS ON\r\nGO\r\nCREATE PROCEDURE [Sales].[CloseOrder] @id int\r\nAS\r\nBEGIN\r\n    SET NOCOUNT ON\r\n    UPDATE [Sales].[Orders] SET Status = 9 WHERE OrderID = @id\r\n    INSERT INTO #t (id) SELECT OrderID FROM Sales.OrderLines WHERE OrderID = @id\r\n    IF @@ROWCOUNT = 0\r\n        RAISERROR ('no lines', 16, 1)\r\n    EXEC dbo.uspLog @id\r\nEND\r\nGO\r\nCREATE TRIGGER Sales.tOrders ON Sales.Orders AFTER UPDATE AS\r\nINSERT INTO Sales.OrderAudit (OrderID) SELECT OrderID FROM inserted\r\nGO\r\n";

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
    fn routines_and_triggers_are_written_like_plsql_ones() {
        let (g, stats) = recover_tsql("db/sales.sql", SRC, Some("db/sales.sql"));
        let procs = custom(&g, "Procedure");
        let names: Vec<&str> = procs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Sales.CloseOrder", "Sales.tOrders"]);
        let p = procs[0];
        assert_eq!(p.properties["language"], "tsql");
        assert_eq!(p.properties["fidelity"], "statements");
        assert_eq!(p.properties["line"], 3);
        assert_eq!(
            p.properties["footprint"],
            "parsed",
            "{:?}",
            p.properties.get("footprint_errors")
        );
        assert_eq!(
            strings(&p.properties["writes"]),
            ["Sales.Orders"],
            "#t is not a relation"
        );
        assert_eq!(strings(&p.properties["reads"]), ["sales.orderlines"]);
        assert!(strings(&p.properties["calls"]).contains(&"dbo.usplog".to_string()));
        assert_eq!(stats.routines.complete, 2);
        assert_eq!(stats.batches, 4);

        let t = &custom(&g, "Trigger")[0];
        assert_eq!(t.properties["table"], "Sales.Orders");
        assert_eq!(t.properties["function"], "Sales.tOrders");
        assert_eq!(t.properties["events"], json!(["UPDATE"]));
        assert_eq!(t.properties["level"], "STATEMENT");
        let body = procs[1];
        assert_eq!(body.properties["returns"], "trigger");
        assert_eq!(strings(&body.properties["writes"]), ["sales.orderaudit"]);
        assert!(
            strings(&body.properties["reads"]).is_empty(),
            "inserted is a pseudo-table"
        );

        let statements = custom(&g, "ProcedureStatement");
        assert_eq!(
            statements.len(),
            7,
            "five in the procedure, its IF's RAISERROR, one in the trigger"
        );
        let raise = statements
            .iter()
            .find(|s| s.properties["stmt"] == "raise")
            .unwrap();
        assert_eq!(raise.properties["level"], "exception");
        assert_eq!(raise.properties["line"], 10);
        let contained = g
            .relationships
            .iter()
            .filter(|r| {
                r.kind == RelationshipKind::Contains && r.from == file_kir_id("db/sales.sql")
            })
            .count();
        assert_eq!(contained, 3, "two routines and a trigger hang off the file");
    }

    /// RFC 0321: a procedure's `MS_Description` is its description, as `COMMENT ON` is in PostgreSQL.
    #[test]
    fn a_routine_takes_its_ms_description() {
        let src = "CREATE PROCEDURE [dbo].[uspLogError] AS SELECT 1\nGO\nEXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Logs error information.', @level0type=N'SCHEMA', @level0name=N'dbo', @level1type=N'PROCEDURE', @level1name=N'uspLogError';\nEXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Output parameter.', @level0type=N'SCHEMA', @level0name=N'dbo', @level1type=N'PROCEDURE', @level1name=N'uspLogError', @level2type=N'PARAMETER', @level2name=N'@ErrorLogID';";
        let (g, _) = recover_tsql("aw.sql", src, None);
        assert_eq!(
            custom(&g, "Procedure")[0].properties["description"],
            "Logs error information."
        );
    }

    #[test]
    fn output_is_deterministic() {
        let (a, _) = recover_tsql("p.sql", SRC, Some("p.sql"));
        let (b, _) = recover_tsql("p.sql", SRC, Some("p.sql"));
        let ids = |g: &KirGraph| g.objects.iter().map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
    }

    #[test]
    fn only_sql_server_files() {
        assert!(TSqlAnalyzerPass::applies_to("mssql"));
        assert!(TSqlAnalyzerPass::applies_to("tsql"));
        assert!(TSqlAnalyzerPass::applies_to("synapse"));
        assert!(!TSqlAnalyzerPass::applies_to("postgres"));
        assert!(!TSqlAnalyzerPass::applies_to("oracle"));
    }
}
