//! RFC 0297: the source side of the machine-readable twin — one `datasets/source.<table>.yaml` per
//! documented table — and the digest of what each table page is built from, which `ekos docs
//! check` compares to tell which pages a later ledger commit changed.
//!
//! Pure over the estate [`Model`]: the same in-scope tables, columns and licence gate as the
//! pages. No value from a row is ever read.

use super::{EstateInput, Model, prop, strings, table_key};
use serde_json::{Value, json};

/// One documented source table in the twin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwinDataset {
    /// The estate page of the table (`data-model/<area>/<table>.md`).
    pub page: String,
    /// The twin file, relative to `_model/`.
    pub file: String,
    pub yaml: String,
    /// What the page is built from, hashed: columns, keys, checks, description and foreign keys.
    pub digest: String,
}

/// 64-bit FNV-1a, hex: a change detector, not a signature.
fn fnv(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn columns(m: &Model, t: &ekos_kir::KirObject) -> Vec<Value> {
    let pk: Vec<String> = strings(t, "primary_key")
        .into_iter()
        .map(|c: String| c.to_ascii_uppercase())
        .collect();
    t.properties
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let name = c.get("name").and_then(Value::as_str).unwrap_or("");
            let definition = c
                .get("description")
                .or_else(|| c.get("comment"))
                .and_then(Value::as_str)
                .and_then(|d| m.text(t, Some(d)));
            json!({
                "name": name,
                "type": c.get("data_type").and_then(Value::as_str).unwrap_or(""),
                "nullable": c.get("not_null").and_then(Value::as_bool) != Some(true),
                "primary_key": pk.contains(&name.to_ascii_uppercase())
                    || c.get("primary_key").and_then(Value::as_bool) == Some(true),
                "definition": definition.unwrap_or_default(),
            })
        })
        .collect()
}

/// Every in-scope table's twin file and page digest, sorted by page.
pub fn datasets(input: &EstateInput<'_>) -> Vec<TwinDataset> {
    let m = Model::new(input);
    let approved = input
        .subjects
        .iter()
        .any(|s| s.subject == "scope" && s.state == "valid");
    let mut out = Vec::new();
    for (key, t) in &m.tables {
        if !m.in_scope(key) {
            continue;
        }
        let cols = columns(&m, t);
        let mut fks: Vec<(String, String, String)> = m
            .fks
            .iter()
            .filter(|f| &f.from == key || &f.to == key)
            .map(|f| {
                (
                    f.from.clone(),
                    f.to.clone(),
                    prop_str(&f.rel.properties, "fk_desc"),
                )
            })
            .collect();
        fks.sort();
        let description = m.text(t, prop(t, "description")).unwrap_or_default();
        let checks = t
            .properties
            .get("check_constraints")
            .cloned()
            .unwrap_or(Value::Null);
        let basis = json!({
            "name": t.name, "columns": cols, "primary_key": strings(t, "primary_key"),
            "checks": checks, "description": description, "foreign_keys": fks,
        });
        let page = m.table_path(key);
        let doc = json!({
            "name": t.name,
            "layer": "source",
            "page": page,
            "description": description,
            "area": super::area_of(key),
            "scope_class": m.scope(key).class,
            "origin": prop(t, "origin").unwrap_or("ddl"),
            "primary_key": strings(t, "primary_key"),
            // ISO/IEC 11179: a source table is a registered element once the scope is signed off.
            "registration_status": if approved { "approved" } else { "candidate" },
            "references": fks.iter().filter(|(f, _, _)| f == key).map(|(_, to, _)| to.clone()).collect::<Vec<_>>(),
            "columns": cols,
        });
        out.push(TwinDataset {
            file: format!(
                "datasets/source.{}.yaml",
                table_key(key).to_ascii_lowercase()
            ),
            yaml: serde_yaml::to_string(&doc).unwrap_or_default(),
            digest: fnv(&basis.to_string()),
            page,
        });
    }
    out.sort_by(|a, b| a.page.cmp(&b.page));
    out
}

fn prop_str(p: &std::collections::HashMap<String, Value>, k: &str) -> String {
    p.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}
