//! RFC 0323: the stored-program reader, construct by construct.
use ekos_mysqlpsm::{Flavor, RoutineKind, read_routine, read_script};
use ekos_plpgsql::{CursorOp, Fidelity, LoopKind, ProcStmt};

fn body(text: &str) -> Vec<ProcStmt> {
    let r = read_routine(text, Flavor::MySql).unwrap();
    assert_eq!(r.ir.fidelity(), Fidelity::Statements, "{:#?}", r.ir.body);
    r.ir.body
}

#[test]
fn a_procedure_with_two_selects_and_into() {
    let r = read_routine(
        "CREATE PROCEDURE film_in_stock(IN p_film_id INT, IN p_store_id INT, OUT p_film_count INT)
READS SQL DATA
BEGIN
     SELECT inventory_id
     FROM inventory
     WHERE film_id = p_film_id
     AND inventory_in_stock(inventory_id);

     SELECT COUNT(*)
     FROM inventory
     WHERE film_id = p_film_id
     INTO p_film_count;
END",
        Flavor::MySql,
    )
    .unwrap();
    assert_eq!(r.kind, RoutineKind::Procedure);
    assert_eq!(
        r.ir.signature.arguments,
        [
            "IN p_film_id INT",
            "IN p_store_id INT",
            "OUT p_film_count INT"
        ]
    );
    assert_eq!(r.characteristics, ["READS SQL DATA"]);
    let b = r.ir.body;
    assert_eq!(b.len(), 2, "{b:#?}");
    match &b[1] {
        ProcStmt::Sql { sql, into, .. } => {
            assert_eq!(into.as_deref(), Some(&["p_film_count".to_string()][..]));
            assert!(
                !sql.contains("INTO") && sql.contains("FROM inventory"),
                "{sql}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_function_with_declarations_and_if_else() {
    let r = read_routine(
        "CREATE FUNCTION inventory_in_stock(p_inventory_id INT) RETURNS BOOLEAN
READS SQL DATA
BEGIN
    DECLARE v_rentals INT;
    DECLARE v_out     INT;

    SELECT COUNT(*) INTO v_rentals
    FROM rental
    WHERE inventory_id = p_inventory_id;

    IF v_rentals = 0 THEN
      RETURN TRUE;
    END IF;

    IF v_out > 0 THEN
      RETURN FALSE;
    ELSE
      RETURN TRUE;
    END IF;
END",
        Flavor::MySql,
    )
    .unwrap();
    assert_eq!(r.ir.signature.returns.as_deref(), Some("BOOLEAN"));
    assert_eq!(r.ir.declarations.len(), 2);
    assert_eq!(r.ir.body.len(), 3, "{:#?}", r.ir.body);
    assert!(matches!(&r.ir.body[2], ProcStmt::If { else_branch: Some(e), .. } if e.len() == 1));
    assert_eq!(r.ir.fidelity(), Fidelity::Statements);
}

#[test]
fn labels_leave_handlers_cursors_loops_and_dynamic_sql() {
    let b = body(
        "CREATE DEFINER=`root`@`localhost` PROCEDURE p(IN n INT)
proc: BEGIN
  DECLARE done INT DEFAULT FALSE;
  DECLARE a, b INT;
  DECLARE cur CURSOR FOR SELECT id, v FROM t1;
  DECLARE CONTINUE HANDLER FOR NOT FOUND SET done = TRUE;
  DECLARE EXIT HANDLER FOR SQLEXCEPTION, SQLSTATE '23000' BEGIN ROLLBACK; RESIGNAL; END;
  IF n < 0 THEN LEAVE proc; END IF;
  OPEN cur;
  read_loop: LOOP
    FETCH cur INTO a, b;
    IF done THEN LEAVE read_loop; END IF;
    INSERT INTO t2 VALUES (a, b);
    ITERATE read_loop;
  END LOOP read_loop;
  CLOSE cur;
  w: WHILE n > 0 DO SET n = n - 1; END WHILE w;
  REPEAT SET n = n + 1; UNTIL n >= 10 END REPEAT;
  CASE n WHEN 10 THEN SET @x = 1, @y := 2; ELSE BEGIN END; END CASE;
  SET @s = CONCAT('SELECT * FROM ', 't3');
  PREPARE stmt FROM @s;
  EXECUTE stmt USING @x;
  DEALLOCATE PREPARE stmt;
  CALL other(n);
  SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'bad';
END",
    );
    let block = match b.as_slice() {
        [
            ProcStmt::Block {
                exception,
                body,
                declarations,
                ..
            },
        ] => {
            assert_eq!(exception.len(), 2);
            assert_eq!(exception[0].conditions, ["CONTINUE", "NOT FOUND"]);
            assert_eq!(
                exception[1].conditions,
                ["EXIT", "SQLEXCEPTION", "SQLSTATE '23000'"]
            );
            assert_eq!(declarations.len(), 3);
            body.clone()
        }
        other => panic!("{other:#?}"),
    };
    assert!(
        matches!(&block[0], ProcStmt::Cursor { op: CursorOp::Declare, query: Some(q), .. } if q.contains("FROM t1"))
    );
    assert!(matches!(&block[1], ProcStmt::If { .. }));
    assert!(
        matches!(&block[3], ProcStmt::Loop { kind: LoopKind::Plain, label: Some(l), .. } if l == "read_loop")
    );
    assert!(matches!(
        &block[5],
        ProcStmt::Loop {
            kind: LoopKind::While { .. },
            ..
        }
    ));
    assert!(
        matches!(&block[6], ProcStmt::Loop { kind: LoopKind::Repeat { until }, .. } if until == "n >= 10")
    );
    assert!(matches!(&block[7], ProcStmt::Case { .. }));
    assert!(matches!(&block[9], ProcStmt::DynamicExecute { expr, .. } if expr == "@s"));
    assert!(
        matches!(&block[10], ProcStmt::DynamicExecute { using, .. } if using == &["@x".to_string()])
    );
    assert!(matches!(
        &block[11],
        ProcStmt::Cursor {
            op: CursorOp::Deallocate,
            ..
        }
    ));
    assert!(matches!(&block[12], ProcStmt::Perform { sql, .. } if sql == "other(n)"));
    assert!(matches!(&block[13], ProcStmt::Raise { message, .. } if message == "bad"));
}

#[test]
fn triggers_and_events() {
    let src = "DELIMITER ;;
CREATE TRIGGER `customer_create_date` BEFORE INSERT ON `customer` FOR EACH ROW SET NEW.create_date = NOW();;
CREATE EVENT IF NOT EXISTS purge ON SCHEDULE EVERY 1 DAY STARTS '2026-01-01 00:00:00' ON COMPLETION PRESERVE ENABLE COMMENT 'nightly' DO DELETE FROM log WHERE at < NOW() - INTERVAL 30 DAY;;
DELIMITER ;
";
    let s = read_script(src, Flavor::MySql);
    assert_eq!(s.routines.len(), 2, "{:?}", s.skipped);
    let t = &s.routines[0];
    let spec = t.trigger.as_ref().unwrap();
    assert_eq!(
        (spec.table.as_str(), spec.timing.as_str()),
        ("customer", "BEFORE")
    );
    assert_eq!(spec.events, ["INSERT"]);
    assert!(
        matches!(&t.ir.body[..], [ProcStmt::Assign { target, .. }] if target == "NEW.create_date")
    );
    let e = &s.routines[1];
    assert_eq!(e.kind, RoutineKind::Event);
    let spec = e.event.as_ref().unwrap();
    assert_eq!(spec.schedule, "EVERY 1 DAY STARTS '2026-01-01 00:00:00'");
    assert_eq!(spec.on_completion.as_deref(), Some("PRESERVE"));
    assert_eq!(spec.status.as_deref(), Some("ENABLE"));
    assert_eq!(e.comment.as_deref(), Some("nightly"));
    assert!(matches!(&e.ir.body[..], [ProcStmt::Sql { .. }]));
    // Spans cite the script.
    let at = t.offset + t.ir.body[0].span().start;
    assert!(src[at..].starts_with("SET NEW.create_date"));
}

#[test]
fn an_unknown_statement_is_a_gap_never_dropped() {
    let r = read_routine(
        "CREATE PROCEDURE p() BEGIN FROBNICATE x; SELECT 1; END",
        Flavor::MySql,
    )
    .unwrap();
    assert!(matches!(r.ir.fidelity(), Fidelity::Partial { .. }));
    assert_eq!(r.ir.body.len(), 2);
}

#[test]
fn a_script_with_delimiter_keeps_whole_bodies() {
    let src = "-- header\nDELIMITER //\nCREATE PROCEDURE p()\nBEGIN\n  SELECT 1;\n  SELECT 2;\nEND //\nDELIMITER ;\n";
    let s = read_script(src, Flavor::MySql);
    assert_eq!(s.routines.len(), 1);
    assert_eq!(
        s.routines[0].ir.body.len(),
        2,
        "{:#?}",
        s.routines[0].ir.body
    );
}
