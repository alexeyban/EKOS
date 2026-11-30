//! The RDF export as a read (RFC 0270): the dataset `ekos export rdf` writes, and the narrowed,
//! capped form of it that the MCP tool `ekos_rdf_export` and the Python package return.
//!
//! Everything is read through the store handed in — objects, relationships, evidence by id — so
//! a read scope on that store (RFC 0181) limits the export. What a thing becomes in RDF is
//! decided in `ekos-rdf-gen`.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use ekos_compiler_core::EkosConfig;
use ekos_kir::KirObject;
use ekos_ledger::KnowledgeReader;
use ekos_rdf_gen::{Dataset, Format, Options};
use serde_json::{Value, json};

use crate::args::bounded_arg;
use crate::{ReadError, Result};

fn bad(message: impl Into<String>) -> ReadError {
    ReadError::Argument(message.into())
}

fn store(e: impl std::fmt::Display) -> ReadError {
    ReadError::Store(e.to_string())
}

/// `(claims, provenance)` from graph names: `claims`, `provenance`, `none`, comma-separated or
/// one per item.
pub fn includes(names: &[String]) -> Result<(bool, bool)> {
    let mut claims = false;
    let mut provenance = false;
    for name in names.iter().flat_map(|n| n.split(',')).map(str::trim) {
        match name {
            "claims" => claims = true,
            "provenance" => provenance = true,
            "none" | "" => {}
            other => {
                return Err(bad(format!(
                    "unknown graph `{other}` to include (want claims, provenance or none)"
                )));
            }
        }
    }
    Ok((claims, provenance))
}

/// An RFC 3339 time, for `as_of`.
pub fn time(text: &str, what: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| bad(format!("{what} `{text}` is not an RFC 3339 time")))
}

/// The export of `objects` and everything of the ledger that hangs on them: every relationship
/// (one whose end is not among the objects is left out and counted by the mapping) and the
/// evidence the exported things cite.
fn dataset_of(
    ledger: &dyn KnowledgeReader,
    objects: &[KirObject],
    opts: &Options,
) -> Result<Dataset> {
    let relationships = match opts.as_of {
        Some(at) => ledger.all_relationships_at(at),
        None => ledger.all_relationships(),
    }
    .map_err(store)?;
    let mut evidence = Vec::new();
    if opts.provenance {
        for id in ekos_rdf_gen::evidence_needed(objects, &relationships, opts) {
            // A record the reader may not see, or that the ledger lost, is counted as missing.
            if let Some(found) = ledger.get_evidence(&id).map_err(store)? {
                evidence.push(found);
            }
        }
    }
    ekos_rdf_gen::build(objects, &relationships, &evidence, opts).map_err(|e| bad(e.to_string()))
}

fn objects_at(ledger: &dyn KnowledgeReader, opts: &Options) -> Result<Vec<KirObject>> {
    match opts.as_of {
        Some(at) => ledger.all_objects_at(at),
        None => ledger.all_objects(),
    }
    .map_err(store)
}

/// The whole export of what `ledger` holds, read as of `opts.as_of` when set: what
/// `ekos export rdf` writes and `ekos sparql` queries.
pub fn dataset(ledger: &dyn KnowledgeReader, opts: &Options) -> Result<Dataset> {
    let objects = objects_at(ledger, opts)?;
    dataset_of(ledger, &objects, opts)
}

fn strings(args: &Value, key: &str, most: usize) -> Result<Option<Vec<String>>> {
    let Some(raw) = args.get(key) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let list: Vec<String> = match raw {
        Value::String(one) => one.split(',').map(|s| s.trim().to_string()).collect(),
        Value::Array(items) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| bad(format!("`{key}` must hold text")))
            })
            .collect::<Result<_>>()?,
        _ => return Err(bad(format!("`{key}` must be a list of text"))),
    };
    if list.len() > most {
        return Err(bad(format!("`{key}` holds at most {most} entries")));
    }
    Ok(Some(list.into_iter().filter(|s| !s.is_empty()).collect()))
}

