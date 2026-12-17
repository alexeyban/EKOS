//! RFC 0321 §2.2 — what one T-SQL statement reads, writes and calls.
//!
//! The statement is parsed with `sqlparser`'s `MsSqlDialect` and walked by the same collector
//! PL/pgSQL uses ([`statement_footprint_in`]). What T-SQL adds:
//!
//! - temporary tables (`#t`, `##t`), table variables (`@t`) and a trigger's `inserted` / `deleted`
//!   are not relations of the database and are dropped;
//! - `INSERT [INTO] t [(cols)] EXEC proc …`, which the grammar does not hold, is a write to `t`
//!   and a call of `proc`;
//! - `EXEC proc …` is a call (read from the IR's `Perform`, see [`call`]).

use crate::plpgsql_footprint::{Footprint, statement_footprint_in};
use ekos_tsql::lex::{Kind, tokens};
use sqlparser::ast::{FromTable, ObjectName, SetExpr, Statement, TableFactor, TableWithJoins};
use sqlparser::dialect::MsSqlDialect;
use sqlparser::parser::Parser;
use std::collections::BTreeSet;

/// Whether `name` (as the footprint writes it) is a relation of the database.
fn is_relation(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    let pseudo = !name.contains('.')
        && (last.eq_ignore_ascii_case("inserted") || last.eq_ignore_ascii_case("deleted"));
    !(name.starts_with('#') || name.starts_with('@') || last.starts_with('#') || pseudo)
}

fn clean(fp: &mut Footprint) {
    for set in [
        &mut fp.reads,
        &mut fp.writes,
        &mut fp.inserts,
        &mut fp.updates,
        &mut fp.deletes,
    ] {
        set.retain(|n| is_relation(n));
    }
    fp.update_sets.retain(|n, _| is_relation(n));
    fp.delete_shapes.retain(|n, _| is_relation(n));
}

/// The footprint of one complete T-SQL statement.
pub fn statement(sql: &str) -> Footprint {
    // `OPTION (…)`, hints, `FOR SYSTEM_TIME`, `OUTPUT … INTO` and the other T-SQL forms
    // `sqlparser` lacks (`ekos_tsql::ddl::dml_for_parser`).
    let (prepared, output_into) = ekos_tsql::ddl::dml_for_parser(sql);
    let mut fp = statement_footprint_in(&MsSqlDialect {}, &prepared);
    if !fp.errors.is_empty()
        && let Some(f) = insert_exec(&prepared)
    {
        fp = f;
    }
    for (alias, table) in target_aliases(&prepared) {
        rename(&mut fp, &alias, &table);
    }
    if let Some(t) = output_into {
        fp.writes.insert(t.clone());
        fp.inserts.insert(t);
    }
    // A recursive CTE names itself inside its own definition: not a relation.
    let ctes = cte_names(&prepared);
    fp.reads.retain(|r| !ctes.contains(&r.to_ascii_lowercase()));
    clean(&mut fp);
    fp
}

