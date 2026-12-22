//! Catalog search (RFC 0315 §6, P6.10 slice 1).
//!
//! Pure. Assets, glossary terms and data products are **entries** ranked together. Two signals are fused by
//! reciprocal rank (RRF, k = 60, as RFC 0119's `rrf_fuse`):
//!
//! - **names:** the exact name (which always leads the fused list), then a name starting with the query, then one containing it, then the key (a
//!   qualified name, `<domain>/<term>`) containing it. A person who types a table's name gets that table first.
//! - **BM25** over each entry's search text: for an asset its qualified name, its description, its terms' names and
//!   synonyms, and its labels; for a term its name, synonyms and definition; for a product its name and purpose.
//!
//! The ledger's own BM25 and vector indexes are over ledger objects, not catalog entries; an embedding signal is
//! added once entries have vectors (slice 2). Filters are applied before ranking, so a filtered search is ranked
//! among what it can return.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What a filter can test, per entry. Empty when it does not apply (a term has no layer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facets {
    /// The asset's type, or `term`, `product`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    /// Quality band (`good`, `warning`, `failing`), `unverified`, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    /// Approval state: a term's (`draft`, `approved`, `changed`, `deprecated`), a product's (`proposal`, `draft`,
    /// `published`, `changed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The qualified name, the term's `<domain>/<name>`, the product's name.
    pub key: String,
    pub name: String,
    /// What BM25 reads.
    pub text: String,
    pub facets: Facets,
}

/// Lower-case runs of letters and digits, a plain plural folded: `llx_societe` is `llx`, `societe`; `customers` is
/// `customer` (on both sides, so `addresses` and `addresse` meet); `CustomerEmail` stays one word.
pub fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| fold(&t.to_lowercase()))
        .collect()
}

fn fold(w: &str) -> String {
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

/// An inverted index over entries' text.
pub struct Bm25 {
    postings: HashMap<String, Vec<(u32, u16)>>,
    lengths: Vec<u32>,
    average: f32,
}

const K1: f32 = 1.2;
const B: f32 = 0.75;
const RRF_K: f32 = 60.0;

impl Bm25 {
    pub fn new(entries: &[Entry]) -> Self {
        let mut postings: HashMap<String, Vec<(u32, u16)>> = HashMap::new();
        let mut lengths = Vec::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            let words = tokens(&e.text);
            lengths.push(words.len() as u32);
            let mut tf: HashMap<String, u16> = HashMap::new();
            for w in words {
                *tf.entry(w).or_default() += 1;
            }
            for (w, n) in tf {
                postings.entry(w).or_default().push((i as u32, n));
            }
        }
        let total: u64 = lengths.iter().map(|&l| u64::from(l)).sum();
        let average = if lengths.is_empty() {
            1.0
        } else {
            (total as f32 / lengths.len() as f32).max(1.0)
        };
        Self {
            postings,
            lengths,
            average,
        }
    }

    /// Entries that contain a query word, scored, best first; only those `keep` admits.
    pub fn rank(&self, query: &str, keep: &dyn Fn(usize) -> bool) -> Vec<(usize, f32)> {
        let n = self.lengths.len() as f32;
        let mut words = tokens(query);
        words.sort();
        words.dedup();
        let mut scores: HashMap<u32, f32> = HashMap::new();
        for w in &words {
            let Some(list) = self.postings.get(w) else {
                continue;
            };
            let idf = ((n - list.len() as f32 + 0.5) / (list.len() as f32 + 0.5) + 1.0).ln();
            for &(doc, tf) in list {
                let len = self.lengths[doc as usize] as f32;
                let tf = f32::from(tf);
                *scores.entry(doc).or_default() +=
                    idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * len / self.average));
            }
        }
        let mut out: Vec<(usize, f32)> = scores
            .into_iter()
            .map(|(d, s)| (d as usize, s))
            .filter(|(d, _)| keep(*d))
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }
}

/// Entries whose name or key contains the query, best first: exact name, name prefix, name contains, key contains.
pub fn by_name(entries: &[Entry], query: &str, keep: &dyn Fn(usize) -> bool) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(u8, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(i, _)| keep(*i))
        .filter_map(|(i, e)| {
            let (name, key) = (e.name.to_lowercase(), e.key.to_lowercase());
            let rank = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else if key.contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    hits.sort_by(|a, b| {
        let (x, y) = (&entries[a.1], &entries[b.1]);
        (a.0, prior(&x.facets.kind), x.key.len(), &x.key).cmp(&(
            b.0,
            prior(&y.facets.kind),
            y.key.len(),
            &y.key,
        ))
    });
    hits.into_iter().map(|(_, i)| i).collect()
}

/// Within one class of name match, what a reader more likely means: a term or product, then a table, view or mart,
/// then a routine or code, then a column, then a system. Never ahead of a better name match.
fn prior(kind: &str) -> u8 {
    match kind {
        "term" | "product" => 0,
        "table" | "view" | "mart" => 1,
        "routine" | "code" => 2,
        "column" => 3,
        _ => 4,
    }
}

/// One result: the entry, its fused score, and its rank in each signal (1-based; `None` when absent from it).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hit {
    pub entry: usize,
    pub score: f32,
    pub name_rank: Option<usize>,
    pub text_rank: Option<usize>,
}

/// Rank entries for a query, fusing the two signals. An empty query lists every admitted entry in key order.
pub fn search(
    entries: &[Entry],
    bm25: &Bm25,
    query: &str,
    keep: &dyn Fn(usize) -> bool,
) -> Vec<Hit> {
    if query.trim().is_empty() {
        let mut all: Vec<usize> = (0..entries.len()).filter(|&i| keep(i)).collect();
        all.sort_by(|a, b| entries[*a].key.cmp(&entries[*b].key));
        return all
            .into_iter()
            .map(|i| Hit {
                entry: i,
                score: 0.0,
                name_rank: None,
                text_rank: None,
            })
            .collect();
    }
    let mut hits: HashMap<usize, Hit> = HashMap::new();
    for (rank, i) in by_name(entries, query, keep).into_iter().enumerate() {
        let h = hits.entry(i).or_insert(Hit {
            entry: i,
            score: 0.0,
            name_rank: None,
            text_rank: None,
        });
        h.score += 1.0 / (RRF_K + rank as f32 + 1.0);
        h.name_rank = Some(rank + 1);
    }
    for (rank, (i, _)) in bm25.rank(query, keep).into_iter().enumerate() {
        let h = hits.entry(i).or_insert(Hit {
            entry: i,
            score: 0.0,
            name_rank: None,
            text_rank: None,
        });
        h.score += 1.0 / (RRF_K + rank as f32 + 1.0);
        h.text_rank = Some(rank + 1);
    }
    // An exact name leads, whatever the text says: a person who types a name wants that thing.
    let q = query.trim().to_lowercase();
    let exact = |h: &Hit| entries[h.entry].name.to_lowercase() == q;
    let mut out: Vec<Hit> = hits.into_values().collect();
    out.sort_by(|a, b| {
        exact(b)
            .cmp(&exact(a))
            .then(b.score.total_cmp(&a.score))
            .then_with(|| {
                prior(&entries[a.entry].facets.kind).cmp(&prior(&entries[b.entry].facets.kind))
            })
            .then_with(|| entries[a.entry].key.cmp(&entries[b.entry].key))
    });
    out
}
