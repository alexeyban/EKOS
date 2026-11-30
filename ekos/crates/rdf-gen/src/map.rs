//! KIR → quads (RFC 0270 §3.3–§3.6): which graph a thing belongs to, and what is said about it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use ekos_kir::{KirEvidence, KirId, KirObject, KirRelationship, ObjectKind, RelationshipKind};

use crate::iri::{self, BaseIriError, Iris, PROV, RDF, RDFS};
use crate::term::{Datatype, Graph, Quad, Term};

/// The property that holds ontology mapping suggestions (RFC 0170). Written to `graph/claims`
/// only, whatever the standing of the object that carries it: a suggestion is not a decision.
pub const MAPPING_SUGGESTIONS: &str = "mapping_suggestions";
/// The property whose entries are also written as column nodes (§3.3).
pub const COLUMNS: &str = "columns";

/// What to export and how to name it.
#[derive(Debug, Clone)]
pub struct Options {
    /// `None`: `urn:uuid:<id>` and `urn:ekos:graph/<name>`.
    pub base_iri: Option<String>,
    /// Write `graph/claims`: what is pending review.
    pub claims: bool,
    /// Write `graph/provenance`: the evidence records.
    pub provenance: bool,
    /// The time the caller read the ledger at; recorded in the description, not applied here.
    pub as_of: Option<DateTime<Utc>>,
    /// Only objects of these kinds; empty for every kind.
    pub kinds: Vec<ObjectKind>,
    /// Only relationships of these kinds; empty for every kind.
    pub rel_kinds: Vec<RelationshipKind>,
    /// The EKOS version, for the description.
    pub ekos_version: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            base_iri: None,
            claims: false,
            provenance: true,
            as_of: None,
            kinds: Vec::new(),
            rel_kinds: Vec::new(),
            ekos_version: String::new(),
        }
    }
}

/// What an export holds and what it left out, with the reason.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub fact_objects: usize,
    pub claim_objects: usize,
    pub fact_relationships: usize,
    pub claim_relationships: usize,
    /// Evidence records written to `graph/provenance`.
    pub evidence: usize,
    /// Evidence an exported thing lists that the caller did not supply.
    pub evidence_missing: usize,
    /// Objects and relationships with `status: rejected`: never exported.
    pub rejected: usize,
    /// Objects and relationships pending review, left out because claims were not asked for.
    pub claims_omitted: usize,
    /// Agent session memory (RFC 0151): never exported.
    pub session_hidden: usize,
    /// Relationships with an end that is not an exported object.
    pub relationships_without_an_end: usize,
    /// The same, per relationship kind.
    pub without_an_end_by_kind: BTreeMap<String, usize>,
    /// Property values written, and how many of them are `rdf:JSON` literals.
    pub property_values: usize,
    pub json_values: usize,
    /// Exported ids, and how many are random (UUID version 4): those change on a re-compile.
    pub ids: usize,
    pub random_ids: usize,
    /// Column nodes written from `columns` properties (§3.3).
    pub column_nodes: usize,
    /// Quads per graph, in [`Graph`] order.
    pub quads: [usize; 4],
}

impl Stats {
    pub fn total_quads(&self) -> usize {
        self.quads.iter().sum()
    }
}

/// A finished export: sorted quads without duplicates.
#[derive(Debug, Clone)]
pub struct Dataset {
    pub quads: Vec<Quad>,
    pub stats: Stats,
    pub iris: Iris,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Fact,
    Claim,
    Rejected,
    Session,
    FilteredOut,
}

fn status(properties: &HashMap<String, serde_json::Value>) -> Option<&str> {
    properties.get("status").and_then(serde_json::Value::as_str)
}

fn object_standing(o: &KirObject, opts: &Options) -> Standing {
    if ekos_kir::custom_kinds::is_session_object_kind(&o.kind) {
        Standing::Session
    } else if !opts.kinds.is_empty() && !opts.kinds.contains(&o.kind) {
        Standing::FilteredOut
    } else if status(&o.properties) == Some("rejected") {
        Standing::Rejected
    } else if o.is_unconfirmed_claim() {
        Standing::Claim
    } else {
        Standing::Fact
    }
}

