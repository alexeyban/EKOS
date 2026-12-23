//! `ekos import openlineage <file>` and `ekos govern openlineage` (RFC 0317 §5, P6.16): run events other tools post
//! become `OpenLineageRun` records in the ledger, and their datasets imported lineage (proposals) on the catalog's
//! lineage page.
//!
//! This is a raw-content entry point: an event is redacted (RFC 0043, the built-in table plus `[security]`, then the
//! personal-data patterns) before anything of it is parsed, and `ekos_govern::openlineage::parse` keeps only names
//! and counts. Not human-only: an API token of class write may post events (the console's
//! `POST /api/openlineage/<tenant>/<project>` runs this command).

use super::store::open_store_read_only;
use anyhow::{Context as _, Result};
use ekos_compiler_core::EkosConfig;
use ekos_govern::openlineage::{Event, Run, match_dataset, parse};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// At most this many events in one file.
pub const MAX_EVENTS: usize = 10_000;

/// The events in a file: one JSON object, a JSON array of them, or one object per line.
fn events_in(text: &str) -> Result<Vec<Value>> {
    let trimmed = text.trim_start();
    let values: Vec<Value> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).context("the file is not a JSON array of events")?
    } else if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        vec![v]
    } else {
        trimmed
            .lines()
            .filter(|l| !l.trim().is_empty())
            .enumerate()
            .map(|(i, l)| {
                serde_json::from_str(l).with_context(|| format!("line {}: not JSON", i + 1))
            })
            .collect::<Result<_>>()?
    };
    anyhow::ensure!(
        values.len() <= MAX_EVENTS,
        "at most {MAX_EVENTS} events in one file"
    );
    Ok(values)
}

/// `ekos import openlineage <file> [--dry-run] [--json]`.
pub fn import(
    config: &EkosConfig,
    cwd: &Path,
    file: &Path,
    dry_run: bool,
    json_out: bool,
) -> Result<()> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let redaction = config.redaction_config();
    let mut parsed: Vec<Event> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for (i, mut v) in events_in(&text)?.into_iter().enumerate() {
        ekos_common::redaction::redact_json(&mut v, &redaction);
        ekos_common::redaction::redact_personal_json(&mut v);
        match parse(&v) {
            Ok(e) => parsed.push(e),
            Err(e) => errors.push(format!("event {}: {e}", i + 1)),
        }
    }
    let ledger = open_store_read_only(config, cwd).map_err(|e| {
        anyhow::anyhow!("{e}\nRun the pipeline (`ekos build` … `ekos commit`) first.")
    })?;
    let c = super::govern::catalog(config, cwd, ledger.as_ref())?;

    // Every event of one run lands on one record, merged with what the ledger already holds.
    let mut runs: BTreeMap<String, (Run, Run)> = BTreeMap::new();
    for e in parsed.iter().cloned() {
        let id = Run::id(&e.job_namespace, &e.job_name, &e.run_id);
        let entry = runs.entry(id.0.to_string()).or_insert_with(|| {
            let before = ledger
                .get_object(&id)
                .ok()
                .flatten()
                .and_then(|o| Run::from_object(&o))
                .unwrap_or_default();
            (before.clone(), before)
        });
        entry.1 = std::mem::take(&mut entry.1).with(e);
    }
    let changed: Vec<&Run> = runs
        .values()
        .filter(|(b, a)| b != a)
        .map(|(_, a)| a)
        .collect();

    let (mut matched, mut external) = (0usize, 0usize);
    let mut dropped: Vec<String> = Vec::new();
    for e in &parsed {
        for d in e.inputs.iter().chain(&e.outputs) {
            if match_dataset(&c.index, &d.namespace, &d.name).is_some() {
                matched += 1;
            } else {
                external += 1;
            }
        }
        dropped.extend(e.dropped.iter().cloned());
    }
    dropped.sort();
    dropped.dedup();

    if !dry_run && !changed.is_empty() {
        let w = super::store::open_store(config, cwd)?;
        w.set_write_context(Some(ekos_ledger::provenance::WriteContext {
            run_id: ekos_ledger::provenance::new_run_id(),
            stage: "openlineage".into(),
            source_artifact_id: None,
        }));
        for r in &changed {
            w.append_object(&r.to_object())?;
        }
    }
    let report = json!({
        "events": parsed.len(),
        "refused": errors,
        "runs": runs.len(),
        "runs_written": if dry_run { 0 } else { changed.len() },
        "unchanged": runs.len() - changed.len(),
        "datasets": { "matched": matched, "external": external },
        "dropped": dropped,
        "dry_run": dry_run,
    });
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "{} event(s), {} run(s): {} written, {} unchanged{}; datasets {} matched, {} external",
            parsed.len(),
            runs.len(),
            report["runs_written"],
            report["unchanged"],
            if dry_run { " (dry run)" } else { "" },
            matched,
            external
        );
        for e in &errors {
            println!("  refused: {e}");
        }
        if !dropped.is_empty() {
            println!(
                "  dropped facets (values never stored): {}",
                dropped.join(", ")
            );
        }
    }
    anyhow::ensure!(
        errors.is_empty() || !parsed.is_empty(),
        "no event could be read"
    );
    Ok(())
}

/// `ekos govern openlineage [--json]`: the runs, their datasets as matched, and the imported edges' counts.
pub fn runs(config: &EkosConfig, cwd: &Path, json_out: bool) -> Result<()> {
    let ledger = open_store_read_only(config, cwd).map_err(|e| {
        anyhow::anyhow!("{e}\nRun the pipeline (`ekos build` … `ekos commit`) first.")
    })?;
    let c = super::govern::catalog(config, cwd, ledger.as_ref())?;
    let v = ekos_read::govern::openlineage_runs(&c);
    if json_out {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let s = |v: &Value| v.as_str().unwrap_or("-").to_string();
    for r in v["runs"].as_array().into_iter().flatten() {
        println!("{} {} {}", s(&r["job"]), s(&r["run_id"]), s(&r["state"]));
        for (side, key) in [("in ", "inputs"), ("out", "outputs")] {
            for d in r[key].as_array().into_iter().flatten() {
                println!(
                    "  {side} {}/{} → {}",
                    s(&d["namespace"]),
                    s(&d["name"]),
                    s(&d["asset"])
                );
            }
        }
    }
    println!(
        "imported edges: {} table, {} column; {} external assets",
        v["imported_edges"]["tables"], v["imported_edges"]["columns"], v["external_assets"]
    );
    Ok(())
}
