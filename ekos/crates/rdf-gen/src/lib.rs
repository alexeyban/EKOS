//! RFC 0270 — the EKOS ledger as an RDF 1.1 dataset.
//!
//! Pure rendering over `&KirObject` / `&KirRelationship` / `&KirEvidence`: no store, no file, no
//! network. The caller reads the ledger (through whatever read gate applies to it) and hands the
//! result to [`build`]; [`write`] serialises it as N-Quads, TriG, JSON-LD or Turtle. With the
//! `sparql` feature, `sparql::Engine` answers SPARQL over a built dataset.
//!
//! What "RDF" means here is three checkable properties (RFC 0270 §2):
//!
//! 1. every file is N-Quads 1.1, TriG 1.1 or Turtle 1.1;
//! 2. every subject, predicate and graph name is an absolute IRI, every object an absolute IRI or
//!    a literal with a datatype — there are no blank nodes;
//! 3. meaning is not changed: what the ledger holds as pending review is written to
//!    `graph/claims` as a node and never as a plain edge, what was rejected is not written, and a
//!    `SameAs` is never `owl:sameAs`.
//!
//! ```
//! use ekos_kir::{KirObject, KirRelationship, ObjectKind, RelationshipKind};
//! use ekos_rdf_gen::{Format, Options, build, to_string};
//!
//! let orders = KirObject::new("orders", ObjectKind::Table);
//! let customers = KirObject::new("customers", ObjectKind::Table);
//! let fk = KirRelationship::new(RelationshipKind::ForeignKey, orders.id, customers.id);
//! let dataset = build(&[orders, customers], &[fk], &[], &Options::default()).unwrap();
//! let text = to_string(&dataset, Format::NQuads);
//! assert!(text.contains("<https://ekos.dev/ns/rel#ForeignKey>"));
//! ```

pub mod iri;
mod map;
pub mod read;
#[cfg(feature = "sparql")]
pub mod sparql;
mod term;
pub mod vocab;
mod write;

pub use iri::{BaseIriError, Iris};
pub use map::{
    COLUMNS, Dataset, FIXED_TERMS, MAPPING_SUGGESTIONS, Options, Stats, build, evidence_needed,
    is_written,
};
pub use term::{Datatype, Graph, Quad, Term, canonical_json};
pub use write::{Format, TURTLE_HEADER, to_string, write};
