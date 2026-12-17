//! RFC 0323 — MySQL and MariaDB views, routines, triggers and events from the live catalog, for
//! `OracleCatalogPass` under `CatalogDialect::MySql`.
//!
//! The plugin hands over each routine's and event's `SHOW CREATE` statement and each trigger
//! written as `CREATE TRIGGER … FOR EACH ROW <action>`. All are read by `ekos-mysqlpsm` into RFC
//! 0163's procedural IR and written by the same emitter as a script's (`MySqlAnalyzerPass`), so a
//! routine from the catalog has statements, branches and footprints like one from a file. A
//! definition the user may not read (`SHOW CREATE` gives NULL) is a `Procedure` at **signature**
//! fidelity, never guessed.
//!
//! Pure; no connection, no LLM.

use crate::mysql_analyzer::{MySqlStats, recover_mysql_routines};
use crate::plpgsql_analyzer::{ParsedRoutine, PlPgSqlStats, recover_parsed_routines};
use crate::plsql_analyzer::PlSqlStats;
use ekos_kir::KirGraph;
use ekos_mysqlpsm::{Flavor, read_routine};
use ekos_plpgsql::{ProcSignature, ProcedureIr};
use serde_json::Value;

/// Bump when this module's output changes for the same catalog; the catalog pass folds it into
/// its cache key.
pub const LOGIC_VERSION: &str = "mysql-routines/1";

/// A catalog view as a script: `information_schema.VIEWS` holds the query only (names
/// backticked and database-qualified), so the head is restored with the catalog's name.
pub fn view_sql(name: &str, definition: &str) -> Option<String> {
    let query = definition.trim().trim_end_matches(';');
    if query.is_empty() {
        return None;
    }
    Some(format!(
        "CREATE VIEW `{}` AS {query}\n;\n",
        name.replace('`', "``")
    ))
}

/// One routine, trigger or event of kind `kind` named `name`, from its catalog `detail`.
pub fn recover_routine(
    target: &str,
    kind: &str,
    name: &str,
    detail: &Value,
) -> (KirGraph, PlSqlStats) {
    let Some(text) = detail["text"].as_str() else {
        return signature_only(target, kind, name);
    };
    let sql = format!("{}\n", text.trim_end().trim_end_matches(';'));
    let Ok(mut routine) = read_routine(&sql, Flavor::MySql) else {
        return signature_only(target, kind, name);
    };
    routine.offset = 0;
    let (graph, s) = recover_mysql_routines(
        target,
        &sql,
        None,
        std::slice::from_ref(&routine),
        MySqlStats::default(),
    );
    (graph, stats(&s))
}

fn stats(s: &MySqlStats) -> PlSqlStats {
    PlSqlStats {
        routines: s.routines.clone(),
        triggers: s.triggers,
        ..Default::default()
    }
}

/// A routine whose definition was not read: its name and kind, nothing more.
fn signature_only(target: &str, kind: &str, name: &str) -> (KirGraph, PlSqlStats) {
    let returns = matches!(kind, "trigger").then(|| "trigger".to_string());
    let ir = ProcedureIr::signature_only(ProcSignature {
        name: name.to_string(),
        arguments: vec![],
        returns,
        language: ekos_mysqlpsm::LANGUAGE.to_string(),
    });
    let text = format!("-- {kind} {name}: definition not readable\n");
    let parsed = vec![ParsedRoutine {
        ir,
        offset: 0,
        text: &text,
        header_len: None,
    }];
    let (graph, routines): (KirGraph, PlPgSqlStats) =
        recover_parsed_routines(target, &text, None, parsed);
    (
        graph,
        PlSqlStats {
            routines,
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_kir::ObjectKind;
    use serde_json::json;

    fn kinds(g: &KirGraph, kind: &str) -> usize {
        g.objects
            .iter()
            .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == kind))
            .count()
    }

    #[test]
    fn catalog_definitions_are_read_statement_by_statement() {
        let detail = json!({ "text": "CREATE DEFINER=`root`@`%` PROCEDURE `film_in_stock`(IN p_film_id INT, OUT p_film_count INT)\n    READS SQL DATA\nBEGIN\n     SELECT inventory_id FROM inventory WHERE film_id = p_film_id;\n     SELECT COUNT(*) FROM inventory WHERE film_id = p_film_id INTO p_film_count;\nEND" });
        let (g, s) = recover_routine(
            "mysql://srv/sakila/procedure/film_in_stock",
            "procedure",
            "film_in_stock",
            &detail,
        );
        assert_eq!(s.routines.complete, 1);
        assert_eq!(kinds(&g, "ProcedureStatement"), 2);
        let trig = json!({ "text": "CREATE TRIGGER `ins_film` AFTER INSERT ON `film` FOR EACH ROW BEGIN\n    INSERT INTO film_text (film_id, title) VALUES (new.film_id, new.title);\n  END" });
        let (g, s) = recover_routine(
            "mysql://srv/sakila/trigger/ins_film",
            "trigger",
            "ins_film",
            &trig,
        );
        assert_eq!((s.triggers, kinds(&g, "Trigger")), (1, 1));
    }

    #[test]
    fn an_unreadable_definition_stays_a_signature() {
        let (g, s) = recover_routine("t", "function", "f", &json!({ "text_unavailable": true }));
        assert_eq!(s.routines.routines, 1);
        assert_eq!(s.routines.complete, 0);
        let p = g.objects.iter().find(|o| o.name == "f").unwrap();
        assert_eq!(p.properties["fidelity"], "signature");
    }

    #[test]
    fn a_view_is_re_headed() {
        assert_eq!(
            view_sql(
                "film_list",
                "select `s`.`film`.`film_id` AS `film_id` from `s`.`film`"
            )
            .unwrap(),
            "CREATE VIEW `film_list` AS select `s`.`film`.`film_id` AS `film_id` from `s`.`film`\n;\n"
        );
        assert!(view_sql("v", "  ").is_none());
    }
}