/// `true` when an export with `opts` writes `o`: it is not session memory, not rejected, of an
/// asked-for kind, and either accepted or — when claims are asked for — pending review. For a
/// caller that caps how many objects it hands to [`build`].
pub fn is_written(o: &KirObject, opts: &Options) -> bool {
    match object_standing(o, opts) {
        Standing::Fact => true,
        Standing::Claim => opts.claims,
        Standing::Rejected | Standing::Session | Standing::FilteredOut => false,
    }
}

/// The objects and relationships an export writes, each with the graph it goes to.
struct Selection<'a> {
    objects: Vec<(&'a KirObject, Graph)>,
    relationships: Vec<(&'a KirRelationship, Graph)>,
    stats: Stats,
}

fn select<'a>(
    objects: &'a [KirObject],
    relationships: &'a [KirRelationship],
    opts: &Options,
) -> Selection<'a> {
    let mut stats = Stats::default();
    let mut standing: HashMap<KirId, Standing> = HashMap::with_capacity(objects.len());
    let mut kept = Vec::new();
    for o in objects {
        let s = object_standing(o, opts);
        standing.insert(o.id, s);
        match s {
            Standing::Fact => kept.push((o, Graph::Facts)),
            Standing::Claim if opts.claims => kept.push((o, Graph::Claims)),
            Standing::Claim => stats.claims_omitted += 1,
            Standing::Rejected => stats.rejected += 1,
            Standing::Session => stats.session_hidden += 1,
            Standing::FilteredOut => {}
        }
    }
    let mut kept_relationships = Vec::new();
    for r in relationships {
        if !opts.rel_kinds.is_empty() && !opts.rel_kinds.contains(&r.kind) {
            continue;
        }
        let ends = [standing.get(&r.from), standing.get(&r.to)];
        if ends.contains(&Some(&Standing::Session)) {
            stats.session_hidden += 1;
            continue;
        }
        if ends.contains(&Some(&Standing::FilteredOut)) {
            continue;
        }
        if ends.contains(&None) {
            stats.relationships_without_an_end += 1;
            *stats
                .without_an_end_by_kind
                .entry(r.kind.to_string())
                .or_default() += 1;
            continue;
        }
        let own = status(&r.properties);
        if own == Some("rejected") || ends.contains(&Some(&Standing::Rejected)) {
            stats.rejected += 1;
            continue;
        }
        if r.is_pending_review() || ends.contains(&Some(&Standing::Claim)) {
            if opts.claims {
                kept_relationships.push((r, Graph::Claims));
            } else {
                stats.claims_omitted += 1;
            }
            continue;
        }
        kept_relationships.push((r, Graph::Facts));
    }
    Selection {
        objects: kept,
        relationships: kept_relationships,
        stats,
    }
}

/// The evidence ids the export of these objects and relationships refers to, in order. The
/// caller reads exactly these from its store and hands them to [`build`].
pub fn evidence_needed(
    objects: &[KirObject],
    relationships: &[KirRelationship],
    opts: &Options,
) -> Vec<KirId> {
    let selection = select(objects, relationships, opts);
    let mut ids: BTreeMap<String, KirId> = BTreeMap::new();
    let evidence = selection
        .objects
        .iter()
        .flat_map(|(o, _)| &o.evidence)
        .chain(
            selection
                .relationships
                .iter()
                .flat_map(|(r, _)| &r.evidence),
        );
    for id in evidence {
        ids.insert(id.to_string(), *id);
    }
    ids.into_values().collect()
}

/// The fixed predicates and classes, made once per export.
struct Terms {
    rdf_type: Arc<str>,
    label: Arc<str>,
    comment: Arc<str>,
    derived_from: Arc<str>,
    prov_entity: Arc<str>,
    fixed: HashMap<&'static str, Arc<str>>,
    properties: HashMap<String, Arc<str>>,
    kinds: HashMap<String, Arc<str>>,
}