/// The most objects one `rdf_export` answer holds.
pub const MAX_OBJECTS: u64 = 500;

/// The `ekos_rdf_export` tool: part of the ledger as RDF text.
///
/// Arguments: `format` (`nquads`, `trig`, `turtle`, `jsonld`), `include` (`claims`,
/// `provenance`, `none`; default `[rdf] include`), `kinds` and `rel_kinds`, `names` (exact
/// object names, case-insensitive), `match` (a part of the name), `as_of`, `max_objects`
/// (default 50, at most [`MAX_OBJECTS`]). Objects are taken in name order, so a cut answer is
/// the same cut every time.
pub fn export(config: &EkosConfig, ledger: &dyn KnowledgeReader, args: &Value) -> Result<Value> {
    let format_name = args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("nquads");
    let format = Format::from_name(format_name).ok_or_else(|| {
        bad(format!(
            "unknown format `{format_name}` (want nquads, trig, turtle or jsonld)"
        ))
    })?;
    let (claims, provenance) = match strings(args, "include", 4)? {
        Some(names) => includes(&names)?,
        None => includes(&config.rdf.include)?,
    };
    let as_of = match args.get("as_of").and_then(Value::as_str) {
        Some(text) => Some(time(text, "as_of")?),
        None => None,
    };
    let max = bounded_arg(args, "max_objects", 50, 1, MAX_OBJECTS)? as usize;
    let opts = Options {
        base_iri: config.rdf.base_iri.clone(),
        claims,
        provenance,
        as_of,
        kinds: strings(args, "kinds", 100)?
            .unwrap_or_default()
            .iter()
            .map(|k| crate::kinds::parse_object_kind(k))
            .collect(),
        rel_kinds: strings(args, "rel_kinds", 100)?
            .unwrap_or_default()
            .iter()
            .map(|k| k.parse().expect("parsing a relationship kind never fails"))
            .collect(),
        ekos_version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let names: Option<BTreeSet<String>> =
        strings(args, "names", MAX_OBJECTS as usize)?.map(|list| {
            list.iter()
                .map(String::as_str)
                .map(str::to_lowercase)
                .collect()
        });
    let part = args
        .get("match")
        .and_then(Value::as_str)
        .map(str::to_lowercase);

    let mut objects: Vec<KirObject> = objects_at(ledger, &opts)?
        .into_iter()
        .filter(|o| opts.kinds.is_empty() || opts.kinds.contains(&o.kind))
        .filter(|o| {
            let name = o.name.to_lowercase();
            names.as_ref().is_none_or(|wanted| wanted.contains(&name))
                && part.as_ref().is_none_or(|p| name.contains(p.as_str()))
        })
        .collect();
    objects.sort_by(|a, b| (&a.name, a.id.to_string()).cmp(&(&b.name, b.id.to_string())));
    // The cap is on what is written. What the mapping leaves out (pending review when claims
    // were not asked for, rejected) is still handed over, so that it is counted.
    let (mut objects, left_out): (Vec<KirObject>, Vec<KirObject>) = objects
        .into_iter()
        .partition(|o| ekos_rdf_gen::is_written(o, &opts));
    let matched = objects.len();
    objects.truncate(max);
    let truncated = matched > objects.len();
    objects.extend(left_out);

    let dataset = dataset_of(ledger, &objects, &opts)?;
    let stats = &dataset.stats;
    Ok(json!({
        "format": format_name,
        "objects_matched": matched,
        "objects": stats.fact_objects + stats.claim_objects,
        "relationships": stats.fact_relationships + stats.claim_relationships,
        "evidence": stats.evidence,
        "quads": stats.total_quads(),
        "truncated": truncated,
        "pending_review_omitted": stats.claims_omitted,
        "includes": { "claims": claims, "provenance": provenance },
        "dataset": ekos_rdf_gen::to_string(&dataset, format),
    }))
}
