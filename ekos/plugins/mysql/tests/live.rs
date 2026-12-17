//! RFC 0323 live suite against `docker-compose.mysql.yml` (repo root), after
//! `deploy/fixtures/mysql/load.sh`. Skipped unless `EKOS_MYSQL_LIVE=1`. Needs
//! `EKOS_MYSQL_RO_PW` (the read-only user `ekos_ro`, `ekos-ro-local-only` in the fixture) and
//! `EKOS_MYSQL_ROOT_PW` (`root`, only to show that a writable user is reported).
//! `EKOS_MYSQL_LIVE_HOSTS` overrides the servers (default `127.0.0.1:53306,127.0.0.1:53307`).

use ekos_common::redaction::RedactionConfig;
use ekos_plugin_mysql::probe::MySqlProbe;
use ekos_plugin_mysql::reader::MySqlReader;
use ekos_plugin_mysql::{MySqlConnection, ProfileTier, read};
use ekos_sql_dialect_sdk::probe::Probe;

fn live() -> bool {
    std::env::var("EKOS_MYSQL_LIVE").as_deref() == Ok("1")
}

fn hosts() -> Vec<String> {
    std::env::var("EKOS_MYSQL_LIVE_HOSTS")
        .unwrap_or_else(|_| "127.0.0.1:53306,127.0.0.1:53307".into())
        .split(',')
        .map(str::to_string)
        .collect()
}

fn reader(host: &str) -> MySqlConnection {
    MySqlConnection::parse(host, "ekos_ro", "EKOS_MYSQL_RO_PW").unwrap()
}

#[test]
fn the_catalog_of_sakila_reconciles_and_a_p2_profile_runs() {
    if !live() {
        eprintln!("skipped: EKOS_MYSQL_LIVE is not 1");
        return;
    }
    for host in hosts() {
        let r = read(
            &reader(&host),
            &["sakila".into()],
            &RedactionConfig::default(),
            ProfileTier::P2,
        )
        .unwrap();
        let c = &r.catalogs[0];
        let listed = c.listed();
        assert!(listed["table"] >= 15, "{host}: {listed:?}");
        assert_eq!(listed["procedure"] + listed["function"], 6, "{host}");
        assert!(listed["foreign_key"] >= 20, "{host}");
        assert_eq!(
            r.write_check.as_ref().unwrap()["result"],
            "refused_by_server",
            "{host}"
        );
        assert_eq!(
            r.not_visible.len(),
            2,
            "{host}: triggers and events are hidden from ekos_ro"
        );
        let film = c
            .objects
            .iter()
            .find(|o| o.kind == "table" && o.name == "film")
            .unwrap();
        assert!(
            film.detail["profile"]["row_count"].as_u64().unwrap_or(0) >= 1000,
            "{host}"
        );
        let p = c
            .objects
            .iter()
            .find(|o| o.name == "film_in_stock")
            .unwrap();
        assert!(
            p.detail["text"]
                .as_str()
                .unwrap()
                .contains("PROCEDURE `film_in_stock`")
        );
    }
}

#[test]
fn a_writable_user_is_reported_and_refused_by_the_probe() {
    if !live() {
        return;
    }
    for host in hosts() {
        let root = MySqlConnection::parse(&host, "root", "EKOS_MYSQL_ROOT_PW").unwrap();
        let r = read(
            &root,
            &["sakila".into()],
            &RedactionConfig::default(),
            ProfileTier::P0,
        )
        .unwrap();
        assert_eq!(
            r.write_check.as_ref().unwrap()["result"],
            "user_can_write",
            "{host}"
        );
        assert!(
            r.not_visible.is_empty(),
            "{host}: root sees triggers and events"
        );
        assert!(r.catalogs[0].listed()["trigger"] >= 3, "{host}");
        let refused = MySqlProbe::connect(&root, &["sakila".into()], false);
        assert!(refused.is_err(), "{host}");
        let probe = MySqlProbe::connect(&reader(&host), &["sakila".into()], false).unwrap();
        let p = probe.preview("SELECT COUNT(*) AS n FROM film", 5).unwrap();
        assert_eq!(p.rows[0][0].as_deref(), Some("1000"), "{host}");
        assert!(probe.preview("DELETE FROM film", 5).is_err());
    }
}

/// RFC 0323: MySQL's canonical form against the conformance kit (RFC 0255 §3.4) on both servers:
/// every fixture value renders to the committed canonical text, hashes match Rust's, buckets match.
#[test]
fn the_canonical_form_passes_the_conformance_kit() {
    if !live() {
        return;
    }
    for host in hosts() {
        let reader = MySqlReader::connect(&reader(&host)).unwrap();
        let report = ekos_migrate_validate::conformance::run(
            &reader,
            &ekos_migrate_validate::mysql::MySqlLiterals,
        );
        assert!(report.passed(), "{host}: {report:#?}");
        assert_eq!(report.cases_checked, 30, "{host}");
    }
}
