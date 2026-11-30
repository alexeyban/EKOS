//! Reading an export back, for checks: a test, a validation script, a consumer that wants to
//! know what a file says without a triple store. The parsers are `oxttl`'s and `oxjsonld`'s.

use std::collections::BTreeSet;

use crate::write::Format;

/// One quad as text: graph IRI (empty for the default graph), subject IRI, predicate IRI, and
/// the object — an IRI, or a literal as `"<escaped text>"^^<datatype IRI>`.
pub type Row = (String, String, String, String);

/// Why a file could not be read as an EKOS export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// Not valid N-Quads, TriG, Turtle or JSON-LD.
    Syntax(String),
    /// A blank node or a term that is neither an IRI nor a literal: nothing EKOS writes.
    NotAnExport(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Syntax(e) => write!(f, "not valid RDF: {e}"),
            ReadError::NotAnExport(e) => write!(f, "not an EKOS export: {e}"),
        }
    }
}

impl std::error::Error for ReadError {}

fn row(q: oxrdf::Quad) -> Result<Row, ReadError> {
    let graph = match q.graph_name {
        oxrdf::GraphName::NamedNode(n) => n.into_string(),
        oxrdf::GraphName::DefaultGraph => String::new(),
        oxrdf::GraphName::BlankNode(b) => {
            return Err(ReadError::NotAnExport(format!("blank graph name {b}")));
        }
    };
    let subject = match q.subject {
        oxrdf::NamedOrBlankNode::NamedNode(n) => n.into_string(),
        oxrdf::NamedOrBlankNode::BlankNode(b) => {
            return Err(ReadError::NotAnExport(format!("blank subject {b}")));
        }
    };
    let object = match q.object {
        oxrdf::Term::NamedNode(n) => n.into_string(),
        oxrdf::Term::Literal(l) => format!("{:?}^^{}", l.value(), l.datatype().as_str()),
        other => return Err(ReadError::NotAnExport(format!("object {other}"))),
    };
    Ok((graph, subject, q.predicate.into_string(), object))
}

/// The quads of `text`, read as `format`. Turtle has no graphs: its triples come back with an
/// empty graph.
pub fn rows(text: &str, format: Format) -> Result<BTreeSet<Row>, ReadError> {
    let syntax = |e: &dyn std::fmt::Display| ReadError::Syntax(e.to_string());
    match format {
        Format::NQuads => oxttl::NQuadsParser::new()
            .for_slice(text)
            .map(|q| row(q.map_err(|e| syntax(&e))?))
            .collect(),
        Format::TriG => oxttl::TriGParser::new()
            .for_slice(text)
            .map(|q| row(q.map_err(|e| syntax(&e))?))
            .collect(),
        Format::Turtle => oxttl::TurtleParser::new()
            .for_slice(text)
            .map(|t| {
                let t = t.map_err(|e| syntax(&e))?;
                row(oxrdf::Quad::new(
                    t.subject,
                    t.predicate,
                    t.object,
                    oxrdf::GraphName::DefaultGraph,
                ))
            })
            .collect(),
        Format::JsonLd => oxjsonld::JsonLdParser::new()
            .for_slice(text)
            .map(|q| row(q.map_err(|e| syntax(&e))?))
            .collect(),
    }
}
