//! IRIs (RFC 0270 §3.2): the namespaces, the percent-encoding of names, and where an object, a
//! relationship, an evidence record and a named graph live.

use ekos_kir::{KirId, ObjectKind, RelationshipKind};

/// The vocabulary: classes and fixed properties (prefix `ekos:`).
pub const NS: &str = "https://ekos.dev/ns#";
/// An object kind that is neither built in nor in `ekos_kir::custom_kinds::REGISTRY`.
pub const NS_CUSTOM: &str = "https://ekos.dev/ns/custom#";
/// Relationship kinds (prefix `ekosr:`).
pub const NS_REL: &str = "https://ekos.dev/ns/rel#";
/// Property keys (prefix `ekosp:`).
pub const NS_PROP: &str = "https://ekos.dev/ns/prop#";

pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
pub const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
pub const PROV: &str = "http://www.w3.org/ns/prov#";

/// The prefixes the readable formats (TriG, Turtle) declare.
pub const PREFIXES: [(&str, &str); 8] = [
    ("ekos", NS),
    ("ekosc", NS_CUSTOM),
    ("ekosr", NS_REL),
    ("ekosp", NS_PROP),
    ("rdf", RDF),
    ("rdfs", RDFS),
    ("xsd", XSD),
    ("prov", PROV),
];

/// Why a base IRI was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseIriError(pub String);

impl std::fmt::Display for BaseIriError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "base IRI: {}", self.0)
    }
}

impl std::error::Error for BaseIriError {}

/// `true` for a character RFC 3987 allows unescaped in an IRI path segment or fragment beyond
/// ASCII (`ucschar`). Private-use characters and noncharacters are not in it.
fn is_ucschar(c: char) -> bool {
    let u = c as u32;
    match u {
        0xA0..=0xD7FF | 0xF900..=0xFDCF | 0xFDF0..=0xFFEF => true,
        0x1_0000..=0xD_FFFF => (u & 0xFFFF) <= 0xFFFD,
        0xE_1000..=0xE_FFFD => true,
        _ => false,
    }
}

/// A name as the local part of an IRI. ASCII letters, digits and `-._~` and the non-ASCII
/// characters RFC 3987 allows are kept; every other character — `%` included — is written as the
/// percent-encoded bytes of its UTF-8 form. Because `%` is always encoded, two different names
/// never give the same text.
pub fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut buf = [0u8; 4];
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') || is_ucschar(c) {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push('%');
                out.push(char::from(b"0123456789ABCDEF"[usize::from(b >> 4)]));
                out.push(char::from(b"0123456789ABCDEF"[usize::from(b & 15)]));
            }
        }
    }
    out
}

/// The name a built-in object kind is written with, `None` for a `Custom` one. Exhaustive on
/// purpose: a new variant fails to compile here until [`BUILTIN_OBJECT_KINDS`] has it too.
pub fn builtin_object_kind(kind: &ObjectKind) -> Option<&'static str> {
    Some(match kind {
        ObjectKind::File => "File",
        ObjectKind::Directory => "Directory",
        ObjectKind::Table => "Table",
        ObjectKind::Entity => "Entity",
        ObjectKind::Service => "Service",
        ObjectKind::Api => "Api",
        ObjectKind::BusinessRule => "BusinessRule",
        ObjectKind::BusinessConcept => "BusinessConcept",
        ObjectKind::Dataset => "Dataset",
        ObjectKind::Column => "Column",
        ObjectKind::Pipeline => "Pipeline",
        ObjectKind::Dashboard => "Dashboard",
        ObjectKind::Person => "Person",
        ObjectKind::Model => "Model",
        ObjectKind::Prompt => "Prompt",
        ObjectKind::Agent => "Agent",
        ObjectKind::Unknown => "Unknown",
        ObjectKind::Custom(_) => return None,
    })
}

/// Every built-in object kind with the sentence the vocabulary gives it.
pub const BUILTIN_OBJECT_KINDS: [(&str, &str); 17] = [
    ("File", "A file observed in a source."),
    ("Directory", "A directory observed in a source."),
    ("Table", "A database table."),
    (
        "Entity",
        "A concrete business object, such as one customer record.",
    ),
    ("Service", "A running or deployable service."),
    ("Api", "An interface a service offers."),
    (
        "BusinessRule",
        "A constraint or policy, such as \"an order must have a customer\".",
    ),
    ("BusinessConcept", "A named business idea or term."),
    (
        "Dataset",
        "A logical collection of data, coarser than a table.",
    ),
    ("Column", "One column or field of a table or dataset."),
    ("Pipeline", "A data or build pipeline."),
    ("Dashboard", "A dashboard or report."),
    ("Person", "A human contributor or stakeholder."),
    ("Model", "A trained model artifact."),
    ("Prompt", "A versioned prompt template."),
    ("Agent", "An autonomous agent definition."),
    ("Unknown", "An object whose kind was not determined."),
];

