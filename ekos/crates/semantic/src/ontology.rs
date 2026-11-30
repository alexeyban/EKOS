//! RFC 0170 Phase 4 — ontology mapping **suggestions** (hypotheses only).
//!
//! The vocabulary is the user's: a file named by `[semantics] ontology`, listing terms with an id
//! (a CURIE or URI), a label and optional synonyms. EKOS ships no vocabulary and invents no URI.
//! A suggestion is made only on exact word equality (`words_key`): a label match is an *exact*
//! suggestion, a synonym match a *close* one. Suggestions never become LinkML `exact_mappings`
//! on their own — they are exported as `ekos_suggested_*` annotations for a human to adopt.
//!
//! The file is YAML or JSON (`terms: [{id, label, synonyms}]`), or — RFC 0270 R4 — Turtle with
//! SKOS labels ([`Vocabulary::from_turtle`]). Either way only names are read from it.

use crate::business_semantics::words_key;
use serde::{Deserialize, Serialize};

/// One vocabulary term.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OntologyTerm {
    /// `schema:Invoice` or a full URI.
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub synonyms: Vec<String>,
}

/// A vocabulary file: `terms:` (and optional `prefixes:`, kept for the export).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vocabulary {
    #[serde(default)]
    pub prefixes: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub terms: Vec<OntologyTerm>,
}

/// One suggested mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub label: String,
    /// `exact` (label) or `close` (synonym).
    pub match_type: String,
}

const SKOS: &str = "http://www.w3.org/2004/02/skos/core#";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

/// What one subject of a Turtle vocabulary says about itself.
#[derive(Default)]
struct Labels {
    /// `skos:prefLabel`, as (language tag, text).
    preferred: Vec<(String, String)>,
    /// `skos:altLabel` and `skos:hiddenLabel`.
    alternative: Vec<String>,
    /// `rdfs:label`: the name when there is no `skos:prefLabel`.
    plain: Vec<(String, String)>,
    /// A `skos:ConceptScheme` or `skos:Collection`: a container of terms, not a term.
    container: bool,
}

/// The label to show from several in different languages: the untagged one, else English, else
/// the first by language tag — the same choice for the same file, whatever order it was read in.
fn chosen(labels: &mut [(String, String)]) -> Option<String> {
    labels.sort_by_key(|(language, text)| {
        let rank = match language.as_str() {
            "" => 0,
            l if l == "en" || l.starts_with("en-") => 1,
            _ => 2,
        };
        (rank, language.clone(), text.clone())
    });
    labels.first().map(|(_, text)| text.clone())
}

