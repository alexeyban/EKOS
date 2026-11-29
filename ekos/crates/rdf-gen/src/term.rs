//! Quads and literals (RFC 0270 §2, §3.3). A subject, a predicate and a graph name are always
//! absolute IRIs, an object is an IRI or a literal with a datatype; there is no blank node type
//! to produce one with.

use std::sync::Arc;

use crate::iri::{RDF, XSD};

/// The four fixed graphs of an export (§3.5), in the order they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Graph {
    /// The export's own description.
    Default,
    /// Objects, plain edges and relationship nodes that are not pending review.
    Facts,
    /// Evidence records.
    Provenance,
    /// Objects and relationship nodes pending review. Never a plain edge.
    Claims,
}

impl Graph {
    /// The last segment of the graph's IRI; `None` for the default graph, which has no name.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Graph::Default => None,
            Graph::Facts => Some("facts"),
            Graph::Provenance => Some("provenance"),
            Graph::Claims => Some("claims"),
        }
    }
}

/// The datatypes an export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Datatype {
    String,
    Boolean,
    Integer,
    Double,
    DateTime,
    /// `rdf:JSON` (JSON-LD 1.1): an array or object, as canonical JSON.
    Json,
}

impl Datatype {
    pub fn iri(self) -> String {
        match self {
            Datatype::String => format!("{XSD}string"),
            Datatype::Boolean => format!("{XSD}boolean"),
            Datatype::Integer => format!("{XSD}integer"),
            Datatype::Double => format!("{XSD}double"),
            Datatype::DateTime => format!("{XSD}dateTime"),
            Datatype::Json => format!("{RDF}JSON"),
        }
    }
}

/// The object of a quad.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Term {
    Iri(Arc<str>),
    Literal { lexical: String, datatype: Datatype },
}

impl Term {
    pub fn iri(iri: impl Into<Arc<str>>) -> Self {
        Term::Iri(iri.into())
    }

    pub fn string(text: impl Into<String>) -> Self {
        Term::Literal {
            lexical: text.into(),
            datatype: Datatype::String,
        }
    }

    pub fn integer(n: impl std::fmt::Display) -> Self {
        Term::Literal {
            lexical: n.to_string(),
            datatype: Datatype::Integer,
        }
    }

    pub fn date_time(at: chrono::DateTime<chrono::Utc>) -> Self {
        Term::Literal {
            lexical: at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
            datatype: Datatype::DateTime,
        }
    }

    /// A JSON value as a literal (§3.3); `None` for `null`, which gives no triple.
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        use serde_json::Value;
        let (lexical, datatype) = match value {
            Value::Null => return None,
            Value::String(s) => (s.clone(), Datatype::String),
            Value::Bool(b) => (b.to_string(), Datatype::Boolean),
            Value::Number(n) if n.is_i64() || n.is_u64() => (n.to_string(), Datatype::Integer),
            Value::Number(n) => (n.to_string(), Datatype::Double),
            Value::Array(_) | Value::Object(_) => (canonical_json(value), Datatype::Json),
        };
        Some(Term::Literal { lexical, datatype })
    }
}

/// JSON with every object's keys in order and no insignificant white space, so one value always
/// has one text whatever order its keys were stored in.
pub fn canonical_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(&map[key], out);
            }
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// One statement in one graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Quad {
    pub graph: Graph,
    pub subject: Arc<str>,
    pub predicate: Arc<str>,
    pub object: Term,
}

impl Quad {
    /// `rdf:type` first, then `rdfs:label`, then every other predicate by IRI: the order a
    /// person reads a node in.
    fn predicate_rank(&self) -> u8 {
        match &*self.predicate {
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type" => 0,
            "http://www.w3.org/2000/01/rdf-schema#label" => 1,
            _ => 2,
        }
    }
}

impl Ord for Quad {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (
            self.graph,
            &self.subject,
            self.predicate_rank(),
            &self.predicate,
            &self.object,
        )
            .cmp(&(
                other.graph,
                &other.subject,
                other.predicate_rank(),
                &other.predicate,
                &other.object,
            ))
    }
}

impl PartialOrd for Quad {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