/// Every fixed property and class of the `ekos:` namespace with the sentence the vocabulary
/// gives it. `true` marks a class.
pub const FIXED_TERMS: [(&str, bool, &str); 45] = [
    (
        "Relationship",
        true,
        "A relationship between two objects, as a node: its kind, its two ends, its properties and its evidence.",
    ),
    (
        "Evidence",
        true,
        "A source fragment that a conclusion was derived from.",
    ),
    ("Export", true, "One export of a ledger as an RDF dataset."),
    ("Graph", true, "One of the named graphs of an export."),
    (
        "kind",
        false,
        "The kind of an object, as the ledger names it.",
    ),
    ("from", false, "The object a relationship starts at."),
    ("to", false, "The object a relationship ends at."),
    (
        "relationshipKind",
        false,
        "The kind of a relationship: the predicate its plain edge is written with.",
    ),
    (
        "status",
        false,
        "The review status of an object or relationship, as the ledger records it.",
    ),
    (
        "confidence",
        false,
        "How sure the extractor was of an evidence record, from 0 to 1.",
    ),
    (
        "firstSeen",
        false,
        "When the ledger recorded this version of the thing.",
    ),
    (
        "validFrom",
        false,
        "The start of the time a relationship holds in its domain, when stated.",
    ),
    (
        "validUntil",
        false,
        "The end of the time a relationship holds in its domain, when stated.",
    ),
    (
        "sourcePath",
        false,
        "The path of the source an evidence record points into, relative to its source root.",
    ),
    ("line", false, "The line an evidence record points at."),
    ("column", false, "The column an evidence record points at."),
    (
        "fragment",
        false,
        "The source text of an evidence record, as stored.",
    ),
    (
        "suggestedMapping",
        false,
        "A term of another vocabulary suggested for this item. A suggestion, not a mapping.",
    ),
    (
        "ekosVersion",
        false,
        "The EKOS version that wrote an export.",
    ),
    ("asOf", false, "The time an export read the ledger at."),
    ("baseIri", false, "The base IRI an export was written with."),
    (
        "includes",
        false,
        "An optional graph an export was asked to write.",
    ),
    (
        "kindFilter",
        false,
        "An object kind an export was limited to.",
    ),
    (
        "relationshipKindFilter",
        false,
        "A relationship kind an export was limited to.",
    ),
    (
        "literalNormalization",
        false,
        "How literal text was normalised. `none`: text is written as the ledger stores it, not in Unicode NFC.",
    ),
    ("graph", false, "A named graph of an export."),
    ("quadCount", false, "The number of quads in a graph."),
    ("objectCount", false, "The number of objects in a graph."),
    (
        "relationshipCount",
        false,
        "The number of relationship nodes in a graph.",
    ),
    (
        "evidenceCount",
        false,
        "The number of evidence records in a graph.",
    ),
    (
        "rejectedOmitted",
        false,
        "Objects and relationships with status `rejected`, which an export never writes.",
    ),
    (
        "claimsOmitted",
        false,
        "Objects and relationships pending review that were left out because claims were not asked for.",
    ),
    (
        "relationshipsWithoutAnEnd",
        false,
        "Relationships left out because one end is not an exported object.",
    ),
    (
        "evidenceMissing",
        false,
        "Evidence records an exported thing lists that could not be read.",
    ),
    (
        "randomIds",
        false,
        "Exported ids that are random and change when the sources are compiled again.",
    ),
    (
        "propertyValues",
        false,
        "The number of property values an export wrote.",
    ),
    (
        "jsonValues",
        false,
        "The number of property values written as `rdf:JSON` literals.",
    ),
    (
        "hasColumn",
        false,
        "A column of a table or view: a node written from one entry of its `columns` property.",
    ),
    (
        "columnOf",
        false,
        "The table or view a column node belongs to.",
    ),
    (
        "ordinal",
        false,
        "The position of a column in its table, from 1.",
    ),
    ("dataType", false, "The data type of a column, as declared."),
    ("notNull", false, "Whether a column is declared NOT NULL."),
    (
        "primaryKey",
        false,
        "Whether a column is part of its table's primary key.",
    ),
    ("unique", false, "Whether a column is declared unique."),
    (
        "columnNodes",
        false,
        "The number of column nodes an export wrote from `columns` properties.",
    ),
];