impl Vocabulary {
    /// A vocabulary written in Turtle with SKOS (RFC 0270 R4): every IRI with a `skos:prefLabel`
    /// (or, without one, an `rdfs:label`) is a term; `skos:altLabel`, `skos:hiddenLabel` and
    /// the labels in other languages are its synonyms. A term's id is its IRI, shortened with a
    /// prefix the file declares when one fits, and only the prefixes in use are kept — so a
    /// SKOS file and the YAML file that lists the same terms give the same vocabulary.
    ///
    /// Only labels are read. `skos:exactMatch`, `skos:broader` and every other statement are
    /// ignored: a vocabulary gives names to suggest, never facts.
    pub fn from_turtle(text: &str) -> Result<Self, String> {
        use std::collections::BTreeMap;
        let mut parser = oxttl::TurtleParser::new().for_slice(text);
        let mut subjects: BTreeMap<String, Labels> = BTreeMap::new();
        for triple in parser.by_ref() {
            let triple = triple.map_err(|e| format!("{e}"))?;
            // A blank node has no id to suggest.
            let oxrdf::NamedOrBlankNode::NamedNode(subject) = triple.subject else {
                continue;
            };
            let predicate = triple.predicate.as_str();
            let entry = subjects.entry(subject.into_string()).or_default();
            match triple.object {
                oxrdf::Term::Literal(literal) => {
                    let language = literal.language().unwrap_or_default().to_lowercase();
                    let value = literal.value().trim().to_string();
                    if value.is_empty() {
                        continue;
                    }
                    match predicate.strip_prefix(SKOS) {
                        Some("prefLabel") => entry.preferred.push((language, value)),
                        Some("altLabel" | "hiddenLabel") => entry.alternative.push(value),
                        _ if predicate == RDFS_LABEL => entry.plain.push((language, value)),
                        _ => {}
                    }
                }
                oxrdf::Term::NamedNode(class) if predicate == RDF_TYPE => {
                    if matches!(
                        class.as_str().strip_prefix(SKOS),
                        Some("ConceptScheme" | "Collection" | "OrderedCollection")
                    ) {
                        entry.container = true;
                    }
                }
                _ => {}
            }
        }
        let declared: Vec<(String, String)> = parser
            .prefixes()
            .map(|(prefix, namespace)| (prefix.to_string(), namespace.to_string()))
            .collect();
        // The longest namespace that fits, when what is left is a plain local name.
        let shorten = |iri: &str| -> Option<(String, String)> {
            declared
                .iter()
                .filter(|(prefix, namespace)| {
                    !prefix.is_empty() && iri.starts_with(namespace.as_str())
                })
                .max_by_key(|(_, namespace)| namespace.len())
                .and_then(|(prefix, namespace)| {
                    let local = &iri[namespace.len()..];
                    let plain = !local.is_empty()
                        && local
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
                    plain.then(|| (prefix.clone(), format!("{prefix}:{local}")))
                })
        };
        let mut vocabulary = Self::default();
        for (iri, mut labels) in subjects {
            if labels.container {
                continue;
            }
            let from_skos = !labels.preferred.is_empty();
            let named = if from_skos {
                &mut labels.preferred
            } else {
                &mut labels.plain
            };
            let Some(label) = chosen(named) else {
                continue;
            };
            let mut synonyms: Vec<String> = named
                .iter()
                .map(|(_, text)| text.clone())
                .chain(labels.alternative.iter().cloned())
                .filter(|text| *text != label)
                .collect();
            synonyms.sort();
            synonyms.dedup();
            let id = match shorten(&iri) {
                Some((prefix, curie)) => {
                    let namespace = declared
                        .iter()
                        .find(|(p, _)| *p == prefix)
                        .map(|(_, n)| n.clone())
                        .unwrap_or_default();
                    vocabulary.prefixes.insert(prefix, namespace);
                    curie
                }
                None => iri,
            };
            vocabulary.terms.push(OntologyTerm {
                id,
                label,
                synonyms,
            });
        }
        vocabulary.terms.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(vocabulary)
    }

