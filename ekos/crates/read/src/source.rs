//! RFC 0329 — the `ekos_source` tool: the source text an object refers to, read when asked for.
//!
//! The ledger holds a reference (path, lines, hash), not a copy. What may be read is decided by
//! the ledger the caller sees: the object is loaded through it, so under a read scope (RFC 0181) a
//! hidden object is "not found" and its file is never opened. No argument names a file directly;
//! `path` only finds a `File` object.

use std::path::Path;

use ekos_common::source_ref::{FILE_HASH, Found, Origin, SPAN_HASH, SourceReader, Unavailable};
use ekos_compiler_core::EkosConfig;
use ekos_kir::{KirId, KirObject};
use ekos_runtime::Runtime;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::args::{bounded_arg, required_id};
use crate::{ReadError, Result};

const DEFAULT_LINES: u64 = 400;
const MAX_LINES: u64 = 2_000;

/// The commit the last `ekos commit` compiled, from the manifest it promoted (RFC 0171).
fn compiled_commit(config: &EkosConfig, workspace: &Path) -> Option<String> {
    let path = config.ekos_dir(workspace).join("committed-manifest.json");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    manifest["git_head"].as_str().map(str::to_string)
}

/// The reader for this project's sources.
pub fn reader<'a>(
    config: &EkosConfig,
    workspace: &Path,
    redaction: &'a ekos_common::redaction::RedactionConfig,
) -> SourceReader<'a> {
    SourceReader {
        bases: config
            .observe_bases(workspace)
            .into_iter()
            .map(|b| b.path)
            .collect(),
        redaction,
        git_head: compiled_commit(config, workspace),
    }
}

fn object_for(
    config: &EkosConfig,
    workspace: &Path,
    runtime: &Runtime<'_>,
    args: &Value,
) -> Result<KirObject> {
    let Some(path) = args.get("path").and_then(Value::as_str) else {
        let id = required_id(args)?;
        return runtime
            .load_object(&id)?
            .ok_or_else(|| ReadError::NotFound(format!("object not found: {id}")));
    };
    for base in config.observe_bases(workspace) {
        let key = ekos_common::project::project_qualify(path, Some(&base.key));
        let id = KirId(Uuid::new_v5(&Uuid::NAMESPACE_URL, key.as_bytes()));
        if let Some(object) = runtime.load_object(&id)? {
            return Ok(object);
        }
    }
    Err(ReadError::NotFound(format!(
        "no such file in the ledger: {path}"
    )))
}

/// The `ekos_source` tool.
pub fn source(
    config: &EkosConfig,
    workspace: &Path,
    runtime: &Runtime<'_>,
    args: &Value,
) -> Result<Value> {
    let object = object_for(config, workspace, runtime, args)?;
    let max_lines = bounded_arg(args, "max_lines", DEFAULT_LINES, 1, MAX_LINES)?;
    let from = bounded_arg(args, "from_line", 0, 0, u64::from(u32::MAX))?;

    let property = |key: &str| object.properties.get(key).and_then(Value::as_str);
    let span = object
        .properties
        .get("source_span")
        .and_then(|s| Some((s.get("start_line")?.as_u64()?, s.get("end_line")?.as_u64()?)));
    let redaction = config.redaction_config();
    let reader = reader(config, workspace, &redaction);

    let mut path = property("path").unwrap_or_default().to_string();
    let found = if let (Some((start, end)), Some(hash)) = (span, property(SPAN_HASH)) {
        let state = runtime.reconstruct_state(&object.id)?;
        let own = state
            .iter()
            .flat_map(|s| &s.evidence)
            .find(|e| e.location.line.map(u64::from) == Some(start));
        let Some(own) = own else {
            return Ok(refused(
                &object,
                &path,
                "the object cites no source location",
            ));
        };
        path = own.location.path.clone();
        let first_line = own.fragment.lines().next().unwrap_or_default();
        reader.span(&path, (start, end), hash, first_line)
    } else if let Some(hash) = property(FILE_HASH) {
        reader.file(&path, hash)
    } else {
        return Ok(refused(
            &object,
            &path,
            "the ledger holds no reference to this object's source: it is of a kind that has none \
             yet, or it was compiled before RFC 0329 (build, recover, resolve, compile and commit \
             again)",
        ));
    };
    match found {
        Ok(found) => page(&object, &path, &found, from, max_lines),
        Err(why) => Ok(refused(&object, &path, &reason(&why))),
    }
}

fn reason(why: &Unavailable) -> String {
    why.to_string()
}

fn refused(object: &KirObject, path: &str, why: &str) -> Value {
    json!({
        "id": object.id.to_string(),
        "name": object.name,
        "path": path,
        "available": false,
        "reason": why,
    })
}

/// Lines `from..` of `found`, `max` at most. `from` is a line number in the version that was read;
/// 0 is the first line.
fn page(object: &KirObject, path: &str, found: &Found, from: u64, max: u64) -> Result<Value> {
    let lines: Vec<&str> = found.text.split('\n').collect();
    let total = lines.len() as u64;
    let last = found.start_line + total - 1;
    let first = if from == 0 { found.start_line } else { from };
    if first < found.start_line || first > last {
        return Err(ReadError::Argument(format!(
            "from_line {first} is outside the text, which is lines {}-{last}",
            found.start_line
        )));
    }
    let end = last.min(first + max - 1);
    let at = |line: u64| (line - found.start_line) as usize;
    let mut out = json!({
        "id": object.id.to_string(),
        "name": object.name,
        "path": path,
        "available": true,
        "start_line": first,
        "end_line": end,
        "lines_total": total,
        "read_from": match &found.origin {
            Origin::File => "file".to_string(),
            Origin::Moved => "file; moved since the ledger was compiled".to_string(),
            Origin::Git(commit) => format!("git {commit}; the file has changed since"),
        },
        "text": lines[at(first)..=at(end)].join("\n"),
    });
    if end < last {
        out["next_from_line"] = json!(end + 1);
    }
    Ok(out)
}