/// The name a built-in relationship kind is written with, `None` for a `Custom` one.
pub fn builtin_relationship_kind(kind: &RelationshipKind) -> Option<&'static str> {
    Some(match kind {
        RelationshipKind::ForeignKey => "ForeignKey",
        RelationshipKind::Calls => "Calls",
        RelationshipKind::Extends => "Extends",
        RelationshipKind::DependsOn => "DependsOn",
        RelationshipKind::OwnedBy => "OwnedBy",
        RelationshipKind::Contains => "Contains",
        RelationshipKind::References => "References",
        RelationshipKind::CoupledWith => "CoupledWith",
        RelationshipKind::Unknown => "Unknown",
        RelationshipKind::Custom(_) => return None,
    })
}

/// Every built-in relationship kind with the sentence the vocabulary gives it.
pub const BUILTIN_RELATIONSHIP_KINDS: [(&str, &str); 9] = [
    (
        "ForeignKey",
        "A column of the subject table refers to the object table.",
    ),
    ("Calls", "The subject calls the object."),
    (
        "Extends",
        "The subject extends or inherits from the object.",
    ),
    ("DependsOn", "The subject depends on the object."),
    ("OwnedBy", "The subject is owned by the object."),
    ("Contains", "The subject contains the object."),
    ("References", "The subject refers to the object."),
    ("CoupledWith", "The subject and the object change together."),
    ("Unknown", "A relationship whose kind was not determined."),
];

/// The class of an object kind: `ekos:<Kind>` for a built-in kind and for one in
/// `custom_kinds::REGISTRY`, `https://ekos.dev/ns/custom#<name>` for any other.
pub fn class(kind: &ObjectKind) -> String {
    match kind {
        ObjectKind::Custom(name) if ekos_kir::custom_kinds::lookup(name).is_some() => {
            format!("{NS}{}", encode(name))
        }
        ObjectKind::Custom(name) => format!("{NS_CUSTOM}{}", encode(name)),
        builtin => format!("{NS}{builtin}"),
    }
}

/// The predicate of a relationship kind. The code has no registry of relationship kinds, so every
/// kind — built in or `Custom` — is its own name under `ekosr:`.
pub fn relationship(kind: &RelationshipKind) -> String {
    format!("{NS_REL}{}", encode(&kind.to_string()))
}

/// The predicate of a property key.
pub fn property(key: &str) -> String {
    format!("{NS_PROP}{}", encode(key))
}

/// A fixed term of the vocabulary.
pub fn term(local: &str) -> String {
    format!("{NS}{local}")
}

/// Where the things of one export live: `urn:uuid:<id>` and `urn:ekos:graph/<name>` by default,
/// or under a base IRI the project chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Iris {
    base: Option<String>,
}

impl Iris {
    /// `base` must be an absolute IRI ending in `/` or `#`, without a query.
    pub fn new(base: Option<&str>) -> Result<Self, BaseIriError> {
        let Some(base) = base else {
            return Ok(Self::default());
        };
        let parsed = oxrdf::NamedNode::new(base)
            .map_err(|e| BaseIriError(format!("`{base}` is not an absolute IRI: {e}")))?;
        if !(base.ends_with('/') || base.ends_with('#')) {
            return Err(BaseIriError(format!("`{base}` must end in `/` or `#`")));
        }
        if base.contains('?') || base[..base.len() - 1].contains('#') {
            return Err(BaseIriError(format!(
                "`{base}` must not hold a query or a fragment"
            )));
        }
        Ok(Self {
            base: Some(parsed.into_string()),
        })
    }

    pub fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    fn node(&self, what: &str, id: &KirId) -> String {
        match &self.base {
            Some(base) => format!("{base}{what}/{id}"),
            None => format!("urn:uuid:{id}"),
        }
    }

    pub fn object(&self, id: &KirId) -> String {
        self.node("object", id)
    }

    pub fn relationship(&self, id: &KirId) -> String {
        self.node("relationship", id)
    }

    pub fn evidence(&self, id: &KirId) -> String {
        self.node("evidence", id)
    }

    /// A column of `owner` (a table, a view), a node written from the owner's `columns`
    /// property (§3.3). The id is derived from the owner's id and the column's name, so it is
    /// the same in every export; it is not the id of anything in the ledger.
    pub fn column(&self, owner: &KirId, name: &str) -> String {
        let seed = format!("ekos-rdf:column:{owner}:{name}");
        let id = KirId(uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_URL,
            seed.as_bytes(),
        ));
        self.node("column", &id)
    }

    pub fn graph(&self, name: &str) -> String {
        match &self.base {
            Some(base) => format!("{base}graph/{name}"),
            None => format!("urn:ekos:graph/{name}"),
        }
    }

    /// The export itself, the subject of the default graph's description.
    pub fn export(&self) -> String {
        match &self.base {
            Some(base) => format!("{base}export"),
            None => "urn:ekos:export".to_string(),
        }
    }
}