/// The names a statement's `WITH` defines, lower-cased: `WITH a [(cols)] AS (…), b AS (…)`.
fn cte_names(sql: &str) -> BTreeSet<String> {
    let toks = tokens(sql);
    let mut out = BTreeSet::new();
    let close = |mut i: usize| {
        let mut depth = 0i32;
        while i < toks.len() {
            if toks[i].is_punct(sql, b'(') {
                depth += 1;
            } else if toks[i].is_punct(sql, b')') {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            i += 1;
        }
        i
    };
    let mut i = 0;
    while i < toks.len() {
        let starts = toks[i].is(sql, "WITH")
            || (toks[i].is_punct(sql, b',') && i > 0 && toks[i - 1].is_punct(sql, b')'));
        if starts && let Some(name) = toks.get(i + 1) {
            let mut j = i + 2;
            if toks.get(j).is_some_and(|t| t.is_punct(sql, b'(')) {
                j = close(j);
            }
            if toks.get(j).is_some_and(|t| t.is(sql, "AS"))
                && toks.get(j + 1).is_some_and(|t| t.is_punct(sql, b'('))
                && matches!(name.kind, Kind::Word | Kind::Quoted)
            {
                out.insert(name.name(sql).to_ascii_lowercase());
                i = close(j + 1);
                continue;
            }
        }
        i += 1;
    }
    out
}

/// A name as the footprint writes it: an unquoted part lower-cased, a quoted one as written.
fn footprint_name(n: &ObjectName) -> String {
    n.0.iter()
        .map(|i| {
            if i.quote_style.is_some() {
                i.value.clone()
            } else {
                i.value.to_ascii_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// T-SQL's `UPDATE c SET … FROM #t AS c` and `DELETE c FROM t AS c`: the target is an alias of a
/// table in the `FROM` clause. `(alias, table)` as the footprint writes names.
fn target_aliases(sql: &str) -> Vec<(String, String)> {
    let Ok(stmts) = Parser::parse_sql(&MsSqlDialect {}, sql) else {
        return Vec::new();
    };
    let aliases = |from: &[&TableWithJoins]| -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut add = |f: &TableFactor| {
            if let TableFactor::Table {
                name,
                alias: Some(a),
                ..
            } = f
            {
                out.push((a.name.value.to_ascii_lowercase(), footprint_name(name)));
            }
        };
        for t in from {
            add(&t.relation);
            for j in &t.joins {
                add(&j.relation);
            }
        }
        out
    };
    let resolve = |target: &ObjectName, known: &[(String, String)]| {
        if target.0.len() != 1 {
            return None;
        }
        let written = target.0[0].value.to_ascii_lowercase();
        known
            .iter()
            .find(|(a, _)| *a == written)
            .map(|(_, t)| (footprint_name(target), t.clone()))
    };
    let mut out = Vec::new();
    // `WITH c AS (…) UPDATE t …` is a query whose body is the `UPDATE`.
    let unwrapped: Vec<&Statement> = stmts
        .iter()
        .map(|s| match s {
            Statement::Query(q) => match q.body.as_ref() {
                SetExpr::Update(u) | SetExpr::Insert(u) => u,
                _ => s,
            },
            _ => s,
        })
        .collect();
    for s in unwrapped {
        match s {
            Statement::Update {
                table,
                from: Some(from),
                ..
            } => {
                if let TableFactor::Table {
                    name, alias: None, ..
                } = &table.relation
                {
                    out.extend(resolve(name, &aliases(&[from])));
                }
            }
            Statement::Delete(d) => {
                let from: Vec<&TableWithJoins> = match &d.from {
                    FromTable::WithFromKeyword(f) | FromTable::WithoutKeyword(f) => {
                        f.iter().collect()
                    }
                };
                let known = aliases(&from);
                for t in &d.tables {
                    out.extend(resolve(t, &known));
                }
            }
            _ => {}
        }
    }
    out
}

/// `alias` → `table` in every written-to set.
fn rename(fp: &mut Footprint, alias: &str, table: &str) {
    for set in [&mut fp.writes, &mut fp.updates, &mut fp.deletes] {
        if set.remove(alias) {
            set.insert(table.to_string());
        }
    }
    if let Some(cols) = fp.update_sets.remove(alias) {
        fp.update_sets
            .entry(table.to_string())
            .or_default()
            .extend(cols);
    }
    if let Some(shapes) = fp.delete_shapes.remove(alias) {
        fp.delete_shapes
            .entry(table.to_string())
            .or_default()
            .extend(shapes);
    }
    // The aliased table is also read, by the `FROM` that names it: the collector saw it there.
}

/// The footprint of an expression, read as T-SQL evaluates it: `SELECT <expr>`.
pub fn expression(expr: &str) -> Footprint {
    statement(&format!("SELECT {expr}"))
}

/// `name` → its dotted name as the footprint writes names: brackets removed, an unquoted part
/// lower-cased.
fn dotted(src: &str, toks: &[ekos_tsql::lex::Tok]) -> Option<String> {
    let mut parts = Vec::new();
    let mut i = 0;
    loop {
        let t = toks.get(i)?;
        match t.kind {
            Kind::Word => parts.push(t.text(src).to_ascii_lowercase()),
            Kind::Quoted => parts.push(t.name(src)),
            _ => return None,
        }
        if toks.get(i + 1).is_some_and(|n| n.is_punct(src, b'.')) {
            i += 2;
        } else {
            return Some(parts.join("."));
        }
    }
}

/// The procedure an `EXEC` (the IR's `Perform`, its text after `EXEC`) calls: `dbo.p @a = 1`,
/// `@rc = dbo.p 5`.
pub fn call(perform: &str) -> Footprint {
    let toks = tokens(perform);
    let mut at = 0;
    if toks
        .first()
        .is_some_and(|t| t.text(perform).starts_with('@'))
        && toks.get(1).is_some_and(|t| t.is_punct(perform, b'='))
    {
        at = 2;
    }
    let mut fp = Footprint {
        fragments: 1,
        ..Default::default()
    };
    if let Some(name) = dotted(perform, &toks[at.min(toks.len())..]) {
        fp.calls.insert(name);
    }
    // Arguments are values: `@p = (SELECT …)` is not allowed, so they hold no relation.
    fp
}

/// `INSERT [INTO] t [(cols)] EXEC[UTE] proc …`.
fn insert_exec(sql: &str) -> Option<Footprint> {
    let toks = tokens(sql);
    if !toks.first()?.is(sql, "INSERT") {
        return None;
    }
    let mut i = 1;
    if toks.get(i)?.is(sql, "INTO") {
        i += 1;
    }
    let target_start = i;
    // `name ( . name )*`
    while toks
        .get(i)
        .is_some_and(|t| matches!(t.kind, Kind::Word | Kind::Quoted))
    {
        i += 1;
        if toks.get(i).is_some_and(|t| t.is_punct(sql, b'.')) {
            i += 1;
        } else {
            break;
        }
    }
    let target = dotted(sql, &toks[target_start..i])?;
    if toks.get(i).is_some_and(|t| t.is_punct(sql, b'(')) {
        let mut depth = 0;
        while let Some(t) = toks.get(i) {
            if t.is_punct(sql, b'(') {
                depth += 1;
            } else if t.is_punct(sql, b')') {
                depth -= 1;
                if depth == 0 {
                    i += 1;
                    break;
                }
            }
            i += 1;
        }
    }
    let exec = toks.get(i)?;
    if !(exec.is(sql, "EXEC") || exec.is(sql, "EXECUTE")) {
        return None;
    }
    let rest = &sql[toks.get(i + 1)?.start..];
    let mut fp = call(rest);
    if toks.get(i + 1).is_some_and(|t| t.is_punct(sql, b'(')) {
        // `INSERT t EXEC (@sql)`: the procedure is built at run time.
        fp.calls.clear();
    }
    fp.writes.insert(target.clone());
    fp.inserts.insert(target);
    Some(fp)
}

/// Heads of T-SQL statements that touch no relation by construction: session options,
/// transaction control, context switches.
pub fn touches_nothing(sql: &str) -> bool {
    let toks = tokens(sql);
    let Some(first) = toks.first() else {
        return true;
    };
    let word = first.text(sql).to_ascii_uppercase();
    match word.as_str() {
        "SET" => toks.get(1).is_none_or(|t| !t.text(sql).starts_with('@')),
        "BEGIN" | "COMMIT" | "ROLLBACK" | "SAVE" | "WAITFOR" | "USE" | "REVERT" | "CHECKPOINT"
        | "RECONFIGURE" | "KILL" | "SHUTDOWN" | "SETUSER" | "DBCC" | "GRANT" | "REVOKE"
        | "DENY" => true,
        // DDL changes definitions, not rows: `ALTER TABLE t SET (SYSTEM_VERSIONING = OFF)`,
        // `CREATE TABLE #work`, `DROP TRIGGER`, `DISABLE TRIGGER`.
        "CREATE" | "ALTER" | "DROP" | "ENABLE" | "DISABLE" => true,
        "EXEC" | "EXECUTE" => toks.get(1).is_some_and(|t| t.is(sql, "AS")),
        _ => false,
    }
}

/// The names in `set` that are relations, for callers holding plain name sets.
pub fn relations(set: &BTreeSet<String>) -> BTreeSet<String> {
    set.iter().filter(|n| is_relation(n)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_tables_table_variables_and_pseudo_tables_are_not_relations() {
        let fp = statement(
            "INSERT INTO #work (id) SELECT i.id FROM inserted i JOIN [Sales].[Orders] o ON o.id = i.id JOIN @ids x ON x.id = o.id",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert_eq!(fp.reads.iter().collect::<Vec<_>>(), ["Sales.Orders"]);
        assert!(fp.writes.is_empty(), "{:?}", fp.writes);
    }

    #[test]
    fn insert_exec_is_a_write_and_a_call() {
        let fp = statement("INSERT INTO dbo.Log (a, b) EXEC [dbo].[uspX] @p = 1");
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(fp.writes.contains("dbo.log"), "{:?}", fp.writes);
        assert!(fp.calls.contains("dbo.uspX"), "{:?}", fp.calls);
        let tmp = statement("INSERT #r EXEC dbo.q");
        assert!(tmp.writes.is_empty() && tmp.calls.contains("dbo.q"));
    }

    #[test]
    fn an_update_or_delete_through_an_alias_writes_the_aliased_table() {
        let fp = statement(
            "UPDATE cc SET cc.Name = c.Name FROM #Changes AS cc JOIN Application.Cities AS c ON c.ID = cc.ID",
        );
        assert!(fp.writes.is_empty(), "{:?}", fp.writes);
        let fp = statement("UPDATE o SET o.Status = 1 FROM Sales.Orders AS o WHERE o.ID = @id");
        assert_eq!(fp.writes.iter().collect::<Vec<_>>(), ["sales.orders"]);
        assert!(
            fp.update_sets.contains_key("sales.orders"),
            "{:?}",
            fp.update_sets
        );
        let fp = statement(
            "DELETE l FROM Sales.OrderLines AS l JOIN Sales.Orders o ON o.ID = l.OrderID",
        );
        assert_eq!(fp.deletes.iter().collect::<Vec<_>>(), ["sales.orderlines"]);
    }

    #[test]
    fn t_sql_only_clauses_still_give_a_footprint() {
        let fp = statement(
            "WITH b AS (SELECT p.ProductID FROM Production.BillOfMaterials p) SELECT * FROM b JOIN Production.Product x ON 1 = 1 OPTION (MAXRECURSION 25)",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(fp.reads.contains("production.product"), "{:?}", fp.reads);
        let fp = statement(
            "UPDATE Sales.Orders SET Total += 1 OUTPUT inserted.ID INTO dbo.Audit WHERE ID = @id",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(
            fp.writes.contains("dbo.Audit") && fp.writes.contains("sales.orders"),
            "{:?}",
            fp.writes
        );
        let fp = statement(
            "SELECT * FROM Application.People FOR SYSTEM_TIME AS OF @asOf WHERE PersonID = 1",
        );
        assert!(fp.reads.contains("application.people"), "{:?}", fp);
    }

    #[test]
    fn a_recursive_cte_and_an_update_after_a_cte() {
        let fp = statement(
            "WITH [BOM_cte](a, b) AS (SELECT a, b FROM Production.BOM UNION ALL SELECT c.a, c.b FROM [BOM_cte] c JOIN Production.BOM p ON p.a = c.b) SELECT * FROM [BOM_cte]",
        );
        assert_eq!(
            fp.reads.iter().collect::<Vec<_>>(),
            ["production.bom"],
            "{:?}",
            fp.errors
        );
        let fp = statement(
            "WITH t AS (SELECT StockItemID, SUM(q) AS n FROM Sales.InvoiceLines GROUP BY StockItemID) UPDATE sih SET sih.Qty -= t.n FROM Warehouse.Holdings AS sih JOIN t ON t.StockItemID = sih.StockItemID",
        );
        assert_eq!(
            fp.writes.iter().collect::<Vec<_>>(),
            ["warehouse.holdings"],
            "{:?}",
            fp.errors
        );
    }

    #[test]
    fn exec_names_its_procedure() {
        assert!(
            call("[dbo].[uspPrintError]")
                .calls
                .contains("dbo.uspPrintError")
        );
        assert!(call("@rc = Sales.p 5, @x OUTPUT").calls.contains("sales.p"));
    }

    #[test]
    fn session_statements_touch_nothing() {
        for s in [
            "SET NOCOUNT ON",
            "BEGIN TRAN",
            "COMMIT TRANSACTION t",
            "ROLLBACK",
            "EXECUTE AS USER = 'x'",
        ] {
            assert!(touches_nothing(s), "{s}");
        }
        assert!(!touches_nothing("SET @a = 1"));
        assert!(touches_nothing(
            "ALTER TABLE t SET (SYSTEM_VERSIONING = OFF)"
        ));
        assert!(!touches_nothing("UPDATE t SET a = 1"));
    }

    #[test]
    fn bracketed_names_and_variables_parse() {
        let fp = statement(
            "UPDATE [Sales].[SalesOrderHeader] SET [SubTotal] = (SELECT SUM(LineTotal) FROM Sales.SalesOrderDetail d WHERE d.SalesOrderID = @id) WHERE SalesOrderID = @id",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(fp.writes.contains("Sales.SalesOrderHeader"));
        assert!(fp.reads.contains("sales.salesorderdetail"));
    }
}
