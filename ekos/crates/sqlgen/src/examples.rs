//! RFC 0276: SQL a person already trusts, offered as an example for a similar question.
//!
//! Two kinds come from the ledger:
//! - **verified queries** (`Custom("VerifiedQuery")`): a question with the SQL a person checked;
//! - **estate SQL**: view definitions (RFC 0169). They have no question and are matched by the
//!   tables and words they share with the question.
//!
//! An example that names a table or column the schema no longer has is never offered: a stale
//! example would teach the model a schema that is gone. Pure: no model, no database.

use crate::analyze::analyze;
use crate::schema::Schema;
use ekos_kir::{KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use sqlparser::dialect::Dialect;
use std::collections::BTreeSet;

/// Most examples offered for one question.
pub const MAX_EXAMPLES: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Example {
    /// The ledger object's id, so a caller can keep only current objects.
    pub id: String,
    pub name: String,
    /// The question it answers; `None` for estate SQL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    pub sql: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Tables it reads, lower case.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
    /// `verified` or `estate view`.
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_by: Option<String>,
}

fn strings(o: &KirObject, key: &str) -> Vec<String> {
    o.properties
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn text(o: &KirObject, key: &str) -> Option<String> {
    o.properties
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

/// The examples among a ledger's objects: verified queries, then view definitions. A later
/// object with the same id replaces an earlier one (the ledger keeps every version).
pub fn from_objects(objects: &[KirObject]) -> Vec<Example> {
    let mut by_id: std::collections::BTreeMap<String, Example> = Default::default();
    for o in objects {
        let ObjectKind::Custom(kind) = &o.kind else {
            continue;
        };
        let example = match kind.as_str() {
            "VerifiedQuery" => text(o, "sql").map(|sql| Example {
                id: o.id.0.to_string(),
                name: o.name.clone(),
                question: text(o, "question"),
                sql,
                tags: strings(o, "tags"),
                tables: strings(o, "reads"),
                origin: "verified".into(),
                verified_by: text(o, "verified_by"),
            }),
            "View" => text(o, "definition").map(|sql| Example {
                id: o.id.0.to_string(),
                name: o.name.clone(),
                question: None,
                sql,
                tables: strings(o, "reads"),
                origin: "estate view".into(),
                ..Default::default()
            }),
            _ => None,
        };
        if let Some(e) = example {
            by_id.insert(e.id.clone(), e);
        }
    }
    let mut out: Vec<Example> = by_id.into_values().collect();
    out.sort_by(|a, b| (a.question.is_none(), &a.name).cmp(&(b.question.is_none(), &b.name)));
    out
}

const STOP: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "what", "which", "how", "many", "much", "per",
    "each", "from", "are", "was", "were", "have", "has", "all", "any", "give", "list", "show",
    "their", "its", "into", "than", "then", "there", "who", "whose", "when", "where", "does",
    "did", "select",
];

/// Lower-case words of three letters or more, without common words. A name with `_` counts as
/// its parts too (`order_items` → `order`, `items`, `order_items`).
fn words(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for w in text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| w.len() >= 3)
    {
        if !STOP.contains(&w) {
            out.insert(w.to_string());
        }
        for part in w.split('_').filter(|p| p.len() >= 3 && !STOP.contains(p)) {
            out.insert(part.to_string());
        }
    }
    out
}

/// Whether `e` still fits `schema`: it parses with `dialect` and names no unknown table or
/// column.
pub fn fits(e: &Example, schema: &Schema, dialect: &dyn Dialect) -> bool {
    let body = e
        .sql
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("CREATE")
        .then(|| view_query(&e.sql))
        .flatten()
        .unwrap_or_else(|| e.sql.clone());
    match analyze(&body, dialect, schema) {
        Ok(a) => a.unknown_tables.is_empty() && a.unresolved.is_empty(),
        Err(_) => false,
    }
}

/// The query of a `CREATE … VIEW … AS <query>` statement.
fn view_query(sql: &str) -> Option<String> {
    let upper = sql.to_ascii_uppercase();
    let view = upper.find("VIEW")?;
    let as_at = upper[view..].find(" AS")? + view + 3;
    Some(sql[as_at..].trim().trim_end_matches(';').to_string())
}

/// The examples most like `question`, best first, at most `k`: words shared with the question
/// and tags (twice as much for a verified query's question), plus words shared with the tables
/// it reads and its name. Examples that no longer fit the schema, and those sharing nothing,
/// are left out.
pub fn similar<'a>(
    question: &str,
    schema: &'a Schema,
    dialect: &dyn Dialect,
    k: usize,
) -> Vec<&'a Example> {
    let q = words(question);
    let mut scored: Vec<(usize, &Example)> = schema
        .examples
        .iter()
        .filter_map(|e| {
            let asked = words(&format!(
                "{} {}",
                e.question.as_deref().unwrap_or(""),
                e.tags.join(" ")
            ));
            let about = words(&format!("{} {}", e.name, e.tables.join(" ")));
            let score = 2 * q.intersection(&asked).count() + q.intersection(&about).count();
            (score > 0).then_some((score, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
    scored
        .into_iter()
        .map(|(_, e)| e)
        .filter(|e| fits(e, schema, dialect))
        .take(k)
        .collect()
}

/// The block a prompt shows: each example's question (or origin) and SQL.
pub fn render(examples: &[&Example]) -> String {
    if examples.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\nTrusted SQL from this estate that may help (adapt it; do not copy blindly):\n",
    );
    for e in examples {
        match &e.question {
            Some(q) => out.push_str(&format!("-- verified query \"{}\": {q}\n", e.name)),
            None => out.push_str(&format!("-- {} \"{}\"\n", e.origin, e.name)),
        }
        out.push_str(e.sql.trim());
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Column, Table};
    use serde_json::json;
    use sqlparser::dialect::SQLiteDialect;

    fn col(name: &str) -> Column {
        Column {
            name: name.into(),
            data_type: "TEXT".into(),
            ..Default::default()
        }
    }

    fn schema(examples: Vec<Example>) -> Schema {
        Schema {
            tables: vec![
                Table {
                    name: "orders".into(),
                    columns: vec![
                        col("id"),
                        col("amount"),
                        col("region_id"),
                        col("ordered_at"),
                    ],
                    ..Default::default()
                },
                Table {
                    name: "regions".into(),
                    columns: vec![col("id"), col("name")],
                    ..Default::default()
                },
            ],
            examples,
            ..Default::default()
        }
    }

    fn verified(name: &str, question: &str, sql: &str, tables: &[&str]) -> Example {
        Example {
            id: name.into(),
            name: name.into(),
            question: Some(question.into()),
            sql: sql.into(),
            tables: tables.iter().map(ToString::to_string).collect(),
            origin: "verified".into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_closest_question_comes_first_and_unrelated_ones_are_left_out() {
        let s = schema(vec![
            verified(
                "revenue_by_region",
                "Revenue per region in 2024",
                "SELECT r.name, SUM(o.amount) FROM orders o JOIN regions r ON r.id = o.region_id GROUP BY r.name",
                &["orders", "regions"],
            ),
            verified(
                "order_count",
                "How many orders",
                "SELECT COUNT(*) FROM orders",
                &["orders"],
            ),
            verified("hello", "Say hello", "SELECT 'hello'", &[]),
        ]);
        let got: Vec<&str> = similar(
            "What was the revenue of each region last year?",
            &s,
            &SQLiteDialect {},
            3,
        )
        .iter()
        .map(|e| e.name.as_str())
        .collect();
        assert_eq!(got, vec!["revenue_by_region"]);
        let got: Vec<&str> = similar("total orders amount per region", &s, &SQLiteDialect {}, 3)
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(got[0], "revenue_by_region");
        assert!(got.contains(&"order_count"));
    }

    #[test]
    fn a_stale_example_is_never_offered() {
        let s = schema(vec![
            verified(
                "old_revenue",
                "Revenue per region",
                "SELECT region_name, SUM(total) FROM sales GROUP BY 1",
                &["sales"],
            ),
            verified(
                "renamed_column",
                "Revenue per region",
                "SELECT o.total FROM orders o",
                &["orders"],
            ),
        ]);
        assert!(similar("revenue per region", &s, &SQLiteDialect {}, 3).is_empty());
    }

    #[test]
    fn a_view_definition_is_an_estate_example_checked_by_its_query() {
        let mut v = KirObject::new("regional_revenue", ObjectKind::Custom("View".into()));
        v.properties.insert(
            "definition".into(),
            json!("CREATE VIEW regional_revenue AS SELECT r.name, SUM(o.amount) AS revenue FROM orders o JOIN regions r ON r.id = o.region_id GROUP BY r.name"),
        );
        v.properties
            .insert("reads".into(), json!(["orders", "regions"]));
        let mut q = KirObject::new("q", ObjectKind::Custom("VerifiedQuery".into()));
        q.properties
            .insert("question".into(), json!("Orders per region"));
        q.properties
            .insert("sql".into(), json!("SELECT COUNT(*) FROM orders"));
        let examples = from_objects(&[v, q]);
        assert_eq!(examples.len(), 2);
        // Verified queries first.
        assert_eq!(examples[0].origin, "verified");
        assert_eq!(examples[1].origin, "estate view");
        let s = schema(examples);
        // A verified question that shares a word outranks a view that shares a table name.
        let got = similar("revenue by region", &s, &SQLiteDialect {}, 3);
        assert_eq!(got[0].name, "q");
        let got = similar("total regional revenue", &s, &SQLiteDialect {}, 3);
        assert_eq!(got[0].name, "regional_revenue");
        let text = render(&got);
        assert!(
            text.contains("-- estate view \"regional_revenue\""),
            "{text}"
        );
        assert_eq!(render(&[]), "");
    }
}
