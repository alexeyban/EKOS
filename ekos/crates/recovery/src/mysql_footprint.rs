//! RFC 0323 — what one MySQL statement reads, writes and calls.
//!
//! The statement is prepared by `ekos_mysqlpsm::ddl::dml_for_parser` (the forms `sqlparser` 0.53
//! lacks, such as `@v := expr` and a multi-table `UPDATE a, b SET`), parsed with `MySqlDialect`
//! and walked by the same collector PL/pgSQL uses ([`statement_footprint_in`]). A user variable
//! (`@total`) is not a relation.

use crate::plpgsql_footprint::{Footprint, statement_footprint_in};
use sqlparser::dialect::MySqlDialect;

fn clean(fp: &mut Footprint) {
    let relation = |n: &String| !n.starts_with('@');
    for set in [
        &mut fp.reads,
        &mut fp.writes,
        &mut fp.inserts,
        &mut fp.updates,
        &mut fp.deletes,
    ] {
        set.retain(relation);
    }
    fp.update_sets.retain(|n, _| relation(n));
    fp.delete_shapes.retain(|n, _| relation(n));
}

/// The footprint of one complete MySQL statement.
pub fn statement(sql: &str) -> Footprint {
    let prepared = ekos_mysqlpsm::ddl::dml_for_parser(sql);
    let mut fp = statement_footprint_in(&MySqlDialect {}, &prepared);
    clean(&mut fp);
    fp
}

/// The footprint of an expression: the functions it calls, the tables its subqueries read.
pub fn expression(expr: &str) -> Footprint {
    statement(&format!("SELECT {expr}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mysql_forms_read_and_write_their_tables() {
        let fp = statement(
            "UPDATE film_text AS t, film AS f SET t.title = f.title WHERE t.film_id = f.film_id",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(
            fp.writes
                .iter()
                .any(|w| w.eq_ignore_ascii_case("film_text")),
            "{fp:?}"
        );
        let fp = statement(
            "INSERT IGNORE INTO a (x) SELECT @n := @n + 1 FROM b ON DUPLICATE KEY UPDATE x = VALUES(x)",
        );
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(fp.reads.iter().any(|r| r.eq_ignore_ascii_case("b")));
        let fp = statement("REPLACE INTO c SELECT * FROM `d` LIMIT 5, 10");
        assert!(fp.errors.is_empty(), "{:?}", fp.errors);
        assert!(fp.writes.iter().any(|w| w.eq_ignore_ascii_case("c")));
    }
}