    /// Suggestions for something named `name` (any spelling: `OpenOrder`, `open_order`, …).
    pub fn suggest(&self, name: &str) -> Vec<Suggestion> {
        let key = words_key(name);
        if key.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Suggestion> = Vec::new();
        for t in &self.terms {
            let match_type = if words_key(&t.label) == key {
                "exact"
            } else if t.synonyms.iter().any(|s| words_key(s) == key) {
                "close"
            } else {
                continue;
            };
            out.push(Suggestion {
                id: t.id.clone(),
                label: t.label.clone(),
                match_type: match_type.into(),
            });
        }
        out.sort_by(|a, b| (a.match_type.as_str(), &a.id).cmp(&(b.match_type.as_str(), &b.id)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_need_exact_words_and_say_how_they_matched() {
        let v = Vocabulary {
            prefixes: Default::default(),
            terms: vec![
                OntologyTerm {
                    id: "schema:Invoice".into(),
                    label: "Invoice".into(),
                    synonyms: vec!["bill".into()],
                },
                OntologyTerm {
                    id: "schema:Order".into(),
                    label: "Order".into(),
                    synonyms: vec![],
                },
            ],
        };
        assert_eq!(v.suggest("invoices")[0].match_type, "exact");
        assert_eq!(v.suggest("Bill")[0].id, "schema:Invoice");
        assert_eq!(v.suggest("Bill")[0].match_type, "close");
        assert!(v.suggest("order_line").is_empty(), "no partial matches");
        assert!(v.suggest("").is_empty());
    }

    const SKOS_FILE: &str = r#"
        @prefix skos:   <http://www.w3.org/2004/02/skos/core#> .
        @prefix rdfs:   <http://www.w3.org/2000/01/rdf-schema#> .
        @prefix schema: <https://schema.org/> .
        @prefix fin:    <https://vocab.example.org/finance/> .

        <https://vocab.example.org/finance/> a skos:ConceptScheme ;
            skos:prefLabel "Finance terms"@en .

        schema:Invoice a skos:Concept ;
            skos:inScheme <https://vocab.example.org/finance/> ;
            skos:prefLabel "Invoice"@en, "Rechnung"@de ;
            skos:altLabel "bill"@en ;
            skos:hiddenLabel "invioce" ;
            skos:exactMatch <https://other.example.org/Invoice> ;
            skos:definition "A request for payment."@en .

        schema:Order skos:prefLabel "Order" , "Commande"@fr .

        fin:open-order rdfs:label "Open order" .

        <https://vocab.example.org/finance/a/b> skos:prefLabel "Ledger account"@en .

        [] skos:prefLabel "nameless" .
        fin:empty skos:prefLabel "  " .
    "#;

    /// The same vocabulary as a person would list it by hand (JSON here; the loader also
    /// reads YAML).
    const LISTED: &str = r#"{
        "prefixes": {
            "schema": "https://schema.org/",
            "fin": "https://vocab.example.org/finance/"
        },
        "terms": [
            {"id": "fin:open-order", "label": "Open order"},
            {"id": "https://vocab.example.org/finance/a/b", "label": "Ledger account"},
            {"id": "schema:Invoice", "label": "Invoice",
             "synonyms": ["Rechnung", "bill", "invioce"]},
            {"id": "schema:Order", "label": "Order", "synonyms": ["Commande"]}
        ]
    }"#;

    #[test]
    fn a_skos_file_is_the_vocabulary_of_the_same_terms_listed_by_hand() {
        let from_skos = Vocabulary::from_turtle(SKOS_FILE).unwrap();
        let from_yaml: Vocabulary = serde_json::from_str(LISTED).unwrap();
        assert_eq!(from_skos, from_yaml);
        for name in [
            "invoices",
            "Bill",
            "rechnung",
            "open_order",
            "OpenOrder",
            "order",
            "commande",
            "LedgerAccount",
            "finance_terms",
            "nameless",
            "order_line",
        ] {
            assert_eq!(from_skos.suggest(name), from_yaml.suggest(name), "{name}");
        }
        assert_eq!(from_skos.suggest("Bill")[0].match_type, "close");
        assert_eq!(from_skos.suggest("open order")[0].id, "fin:open-order");
        // A scheme names a set of terms and is not one; a blank node has no id.
        assert!(from_skos.suggest("Finance terms").is_empty());
        assert!(from_skos.suggest("nameless").is_empty());
        // What a vocabulary says beyond names is not read: no mapping comes from the file.
        let text = serde_json::to_string(&from_skos).unwrap();
        assert!(!text.contains("other.example.org") && !text.contains("request for payment"));
    }

    #[test]
    fn a_skos_file_reads_the_same_whatever_order_its_statements_are_in() {
        let reversed: String = {
            let (head, body) = SKOS_FILE.split_at(
                SKOS_FILE
                    .find("<https://vocab.example.org/finance/> a")
                    .unwrap(),
            );
            let mut blocks: Vec<&str> = body.split("\n\n").collect();
            blocks.reverse();
            format!("{head}{}", blocks.join("\n\n"))
        };
        assert_eq!(
            Vocabulary::from_turtle(&reversed).unwrap(),
            Vocabulary::from_turtle(SKOS_FILE).unwrap()
        );
    }

    #[test]
    fn the_label_shown_is_untagged_then_english_then_the_first_language() {
        let term = |labels: &str| -> OntologyTerm {
            let file = format!(
                "@prefix skos: <http://www.w3.org/2004/02/skos/core#> .\n<urn:t> skos:prefLabel {labels} ."
            );
            Vocabulary::from_turtle(&file).unwrap().terms.remove(0)
        };
        assert_eq!(
            term(r#""Rechnung"@de, "Invoice"@en-GB, "Facture"@fr"#).label,
            "Invoice"
        );
        assert_eq!(term(r#""Rechnung"@de, "Faktura""#).label, "Faktura");
        let german_first = term(r#""Facture"@fr, "Rechnung"@de"#);
        assert_eq!(german_first.label, "Rechnung");
        assert_eq!(german_first.synonyms, ["Facture"]);
        assert_eq!(german_first.id, "urn:t");
    }

    #[test]
    fn text_that_is_not_turtle_is_an_error_with_the_place() {
        let error = Vocabulary::from_turtle("terms:\n  - id: x").unwrap_err();
        assert!(error.contains("line 1"), "{error}");
        assert_eq!(Vocabulary::from_turtle("").unwrap(), Vocabulary::default());
    }
}
