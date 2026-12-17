//! RFC 0321: the T-SQL statement parser, one test per rule, written the way T-SQL is written in
//! the wild — mostly without semicolons.

use ekos_plpgsql::{CursorOp, Fidelity, LoopKind, ProcStmt};
use ekos_tsql::{read_routine, read_script};

fn body(src: &str) -> Vec<ProcStmt> {
    let r = read_routine(src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.ir.fidelity(), Fidelity::Statements, "{:#?}", r.ir.body);
    r.ir.body
}

/// Each top-level statement's text, whitespace collapsed.
fn texts(src: &str) -> Vec<String> {
    let r = read_routine(src).unwrap();
    r.ir.body
        .iter()
        .map(|s| {
            let sp = s.span();
            src[sp.start..sp.end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn sql_of(s: &ProcStmt) -> &str {
    match s {
        ProcStmt::Sql { sql, .. } => sql,
        other => panic!("not SQL: {other:?}"),
    }
}

#[test]
fn statements_end_without_semicolons() {
    let t = texts(
        "CREATE PROCEDURE p AS
         SET NOCOUNT ON
         SELECT a FROM t WHERE b = 1
         UPDATE t SET a = 2 WHERE b = 1
         DELETE FROM t WHERE a = 3
         INSERT INTO u (a) VALUES (1), (2)
         SELECT 1 SELECT 2",
    );
    assert_eq!(
        t,
        [
            "SET NOCOUNT ON",
            "SELECT a FROM t WHERE b = 1",
            "UPDATE t SET a = 2 WHERE b = 1",
            "DELETE FROM t WHERE a = 3",
            "INSERT INTO u (a) VALUES (1), (2)",
            "SELECT 1",
            "SELECT 2"
        ]
    );
}

/// `ON` ends a session option; it continues only a key's `ON DELETE | UPDATE` action.
#[test]
fn a_session_option_ending_in_on_is_its_own_statement() {
    let t = texts(
        "CREATE PROC p AS
         SET NOCOUNT ON
         UPDATE t SET a = 1
         SET XACT_ABORT ON
         DELETE FROM t
         SET ANSI_WARNINGS ON
         INSERT t VALUES (1)
         SET IDENTITY_INSERT t ON
         MERGE t USING s ON t.id = s.id WHEN MATCHED THEN UPDATE SET t.a = s.a;",
    );
    assert_eq!(t.len(), 8, "{t:?}");
}

#[test]
fn an_insert_keeps_its_select_or_exec_source() {
    let t = texts(
        "CREATE PROC p AS
         INSERT INTO t (a, b) SELECT x, y FROM u WHERE z = 1
         INSERT #r EXEC dbo.q @a = 1
         INSERT t DEFAULT VALUES
         BULK INSERT dbo.t FROM 'x.csv' WITH (FIELDTERMINATOR = ',')
         SELECT 9",
    );
    assert_eq!(
        t,
        [
            "INSERT INTO t (a, b) SELECT x, y FROM u WHERE z = 1",
            "INSERT #r EXEC dbo.q @a = 1",
            "INSERT t DEFAULT VALUES",
            "BULK INSERT dbo.t FROM 'x.csv' WITH (FIELDTERMINATOR = ',')",
            "SELECT 9"
        ]
    );
}

#[test]
fn set_operators_and_subqueries_stay_in_one_query() {
    let t = texts(
        "CREATE PROC p AS
         SELECT a FROM t UNION ALL SELECT a FROM u EXCEPT SELECT a FROM v
         SELECT * FROM t WHERE EXISTS (SELECT 1 FROM u WHERE u.id = t.id)
         SELECT CASE WHEN a = 1 THEN 'x' ELSE 'y' END AS c FROM t",
    );
    assert_eq!(t.len(), 3, "{t:?}");
    assert!(t[2].ends_with("END AS c FROM t"), "{t:?}");
}

#[test]
fn a_cte_runs_up_to_its_main_statement_whatever_it_is() {
    let t = texts(
        "CREATE PROC p AS
         WITH a AS (SELECT 1 AS x), b (y) AS (SELECT x FROM a)
         UPDATE t SET c = 1 FROM t JOIN b ON t.id = b.y
         ;WITH c AS (SELECT 2 AS z) SELECT z FROM c
         SELECT 3",
    );
    assert_eq!(t.len(), 3, "{t:?}");
    assert!(t[0].starts_with("WITH a AS") && t[0].ends_with("ON t.id = b.y"));
    assert_eq!(t[2], "SELECT 3");
}

#[test]
fn table_hints_are_not_ctes() {
    let t = texts(
        "CREATE PROC p AS
         SELECT a FROM t WITH (NOLOCK) WHERE a = 1
         SELECT TOP 5 WITH TIES a FROM t ORDER BY a",
    );
    assert_eq!(t.len(), 2, "{t:?}");
}

#[test]
fn merge_keeps_its_actions() {
    let b = body(
        "CREATE PROC p AS
         MERGE t AS d USING s ON d.id = s.id
         WHEN MATCHED THEN UPDATE SET d.v = s.v
         WHEN NOT MATCHED THEN INSERT (id, v) VALUES (s.id, s.v)
         WHEN NOT MATCHED BY SOURCE THEN DELETE;
         SELECT 1",
    );
    assert_eq!(b.len(), 2);
    assert!(sql_of(&b[0]).ends_with("THEN DELETE"));
}

#[test]
fn ddl_clauses_continue_their_statement() {
    let t = texts(
        "CREATE PROC p AS
         CREATE TABLE #t (id int, p int REFERENCES q (id) ON DELETE SET NULL ON UPDATE CASCADE)
         ALTER TABLE x ALTER COLUMN a int
         ALTER TABLE x DROP COLUMN b
         DROP TABLE IF EXISTS #t
         SELECT * FROM x ORDER BY a OFFSET 10 ROWS FETCH NEXT 5 ROWS ONLY",
    );
    assert_eq!(t.len(), 5, "{t:?}");
}

#[test]
fn if_else_chains_become_one_if_with_branches() {
    let b = body(
        "CREATE PROC p @a int AS
         IF @a = 1 SELECT 1
         ELSE IF @a = 2
         BEGIN
             SELECT 2
             SELECT 22
         END
         ELSE SELECT 3",
    );
    let ProcStmt::If {
        branches,
        else_branch,
        ..
    } = &b[0]
    else {
        panic!("{b:?}")
    };
    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0].0, "@a = 1");
    assert_eq!(branches[1].0, "@a = 2");
    assert_eq!(
        branches[1].1.len(),
        2,
        "a BEGIN … END branch is its statements"
    );
    assert_eq!(else_branch.as_ref().unwrap().len(), 1);
    assert_eq!(b.len(), 1);
}

#[test]
fn an_if_condition_may_hold_queries_and_the_update_function() {
    let b = body(
        "CREATE TRIGGER t ON dbo.x AFTER UPDATE AS
         IF UPDATE(a) OR EXISTS (SELECT 1 FROM inserted WHERE a > 0)
             UPDATE dbo.x SET b = 1",
    );
    let ProcStmt::If { branches, .. } = &b[0] else {
        panic!("{b:?}")
    };
    assert_eq!(
        branches[0].0,
        "UPDATE(a) OR EXISTS (SELECT 1 FROM inserted WHERE a > 0)"
    );
    assert_eq!(sql_of(&branches[0].1[0]), "UPDATE dbo.x SET b = 1");
}

#[test]
fn while_break_continue() {
    let b = body(
        "CREATE PROC p AS
         DECLARE @i int = 0
         WHILE @i < 10
         BEGIN
             SET @i += 1
             IF @i = 5 CONTINUE
             IF @i = 8 BREAK
         END",
    );
    assert!(
        matches!(&b[0], ProcStmt::Assign { target, expr, .. } if target == "@i" && expr == "0")
    );
    let ProcStmt::Loop {
        kind: LoopKind::While { condition },
        body,
        ..
    } = &b[1]
    else {
        panic!("{b:?}")
    };
    assert_eq!(condition, "@i < 10");
    assert!(matches!(&body[0], ProcStmt::Assign { expr, .. } if expr == "@i + (1)"));
    assert_eq!(body.len(), 3);
}

#[test]
fn declarations_are_the_routines_and_values_are_assignments_in_place() {
    let r = read_routine(
        "CREATE PROC p AS
         DECLARE @a int, @b AS varchar(10) = 'x', @t TABLE (id int, v nvarchar(5))
         SELECT @a = COUNT(*), @b = MAX(v) FROM dbo.t",
    )
    .unwrap();
    let names: Vec<(&str, &str)> =
        r.ir.declarations
            .iter()
            .map(|d| (d.name.as_str(), d.data_type.as_str()))
            .collect();
    assert_eq!(
        names,
        [
            ("@a", "int"),
            ("@b", "varchar(10)"),
            ("@t", "TABLE (id int, v nvarchar(5))")
        ]
    );
    assert!(matches!(&r.ir.body[0], ProcStmt::Assign { target, .. } if target == "@b"));
    assert!(matches!(&r.ir.body[1], ProcStmt::Sql { into: Some(i), .. } if i == &["@a", "@b"]));
    assert_eq!(
        r.ir.body.len(),
        2,
        "a declaration without a value is not a statement"
    );
}

#[test]
fn try_catch_is_a_block_with_a_handler() {
    let b = body(
        "CREATE PROC p AS
         BEGIN TRY
             BEGIN TRAN
             UPDATE t SET a = 1
             COMMIT TRAN
         END TRY
         BEGIN CATCH
             IF @@TRANCOUNT > 0 ROLLBACK TRAN
             ;THROW
         END CATCH",
    );
    let ProcStmt::Block {
        body: inner,
        exception,
        ..
    } = &b[0]
    else {
        panic!("{b:?}")
    };
    assert_eq!(inner.len(), 3);
    assert_eq!(exception[0].conditions, ["others"]);
    assert_eq!(exception[0].body.len(), 2);
    assert!(matches!(&exception[0].body[1], ProcStmt::Raise { level, .. } if level == "exception"));
}

#[test]
fn exec_is_a_call_and_dynamic_sql_a_boundary() {
    let b = body(
        "CREATE PROC p @s nvarchar(max) AS
         EXEC dbo.q @a = 1, @b = @x OUTPUT
         EXEC @rc = [Sales].[r] 5
         EXEC (@s)
         EXECUTE sp_executesql @s, N'@id int', @id = 4
         EXEC @proc_name
         EXECUTE AS USER = 'x'
         REVERT",
    );
    assert!(
        matches!(&b[0], ProcStmt::Perform { sql, .. } if sql == "dbo.q @a = 1, @b = @x OUTPUT")
    );
    assert!(matches!(&b[1], ProcStmt::Perform { .. }));
    assert!(matches!(&b[2], ProcStmt::DynamicExecute { expr, .. } if expr == "@s"));
    assert!(
        matches!(&b[3], ProcStmt::DynamicExecute { expr, using, .. } if expr == "@s" && using.len() == 2)
    );
    assert!(matches!(&b[4], ProcStmt::DynamicExecute { .. }));
    assert!(matches!(&b[5], ProcStmt::Sql { .. }));
    assert_eq!(b.len(), 7);
}

#[test]
fn raiserror_severity_decides_exception_or_notice() {
    let b = body(
        "CREATE PROC p AS
         RAISERROR ('progress (1)', 10, 1) WITH NOWAIT
         RAISERROR (N'bad', -- message
                    16, -- severity
                    1)
         RAISERROR (@msg, @sev, 1)
         PRINT 'done'",
    );
    let levels: Vec<&str> = b
        .iter()
        .map(|s| match s {
            ProcStmt::Raise { level, .. } => level.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(levels, ["notice", "exception", "exception", "notice"]);
}

#[test]
fn cursors() {
    let b = body(
        "CREATE PROC p AS
         DECLARE c CURSOR LOCAL FAST_FORWARD FOR SELECT id FROM dbo.t WHERE a = 1 FOR READ ONLY
         OPEN c
         FETCH NEXT FROM c INTO @id, @name
         WHILE @@FETCH_STATUS = 0
         BEGIN
             FETCH NEXT FROM c INTO @id, @name
         END
         CLOSE c
         DEALLOCATE c",
    );
    assert!(matches!(
        &b[0],
        ProcStmt::Cursor { op: CursorOp::Declare, name, query: Some(q), .. }
            if name == "c" && q == "SELECT id FROM dbo.t WHERE a = 1"
    ));
    assert!(matches!(
        &b[1],
        ProcStmt::Cursor {
            op: CursorOp::Open,
            ..
        }
    ));
    assert!(matches!(
        &b[2],
        ProcStmt::Cursor { op: CursorOp::Fetch, name, into: Some(i), .. } if name == "c" && i.len() == 2
    ));
    assert!(matches!(
        &b[4],
        ProcStmt::Cursor {
            op: CursorOp::Close,
            ..
        }
    ));
    assert!(matches!(
        &b[5],
        ProcStmt::Cursor {
            op: CursorOp::Deallocate,
            ..
        }
    ));
}

#[test]
fn return_values_end_at_the_next_statement() {
    let b = body(
        "CREATE FUNCTION f (@x int) RETURNS int AS
         BEGIN
             IF @x IS NULL RETURN 0
             RETURN (SELECT COUNT(*) FROM dbo.t WHERE a = @x)
         END",
    );
    let ProcStmt::If { branches, .. } = &b[0] else {
        panic!("{b:?}")
    };
    assert!(matches!(&branches[0].1[0], ProcStmt::Return { value: Some(v), .. } if v == "0"));
    assert!(matches!(&b[1], ProcStmt::Return { value: Some(v), .. } if v.starts_with("(SELECT")));
}

#[test]
fn an_inline_table_function_returns_its_query() {
    let r = read_routine(
        "CREATE FUNCTION dbo.f (@id int) RETURNS TABLE WITH SCHEMABINDING AS RETURN ( SELECT a FROM dbo.t WHERE id = @id );",
    )
    .unwrap();
    assert_eq!(r.ir.signature.returns.as_deref(), Some("TABLE"));
    assert!(matches!(
        &r.ir.body[..],
        [ProcStmt::Return { query: Some(q), .. }] if q == "SELECT a FROM dbo.t WHERE id = @id"
    ));
}

#[test]
fn a_multi_statement_table_function() {
    let r = read_routine(
        "CREATE FUNCTION dbo.f (@id int) RETURNS @r TABLE (a int) AS BEGIN INSERT @r SELECT a FROM dbo.t RETURN END",
    )
    .unwrap();
    assert_eq!(r.ir.signature.returns.as_deref(), Some("@r TABLE (a int)"));
    assert_eq!(r.ir.body.len(), 2);
}

#[test]
fn headers_parameters_and_options() {
    let r = read_routine(
        "/* doc */ CREATE OR ALTER PROCEDURE [Sales].[p ]]x] (@a AS int = 1, @b varchar(5) OUTPUT, @c dbo.Ids READONLY)
         WITH EXECUTE AS OWNER, RECOMPILE AS SELECT 1",
    )
    .unwrap();
    assert_eq!(r.ir.signature.name, "Sales.p ]x");
    assert_eq!(
        r.ir.signature.arguments,
        [
            "@a AS int = 1",
            "@b varchar(5) OUTPUT",
            "@c dbo.Ids READONLY"
        ]
    );
    assert_eq!(r.ir.signature.language, "tsql");
    assert_eq!(r.ir.body.len(), 1);
    let src = "CREATE PROC p AS SELECT 1";
    let r = read_routine(src).unwrap();
    assert_eq!(&src[..r.header_len], "CREATE PROC p AS ");
}

#[test]
fn a_clr_routine_is_a_signature() {
    let r = read_routine("CREATE PROCEDURE p @a int AS EXTERNAL NAME asm.cls.method").unwrap();
    assert_eq!(r.ir.fidelity(), Fidelity::Signature);
    assert_eq!(r.ir.signature.language, "clr");
}

#[test]
fn triggers_dml_and_ddl() {
    let r = read_routine(
        "CREATE TRIGGER [Sales].[t] ON [Sales].[Orders] WITH EXECUTE AS CALLER FOR INSERT, UPDATE NOT FOR REPLICATION AS SELECT 1",
    )
    .unwrap();
    let t = r.trigger.unwrap();
    assert_eq!(t.table, "Sales.Orders");
    assert_eq!(t.timing, "AFTER");
    assert_eq!(t.events, ["INSERT", "UPDATE"]);
    assert_eq!(r.ir.signature.returns.as_deref(), Some("trigger"));
    let i = read_routine("CREATE TRIGGER v ON dbo.vw INSTEAD OF DELETE AS SELECT 1").unwrap();
    assert_eq!(i.trigger.unwrap().timing, "INSTEAD OF");
    let d =
        read_routine("CREATE TRIGGER audit ON DATABASE FOR CREATE_TABLE, DROP_TABLE AS SELECT 1")
            .unwrap();
    assert!(d.trigger.is_none(), "a DDL trigger is bound to no table");
    assert_eq!(d.ir.signature.returns.as_deref(), Some("event_trigger"));
}

#[test]
fn goto_and_stray_ends_are_reported_never_dropped() {
    let r = read_routine(
        "CREATE PROC p AS
         IF @a = 1 GOTO done
         SELECT 1
         done:
         SELECT 2",
    )
    .unwrap();
    assert!(matches!(
        r.ir.fidelity(),
        Fidelity::Partial { unrecovered: 1, .. }
    ));
    assert_eq!(r.ir.body.len(), 3, "the label is not a statement");
    let open = read_routine("CREATE PROC p AS BEGIN SELECT 1").unwrap();
    assert!(matches!(open.ir.fidelity(), Fidelity::Partial { .. }));
}

#[test]
fn names_beside_dots_are_never_keywords() {
    let t = texts(
        "CREATE PROC p AS
         SELECT t.[End], x.Open FROM dbo.t JOIN s.x ON 1 = 1
         UPDATE p SET Demographics.modify('x') FROM p",
    );
    assert_eq!(t.len(), 2, "{t:?}");
}

#[test]
fn spans_cite_the_routine_text() {
    let src = "CREATE PROC p AS\n  UPDATE t SET a = 1\n  SELECT 2";
    let r = read_routine(src).unwrap();
    let s = r.ir.body[0].span();
    assert_eq!(&src[s.start..s.end], "UPDATE t SET a = 1");
}

#[test]
fn a_script_is_read_batch_by_batch() {
    let src = "\u{feff}SET ANSI_NULLS ON\r\nGO\r\nCREATE PROCEDURE a AS SELECT 1\r\nGO\r\nIF OBJECT_ID('b') IS NOT NULL DROP PROCEDURE b\r\nGO\r\nCREATE FUNCTION b() RETURNS int AS BEGIN RETURN 1 END\r\nGO\r\nCREATE VIEW v AS SELECT 1 AS x\r\nGO\r\n";
    let s = read_script(src);
    let names: Vec<&str> = s
        .routines
        .iter()
        .map(|r| r.ir.signature.name.as_str())
        .collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(s.batches, 6);
    assert_eq!(s.anonymous_batches, 1);
    let r = &s.routines[1];
    assert!(src[r.offset..r.offset + r.len].starts_with("CREATE FUNCTION b()"));
    assert!(src[r.offset..r.offset + r.len].ends_with("END"));
}

/// The gated corpus check (RFC 0321 §3): `EKOS_TSQL_CORPUS` is a checkout of
/// `microsoft/sql-server-samples` with `samples/databases` present.
#[test]
fn the_microsoft_samples_read_completely() {
    let Ok(root) = std::env::var("EKOS_TSQL_CORPUS") else {
        return;
    };
    let dir = std::path::Path::new(&root).join("samples/databases");
    let (mut routines, mut complete, mut statements) = (0, 0, 0);
    for entry in walkdir::WalkDir::new(&dir) {
        let entry = entry.unwrap();
        if entry.path().extension().is_none_or(|e| e != "sql") {
            continue;
        }
        let src = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned();
        let s = read_script(&src);
        assert!(
            s.skipped.is_empty(),
            "{}: {:?}",
            entry.path().display(),
            s.skipped
        );
        for r in s.routines {
            routines += 1;
            if r.ir.fidelity() == Fidelity::Statements {
                complete += 1;
            }
            for st in &r.ir.body {
                st.walk(&mut |_| statements += 1);
            }
        }
    }
    // AdventureWorks OLTP (instawdb.sql) + WideWorldImporters SSDT + Northwind/pubs, 2026-12-17.
    assert_eq!((routines, complete), (198, 198));
    assert!(statements > 1800, "{statements}");
}
