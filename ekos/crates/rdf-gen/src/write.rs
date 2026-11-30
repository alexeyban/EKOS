//! Serialisation (RFC 0270 §3.8): N-Quads, TriG and JSON-LD for the whole dataset, Turtle for
//! `graph/facts` alone. The writers are `oxttl`'s and `oxjsonld`'s; this module only hands them the quads in order.

use std::io::{self, Write};

use oxrdf::{GraphNameRef, LiteralRef, NamedNodeRef, QuadRef, TermRef, TripleRef};

use crate::iri::PREFIXES;
use crate::map::Dataset;
use crate::term::{Datatype, Graph, Quad, Term};

/// The syntaxes an export can be written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// One quad per line, sorted: the default. Streamable and diffable.
    NQuads,
    /// The same dataset with prefixes, grouped by graph and subject.
    TriG,
    /// `graph/facts` only: Turtle has no named graphs.
    Turtle,
    /// JSON-LD 1.1, the same dataset as N-Quads, with the prefixes as its context.
    JsonLd,
}

impl Format {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "nquads" | "nq" => Some(Format::NQuads),
            "trig" => Some(Format::TriG),
            "turtle" | "ttl" => Some(Format::Turtle),
            "jsonld" | "json-ld" => Some(Format::JsonLd),
            _ => None,
        }
    }

    /// The format a file name asks for by its extension.
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::from_name(extension)
    }
}

/// The comment at the top of a Turtle export: what the file leaves out.
pub const TURTLE_HEADER: &str = "# EKOS RDF export (RFC 0270), Turtle: the graph `facts` only.\n\
     # Turtle has no named graphs, so the evidence records, anything pending review and the\n\
     # export's own description are not in this file. Write N-Quads or TriG for the whole dataset.\n";

/// The IRIs a dataset's quads borrow when they are handed to `oxrdf`.
pub(crate) struct Refs {
    datatypes: [String; 6],
    graphs: [Option<String>; 4],
}

impl Refs {
    pub(crate) fn of(dataset: &Dataset) -> Self {
        let datatype = |d: Datatype| d.iri();
        Self {
            datatypes: [
                datatype(Datatype::String),
                datatype(Datatype::Boolean),
                datatype(Datatype::Integer),
                datatype(Datatype::Double),
                datatype(Datatype::DateTime),
                datatype(Datatype::Json),
            ],
            graphs: [
                Graph::Default,
                Graph::Facts,
                Graph::Provenance,
                Graph::Claims,
            ]
            .map(|g| g.name().map(|n| dataset.iris.graph(n))),
        }
    }

    fn object<'a>(&'a self, term: &'a Term) -> TermRef<'a> {
        match term {
            // Every IRI was built by `iri.rs` from an encoded name or a checked base.
            Term::Iri(iri) => NamedNodeRef::new_unchecked(iri).into(),
            Term::Literal {
                lexical,
                datatype: Datatype::String,
            } => LiteralRef::new_simple_literal(lexical).into(),
            Term::Literal { lexical, datatype } => LiteralRef::new_typed_literal(
                lexical,
                NamedNodeRef::new_unchecked(&self.datatypes[*datatype as usize]),
            )
            .into(),
        }
    }

    pub(crate) fn quad<'a>(&'a self, q: &'a Quad) -> QuadRef<'a> {
        QuadRef {
            subject: NamedNodeRef::new_unchecked(&q.subject).into(),
            predicate: NamedNodeRef::new_unchecked(&q.predicate),
            object: self.object(&q.object),
            graph_name: match &self.graphs[q.graph as usize] {
                Some(iri) => GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(iri)),
                None => GraphNameRef::DefaultGraph,
            },
        }
    }
}

fn bad_prefix(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, e.to_string())
}

/// Write `dataset` in `format`. The bytes depend on the dataset and the format alone.
pub fn write(dataset: &Dataset, format: Format, mut out: impl Write) -> io::Result<()> {
    let iris = Refs::of(dataset);
    match format {
        Format::NQuads => {
            let mut w = oxttl::NQuadsSerializer::new().for_writer(&mut out);
            for q in &dataset.quads {
                w.serialize_quad(iris.quad(q))?;
            }
            w.finish();
        }
        Format::TriG => {
            let mut serializer = oxttl::TriGSerializer::new();
            for (prefix, namespace) in PREFIXES {
                serializer = serializer
                    .with_prefix(prefix, namespace)
                    .map_err(bad_prefix)?;
            }
            let mut w = serializer.for_writer(&mut out);
            for q in &dataset.quads {
                w.serialize_quad(iris.quad(q))?;
            }
            w.finish()?;
        }
        Format::Turtle => {
            out.write_all(TURTLE_HEADER.as_bytes())?;
            let mut serializer = oxttl::TurtleSerializer::new();
            for (prefix, namespace) in PREFIXES {
                serializer = serializer
                    .with_prefix(prefix, namespace)
                    .map_err(bad_prefix)?;
            }
            let mut w = serializer.for_writer(&mut out);
            for q in dataset.quads.iter().filter(|q| q.graph == Graph::Facts) {
                let quad = iris.quad(q);
                w.serialize_triple(TripleRef::new(quad.subject, quad.predicate, quad.object))?;
            }
            w.finish()?;
        }
        Format::JsonLd => {
            let mut serializer = oxjsonld::JsonLdSerializer::new();
            for (prefix, namespace) in PREFIXES {
                serializer = serializer
                    .with_prefix(prefix, namespace)
                    .map_err(bad_prefix)?;
            }
            let mut w = serializer.for_writer(&mut out);
            for q in &dataset.quads {
                w.serialize_quad(iris.quad(q))?;
            }
            w.finish()?;
        }
    }
    out.flush()
}

/// `dataset` in `format`, as text.
pub fn to_string(dataset: &Dataset, format: Format) -> String {
    let mut bytes = Vec::new();
    write(dataset, format, &mut bytes).expect("writing to memory does not fail");
    String::from_utf8(bytes).expect("the serializers write UTF-8")
}