impl Terms {
    fn new() -> Self {
        Self {
            rdf_type: format!("{RDF}type").into(),
            label: format!("{RDFS}label").into(),
            comment: format!("{RDFS}comment").into(),
            derived_from: format!("{PROV}wasDerivedFrom").into(),
            prov_entity: format!("{PROV}Entity").into(),
            fixed: FIXED_TERMS
                .iter()
                .map(|(name, _, _)| (*name, Arc::from(iri::term(name))))
                .collect(),
            properties: HashMap::new(),
            kinds: HashMap::new(),
        }
    }

    fn fixed(&self, name: &'static str) -> Arc<str> {
        self.fixed[name].clone()
    }

    fn property(&mut self, key: &str) -> Arc<str> {
        if let Some(found) = self.properties.get(key) {
            return found.clone();
        }
        let made: Arc<str> = iri::property(key).into();
        self.properties.insert(key.to_string(), made.clone());
        made
    }

    fn class(&mut self, kind: &ObjectKind) -> Arc<str> {
        let key = format!("o:{kind}");
        if let Some(found) = self.kinds.get(&key) {
            return found.clone();
        }
        let made: Arc<str> = iri::class(kind).into();
        self.kinds.insert(key, made.clone());
        made
    }

    fn relationship(&mut self, kind: &RelationshipKind) -> Arc<str> {
        let key = format!("r:{kind}");
        if let Some(found) = self.kinds.get(&key) {
            return found.clone();
        }
        let made: Arc<str> = iri::relationship(kind).into();
        self.kinds.insert(key, made.clone());
        made
    }
}

struct Builder<'a> {
    iris: Iris,
    terms: Terms,
    opts: &'a Options,
    quads: Vec<Quad>,
    stats: Stats,
}

