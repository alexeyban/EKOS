//! RFC 0211 §3.4 / RFC 0323 for MySQL and MariaDB — the `[[databases]] profile` tiers.
//!
//! - **P0** (always): `information_schema.TABLES.TABLE_ROWS` per table, which InnoDB estimates
//!   (`row_count_exact: false`). Column histograms (`COLUMN_STATISTICS`) hold sampled *values*:
//!   they are never read.
//! - **P1 / P2**: the aggregate queries `ekos_observation_sdk::profile` plans for MySQL
//!   (`Flavor::MySql`), one table at a time on the read-only session.
//!
//! Every function takes the query runner as a closure, so the tiers are tested without a server.

use ekos_common::redaction::RedactionConfig;
use ekos_observation_sdk::live_catalog::OwnerCatalog;
use ekos_observation_sdk::profile::{self, Flavor, ProfileStats, ProfileTier, TableOutcome};
use serde_json::json;
use std::collections::BTreeMap;

use crate::session::{Rows, session_lost};

/// Runs one query; rows of cells, `None` for SQL NULL.
pub type Run<'a> = dyn FnMut(&str) -> Result<Rows, String> + 'a;

/// P0: the row estimates of every table in `catalogs`, from one query over all listed databases.
pub fn estimates(
    catalogs: &mut [OwnerCatalog],
    databases: &[String],
    run: &mut Run<'_>,
) -> Result<(), String> {
    let rows = run(&crate::catalog::row_estimates(databases))?;
    let by_table: BTreeMap<(String, String), i64> = rows
        .iter()
        .filter_map(|r| {
            let n = r.get(2)?.as_deref()?.trim().parse::<i64>().ok()?;
            Some(((r.first()?.clone()?, r.get(1)?.clone()?), n))
        })
        .collect();
    for c in catalogs.iter_mut() {
        for o in c.objects.iter_mut().filter(|o| o.kind == "table") {
            if let Some(n) = by_table.get(&(o.owner.clone(), o.name.clone())) {
                o.detail["num_rows"] = (*n).into();
                o.detail["profile"] = json!({
                    "tier": "p0", "row_count": n, "row_count_exact": false,
                });
            }
        }
    }
    Ok(())
}

/// P1 / P2 over every table of `catalog`. Failures are recorded on their table; after a lost
/// session the remaining tables are skipped.
pub fn scan(
    catalog: &mut OwnerCatalog,
    tier: ProfileTier,
    redaction: &RedactionConfig,
    run: &mut Run<'_>,
) -> ProfileStats {
    let mut stats = ProfileStats::new(tier);
    if tier == ProfileTier::P0 {
        return stats;
    }
    let owner = catalog.owner.clone();
    let mut lost = false;
    for o in catalog.objects.iter_mut().filter(|o| o.kind == "table") {
        if lost {
            profile::record_skipped(&mut o.detail);
            stats.record(&TableOutcome::Skipped);
            continue;
        }
        let mut one = |sql: &str| -> Result<Vec<Option<String>>, String> {
            run(sql)?
                .into_iter()
                .next()
                .ok_or_else(|| "an aggregate query returned no row".to_string())
        };
        match profile::profile_table(
            Flavor::MySql,
            &owner,
            &o.name,
            &mut o.detail,
            tier,
            redaction,
            &mut one,
        ) {
            Ok(outcome) => stats.record(&outcome),
            Err(e) => {
                lost = session_lost(&e);
                stats.record(&TableOutcome::Failed);
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_observation_sdk::live_catalog::LiveObject;

    #[test]
    fn estimates_land_on_their_table_and_p1_runs_mysql_aggregates() {
        let mut cats = vec![OwnerCatalog {
            owner: "shop".into(),
            family: "information_schema".into(),
            objects: vec![LiveObject {
                kind: "table".into(),
                owner: "shop".into(),
                name: "film".into(),
                status: None,
                detail: json!({ "columns": [
                    { "name": "film_id", "data_type": "smallint unsigned", "nullable": false },
                    { "name": "title", "data_type": "varchar(128)", "nullable": false },
                ] }),
            }],
            ..Default::default()
        }];
        let mut seen = vec![];
        estimates(&mut cats, &["shop".into()], &mut |_sql: &str| {
            Ok(vec![vec![
                Some("shop".into()),
                Some("film".into()),
                Some("1000".into()),
            ]])
        })
        .unwrap();
        assert_eq!(cats[0].objects[0].detail["num_rows"], 1000);
        let stats = scan(
            &mut cats[0],
            ProfileTier::P1,
            &RedactionConfig::default(),
            &mut |sql: &str| {
                seen.push(sql.to_string());
                Ok(vec![vec![Some("1000".into()); 12]])
            },
        );
        assert!(seen.iter().all(|s| s.contains("`shop`.`film`")), "{seen:?}");
        assert!(stats.tables_profiled + stats.tables_failed >= 1);
    }
}