impl Builder<'_> {
    fn push(&mut self, graph: Graph, subject: &Arc<str>, predicate: Arc<str>, object: Term) {
        self.quads.push(Quad {
            graph,
            subject: subject.clone(),
            predicate,
            object,
        });
    }

    fn count_id(&mut self, id: &KirId) {
        self.stats.ids += 1;
        if id.0.get_version_num() == 4 {
            self.stats.random_ids += 1;
        }
    }

    /// The `ekosp:` triples of a property map, `ekos:status` and the evidence links.
    fn common(
        &mut self,
        graph: Graph,
        subject: &Arc<str>,
        properties: &HashMap<String, serde_json::Value>,
        evidence: &[KirId],
        created_at: DateTime<Utc>,
    ) {
        for (key, value) in properties {
            if key == MAPPING_SUGGESTIONS {
                self.suggestions(subject, value);
                continue;
            }
            let Some(term) = Term::from_json(value) else {
                continue;
            };
            self.stats.property_values += 1;
            if matches!(
                term,
                Term::Literal {
                    datatype: Datatype::Json,
                    ..
                }
            ) {
                self.stats.json_values += 1;
            }
            let predicate = self.terms.property(key);
            self.push(graph, subject, predicate, term);
        }
        if let Some(status) = status(properties) {
            let predicate = self.terms.fixed("status");
            self.push(graph, subject, predicate, Term::string(status));
        }
        let first_seen = self.terms.fixed("firstSeen");
        self.push(graph, subject, first_seen, Term::date_time(created_at));
        for id in evidence {
            let predicate = self.terms.derived_from.clone();
            let target = Term::iri(self.iris.evidence(id));
            self.push(graph, subject, predicate, target);
        }
    }

    /// Mapping suggestions go to `graph/claims` and nowhere else (§3.6).
    fn suggestions(&mut self, subject: &Arc<str>, value: &serde_json::Value) {
        if !self.opts.claims {
            return;
        }
        if let Some(term) = Term::from_json(value) {
            let predicate = self.terms.property(MAPPING_SUGGESTIONS);
            self.push(Graph::Claims, subject, predicate, term);
        }
        for item in value.as_array().into_iter().flatten() {
            if let Some(id) = item.get("id").and_then(serde_json::Value::as_str) {
                let predicate = self.terms.fixed("suggestedMapping");
                self.push(Graph::Claims, subject, predicate, Term::string(id));
            }
        }
    }

    fn object(&mut self, o: &KirObject, graph: Graph) {
        let subject: Arc<str> = self.iris.object(&o.id).into();
        self.count_id(&o.id);
        let class = self.terms.class(&o.kind);
        let rdf_type = self.terms.rdf_type.clone();
        self.push(graph, &subject, rdf_type, Term::Iri(class));
        let label = self.terms.label.clone();
        self.push(graph, &subject, label, Term::string(o.name.as_str()));
        let kind = self.terms.fixed("kind");
        self.push(graph, &subject, kind, Term::string(o.kind.to_string()));
        self.common(graph, &subject, &o.properties, &o.evidence, o.created_at);
        if let Some(columns) = o
            .properties
            .get(COLUMNS)
            .and_then(serde_json::Value::as_array)
        {
            self.columns(graph, &subject, &o.id, columns);
        }
        match graph {
            Graph::Claims => self.stats.claim_objects += 1,
            _ => self.stats.fact_objects += 1,
        }
    }

    /// The one promotion of §3.3: each entry of a `columns` property that is a map with a
    /// `name` becomes a node in the owner's graph, linked both ways, with the fields every
    /// analyzer writes the same way. The `rdf:JSON` literal stays: it is the whole value, and
    /// the nodes are the part of it a query can reach. A second entry with a name already seen
    /// is left to the literal.
    fn columns(
        &mut self,
        graph: Graph,
        owner: &Arc<str>,
        owner_id: &KirId,
        columns: &[serde_json::Value],
    ) {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for (position, entry) in columns.iter().enumerate() {
            let Some(name) = entry.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            if name.is_empty() || !seen.insert(name) {
                continue;
            }
            let node: Arc<str> = self.iris.column(owner_id, name).into();
            let rdf_type = self.terms.rdf_type.clone();
            let class = self.terms.class(&ObjectKind::Column);
            self.push(graph, &node, rdf_type, Term::Iri(class));
            let label = self.terms.label.clone();
            self.push(graph, &node, label, Term::string(name));
            let has = self.terms.fixed("hasColumn");
            self.push(graph, owner, has, Term::Iri(node.clone()));
            let of = self.terms.fixed("columnOf");
            self.push(graph, &node, of, Term::Iri(owner.clone()));
            let ordinal = self.terms.fixed("ordinal");
            self.push(graph, &node, ordinal, Term::integer(position + 1));
            if let Some(text) = entry.get("data_type").and_then(serde_json::Value::as_str) {
                let predicate = self.terms.fixed("dataType");
                self.push(graph, &node, predicate, Term::string(text));
            }
            for (key, term) in [
                ("not_null", "notNull"),
                ("primary_key", "primaryKey"),
                ("unique", "unique"),
            ] {
                if let Some(flag) = entry.get(key).and_then(serde_json::Value::as_bool) {
                    let predicate = self.terms.fixed(term);
                    let value = Term::from_json(&serde_json::Value::Bool(flag))
                        .expect("a boolean is a literal");
                    self.push(graph, &node, predicate, value);
                }
            }
            if let Some(text) = entry.get("description").and_then(serde_json::Value::as_str) {
                let comment = self.terms.comment.clone();
                self.push(graph, &node, comment, Term::string(text));
            }
            self.stats.column_nodes += 1;
        }
    }

    fn relationship(&mut self, r: &KirRelationship, graph: Graph) {
        let subject: Arc<str> = self.iris.relationship(&r.id).into();
        self.count_id(&r.id);
        let from: Arc<str> = self.iris.object(&r.from).into();
        let to: Arc<str> = self.iris.object(&r.to).into();
        let kind = self.terms.relationship(&r.kind);
        if graph == Graph::Facts {
            // The plain edge: only what is not pending review is asserted between two objects.
            self.push(Graph::Facts, &from, kind.clone(), Term::Iri(to.clone()));
        }
        let rdf_type = self.terms.rdf_type.clone();
        let class = self.terms.fixed("Relationship");
        self.push(graph, &subject, rdf_type, Term::Iri(class));
        for (name, value) in [
            ("from", Term::Iri(from)),
            ("to", Term::Iri(to)),
            ("relationshipKind", Term::Iri(kind)),
        ] {
            let predicate = self.terms.fixed(name);
            self.push(graph, &subject, predicate, value);
        }
        for (name, at) in [("validFrom", r.valid_from), ("validUntil", r.valid_until)] {
            if let Some(at) = at {
                let predicate = self.terms.fixed(name);
                self.push(graph, &subject, predicate, Term::date_time(at));
            }
        }
        self.common(graph, &subject, &r.properties, &r.evidence, r.created_at);
        match graph {
            Graph::Claims => self.stats.claim_relationships += 1,
            _ => self.stats.fact_relationships += 1,
        }
    }

    fn evidence(&mut self, e: &KirEvidence) {
        let graph = Graph::Provenance;
        let subject: Arc<str> = self.iris.evidence(&e.id).into();
        self.count_id(&e.id);
        let rdf_type = self.terms.rdf_type.clone();
        let class = self.terms.fixed("Evidence");
        self.push(graph, &subject, rdf_type.clone(), Term::Iri(class));
        let entity = self.terms.prov_entity.clone();
        self.push(graph, &subject, rdf_type, Term::Iri(entity));
        let say = |b: &mut Self, name: &'static str, value: Term| {
            let predicate = b.terms.fixed(name);
            b.push(graph, &subject, predicate, value);
        };
        say(self, "sourcePath", Term::string(e.location.path.as_str()));
        if let Some(line) = e.location.line {
            say(self, "line", Term::integer(line));
        }
        if let Some(column) = e.location.column {
            say(self, "column", Term::integer(column));
        }
        say(self, "fragment", Term::string(e.fragment.as_str()));
        say(
            self,
            "confidence",
            Term::Literal {
                lexical: e.confidence.to_string(),
                datatype: Datatype::Double,
            },
        );
        say(self, "firstSeen", Term::date_time(e.created_at));
        self.stats.evidence += 1;
    }

    /// The default graph: what this export is and what each graph holds. A graph that was asked
    /// for and is empty still gets its counts, as triples, since a store may not keep an empty
    /// named graph.
    fn describe(&mut self) {
        let export: Arc<str> = self.iris.export().into();
        let g = Graph::Default;
        let say = |b: &mut Self, name: &'static str, value: Term| {
            let predicate = b.terms.fixed(name);
            b.push(g, &export, predicate, value);
        };
        let rdf_type = self.terms.rdf_type.clone();
        let class = self.terms.fixed("Export");
        self.push(g, &export, rdf_type, Term::Iri(class));
        say(
            self,
            "ekosVersion",
            Term::string(self.opts.ekos_version.as_str()),
        );
        if let Some(at) = self.opts.as_of {
            say(self, "asOf", Term::date_time(at));
        }
        if let Some(base) = self.iris.base().map(str::to_string) {
            say(self, "baseIri", Term::string(base));
        }
        for (on, name) in [
            (self.opts.claims, "claims"),
            (self.opts.provenance, "provenance"),
        ] {
            if on {
                say(self, "includes", Term::string(name));
            }
        }
        for kind in &self.opts.kinds {
            say(self, "kindFilter", Term::string(kind.to_string()));
        }
        for kind in &self.opts.rel_kinds {
            say(
                self,
                "relationshipKindFilter",
                Term::string(kind.to_string()),
            );
        }
        say(self, "literalNormalization", Term::string("none"));
        let s = self.stats.clone();
        for (name, n) in [
            ("rejectedOmitted", s.rejected),
            ("claimsOmitted", s.claims_omitted),
            ("relationshipsWithoutAnEnd", s.relationships_without_an_end),
            ("evidenceMissing", s.evidence_missing),
            ("randomIds", s.random_ids),
            ("propertyValues", s.property_values),
            ("jsonValues", s.json_values),
            ("columnNodes", s.column_nodes),
        ] {
            say(self, name, Term::integer(n));
        }
        let written = [
            (Graph::Facts, true),
            (Graph::Provenance, self.opts.provenance),
            (Graph::Claims, self.opts.claims),
        ];
        for (graph, on) in written {
            if !on {
                continue;
            }
            let name = graph.name().expect("a named graph");
            let node: Arc<str> = self.iris.graph(name).into();
            say(self, "graph", Term::Iri(node.clone()));
            let rdf_type = self.terms.rdf_type.clone();
            let class = self.terms.fixed("Graph");
            self.push(g, &node, rdf_type, Term::Iri(class));
            let label = self.terms.label.clone();
            self.push(g, &node, label, Term::string(name));
            let counts: Vec<(&'static str, usize)> = match graph {
                Graph::Facts => vec![
                    ("objectCount", s.fact_objects),
                    ("relationshipCount", s.fact_relationships),
                ],
                Graph::Claims => vec![
                    ("objectCount", s.claim_objects),
                    ("relationshipCount", s.claim_relationships),
                ],
                _ => vec![("evidenceCount", s.evidence)],
            };
            for (predicate, n) in counts {
                let predicate = self.terms.fixed(predicate);
                self.push(g, &node, predicate, Term::integer(n));
            }
            let predicate = self.terms.fixed("quadCount");
            let n = self.stats.quads[graph as usize];
            self.push(g, &node, predicate, Term::integer(n));
        }
    }
}

/// The export of these objects and relationships. `evidence` is what the caller could read of
/// [`evidence_needed`]; records nothing exported refers to are ignored.
pub fn build(
    objects: &[KirObject],
    relationships: &[KirRelationship],
    evidence: &[KirEvidence],
    opts: &Options,
) -> Result<Dataset, BaseIriError> {
    let iris = Iris::new(opts.base_iri.as_deref())?;
    let selection = select(objects, relationships, opts);
    let mut b = Builder {
        iris,
        terms: Terms::new(),
        opts,
        quads: Vec::new(),
        stats: selection.stats.clone(),
    };
    let mut needed: BTreeSet<String> = BTreeSet::new();
    for (o, graph) in &selection.objects {
        b.object(o, *graph);
        needed.extend(o.evidence.iter().map(KirId::to_string));
    }
    for (r, graph) in &selection.relationships {
        b.relationship(r, *graph);
        needed.extend(r.evidence.iter().map(KirId::to_string));
    }
    if opts.provenance {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for e in evidence {
            let id = e.id.to_string();
            if needed.contains(&id) && seen.insert(id) {
                b.evidence(e);
            }
        }
        b.stats.evidence_missing = needed.len() - seen.len();
    }
    b.quads.sort_unstable();
    b.quads.dedup();
    for q in &b.quads {
        b.stats.quads[q.graph as usize] += 1;
    }
    // The description goes first: it is the default graph, and it states the counts above.
    let body = std::mem::take(&mut b.quads);
    b.describe();
    b.quads.sort_unstable();
    b.stats.quads[Graph::Default as usize] = b.quads.len();
    b.quads.extend(body);
    Ok(Dataset {
        quads: b.quads,
        stats: b.stats,
        iris: b.iris,
    })
}
