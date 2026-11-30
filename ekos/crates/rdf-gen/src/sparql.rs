//! SPARQL over an export (RFC 0270 R2).
//!
//! An [`Engine`] is one export loaded into an in-memory Oxigraph store; [`Engine::query`] answers
//! a SPARQL 1.1 query from it. The engine is Oxigraph's — nothing here evaluates SPARQL. This
//! module decides only what the store holds (exactly the quads of the export, so every rule of
//! the mapping applies to a query as it applies to a file), what a query's default graph is, and
//! the limits a query runs under.
//!
//! Read-only by construction: the text is parsed as a query, so an update (`INSERT`, `DELETE`,
//! `LOAD`, …) is a syntax error; the store is dropped with the engine; and Oxigraph is built
//! without an HTTP client, so a `SERVICE` clause fails instead of reaching the network.

use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use oxigraph::sparql::results::{QueryResultsFormat, QueryResultsSerializer};
use oxigraph::sparql::{CancellationToken, QueryEvaluationError, QueryResults, SparqlEvaluator};
use oxigraph::store::Store;
use oxrdf::{GraphName, NamedNode, Term, Triple, Variable};

use crate::iri::PREFIXES;
use crate::map::Dataset;
use crate::term::Graph;

/// Why a query gave no answer.
#[derive(Debug)]
pub enum SparqlError {
    /// The text is not a SPARQL 1.1 query (an update is not one).
    Syntax(String),
    /// The engine failed while evaluating.
    Evaluation(String),
    /// The query ran longer than the limit it was given.
    Timeout(Duration),
    /// The in-memory store could not be filled.
    Store(String),
    /// The answer cannot be written in the format asked for.
    Format(String),
    /// Queries that passed their time limit are still running on this engine, and it takes no
    /// more until one of them ends.
    Busy(usize),
}

impl std::fmt::Display for SparqlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SparqlError::Syntax(e) => write!(f, "not a SPARQL query: {e}"),
            SparqlError::Evaluation(e) => write!(f, "the query failed: {e}"),
            SparqlError::Timeout(limit) => {
                write!(f, "the query was stopped after {} s", limit.as_secs_f64())
            }
            SparqlError::Store(e) => write!(f, "loading the export: {e}"),
            SparqlError::Format(e) => f.write_str(e),
            SparqlError::Busy(n) => write!(
                f,
                "the engine is busy: {n} earlier queries passed their time limit and are still \
                 running. Try again later, or with a query that names what it joins on"
            ),
        }
    }
}

impl std::error::Error for SparqlError {}

/// The limits one query runs under.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limits {
    /// Stop the query after this long. `None`: no limit.
    pub timeout: Option<Duration>,
    /// Keep at most this many rows (or triples). `None`: all of them.
    pub max_rows: Option<usize>,
}

/// What a query answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// `SELECT`: one row per solution, one cell per variable, `None` where it is unbound.
    Solutions {
        variables: Vec<String>,
        rows: Vec<Vec<Option<Term>>>,
        /// `true` when [`Limits::max_rows`] cut the answer.
        truncated: bool,
    },
    /// `ASK`.
    Boolean(bool),
    /// `CONSTRUCT` / `DESCRIBE`.
    Graph {
        triples: Vec<Triple>,
        truncated: bool,
    },
}

impl Answer {
    /// The rows of a `SELECT` as text cells: an IRI as itself, a literal as its lexical form, an
    /// unbound variable as the empty string. What the tests compare with other reads.
    pub fn cells(&self) -> Vec<Vec<String>> {
        match self {
            Answer::Solutions { rows, .. } => rows
                .iter()
                .map(|row| row.iter().map(|cell| plain(cell.as_ref())).collect())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `true` when a limit cut the answer.
    pub fn truncated(&self) -> bool {
        match self {
            Answer::Solutions { truncated, .. } | Answer::Graph { truncated, .. } => *truncated,
            Answer::Boolean(_) => false,
        }
    }
}

fn plain(term: Option<&Term>) -> String {
    match term {
        None => String::new(),
        Some(Term::NamedNode(n)) => n.as_str().to_string(),
        Some(Term::BlankNode(b)) => b.to_string(),
        Some(Term::Literal(l)) => l.value().to_string(),
    }
}

/// One export, loaded for querying.
pub struct Engine {
    store: Store,
    /// What a query without `FROM` reads as its default graph.
    default_graph: Vec<GraphName>,
    /// Queries running now, the ones a time limit stopped waiting for among them.
    running: Arc<AtomicUsize>,
    /// The quads loaded. Kept, because asking the store walks every quad.
    loaded: usize,
}

/// One running query: counted from its start to the end of its thread.
struct Running(Arc<AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Engine {
    /// Load every quad of `dataset`.
    pub fn load(dataset: &Dataset) -> Result<Self, SparqlError> {
        let store = Store::new().map_err(|e| SparqlError::Store(e.to_string()))?;
        let refs = crate::write::Refs::of(dataset);
        store
            .extend(dataset.quads.iter().map(|q| refs.quad(q).into_owned()))
            .map_err(|e| SparqlError::Store(e.to_string()))?;
        let facts = NamedNode::new_unchecked(
            dataset
                .iris
                .graph(Graph::Facts.name().expect("the facts graph has a name")),
        );
        Ok(Self {
            store,
            default_graph: vec![GraphName::DefaultGraph, facts.into()],
            running: Arc::new(AtomicUsize::new(0)),
            loaded: dataset.quads.len(),
        })
    }

    /// The most queries one engine runs at a time. A query stopped by its time limit counts
    /// until its thread ends, so this is also how many runaway queries an engine can hold.
    pub const MAX_RUNNING: usize = 4;

    /// The number of quads loaded.
    pub fn len(&self) -> usize {
        self.loaded
    }

    /// `true` when nothing was loaded.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Answer `text`.
    ///
    /// The prefixes an export declares (`ekos:`, `ekosr:`, `ekosp:`, `ekosc:`, `rdf:`, `rdfs:`,
    /// `xsd:`, `prov:`) are known without a `PREFIX` line. A query that names no dataset (`FROM`)
    /// reads the export's description and `graph/facts` as its default graph, so a plain pattern
    /// matches accepted facts only; evidence and anything pending review are reached by naming
    /// their graph (`GRAPH <…graph/provenance> { … }`), and are there only when the export was
    /// built with them.
    pub fn query(&self, text: &str, limits: Limits) -> Result<Answer, SparqlError> {
        let token = CancellationToken::new();
        let mut evaluator = SparqlEvaluator::new().with_cancellation_token(token.clone());
        for (prefix, namespace) in PREFIXES {
            evaluator = evaluator
                .with_prefix(prefix, namespace)
                .map_err(|e| SparqlError::Syntax(e.to_string()))?;
        }
        let mut prepared = evaluator
            .parse_query(text)
            .map_err(|e| SparqlError::Syntax(e.to_string()))?;
        if prepared.dataset().is_default_dataset() {
            prepared
                .dataset_mut()
                .set_default_graph(self.default_graph.clone());
        }

        // The query runs on its own thread so that the limit holds whatever the engine is doing:
        // Oxigraph looks at the token only when it reads the store, and a product of sets it
        // already holds in memory reads nothing. Past the limit the token is cancelled and the
        // answer is not waited for; the thread ends at its next read, or with the process.
        // An engine that is kept (the MCP server's) must not collect threads without end.
        let already = self.running.fetch_add(1, Ordering::SeqCst);
        let running = Running(Arc::clone(&self.running));
        if already >= Self::MAX_RUNNING {
            return Err(SparqlError::Busy(already));
        }
        let store = self.store.clone();
        let max_rows = limits.max_rows;
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let _running = running;
            let answer = prepared
                .on_store(&store)
                .execute()
                .and_then(|results| collect(results, max_rows));
            // The receiver is gone when the limit passed first.
            let _ = send.send(answer);
        });
        let answer = match limits.timeout {
            Some(limit) => match receive.recv_timeout(limit) {
                Ok(answer) => answer,
                Err(_) => {
                    token.cancel();
                    return Err(SparqlError::Timeout(limit));
                }
            },
            None => receive
                .recv()
                .map_err(|_| SparqlError::Evaluation("the query thread stopped".into()))?,
        };
        answer.map_err(|e| SparqlError::Evaluation(e.to_string()))
    }
}

fn collect(
    results: QueryResults<'_>,
    max_rows: Option<usize>,
) -> Result<Answer, QueryEvaluationError> {
    let full = |n: usize| max_rows.is_some_and(|max| n >= max);
    match results {
        QueryResults::Boolean(b) => Ok(Answer::Boolean(b)),
        QueryResults::Solutions(solutions) => {
            let variables: Vec<String> = solutions
                .variables()
                .iter()
                .map(|v| v.as_str().to_string())
                .collect();
            let mut rows = Vec::new();
            let mut truncated = false;
            for solution in solutions {
                let solution = solution?;
                if full(rows.len()) {
                    truncated = true;
                    break;
                }
                rows.push(solution.values().to_vec());
            }
            Ok(Answer::Solutions {
                variables,
                rows,
                truncated,
            })
        }
        QueryResults::Graph(found) => {
            let mut triples = Vec::new();
            let mut truncated = false;
            for triple in found {
                let triple = triple?;
                if full(triples.len()) {
                    truncated = true;
                    break;
                }
                triples.push(triple);
            }
            // A graph is a set: written in one order whatever order the engine found it in.
            triples.sort_by_cached_key(ToString::to_string);
            triples.dedup();
            Ok(Answer::Graph { triples, truncated })
        }
    }
}

/// How an answer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultFormat {
    /// A table for a person (a graph answer is written as Turtle).
    Table,
    /// SPARQL 1.1 Query Results JSON.
    Json,
    /// SPARQL 1.1 Query Results CSV.
    Csv,
    /// SPARQL 1.1 Query Results TSV.
    Tsv,
    /// SPARQL Query Results XML.
    Xml,
    /// N-Triples, for a graph answer.
    NTriples,
    /// Turtle with the export's prefixes, for a graph answer.
    Turtle,
}

impl ResultFormat {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "table" => Some(Self::Table),
            "json" | "srj" => Some(Self::Json),
            "csv" => Some(Self::Csv),
            "tsv" => Some(Self::Tsv),
            "xml" | "srx" => Some(Self::Xml),
            "ntriples" | "nt" => Some(Self::NTriples),
            "turtle" | "ttl" => Some(Self::Turtle),
            _ => None,
        }
    }

    fn results(self) -> Option<QueryResultsFormat> {
        match self {
            Self::Json => Some(QueryResultsFormat::Json),
            Self::Csv => Some(QueryResultsFormat::Csv),
            Self::Tsv => Some(QueryResultsFormat::Tsv),
            Self::Xml => Some(QueryResultsFormat::Xml),
            Self::Table | Self::NTriples | Self::Turtle => None,
        }
    }
}

/// An IRI as a person reads it: `ekos:Table` under a known prefix, `<…>` otherwise.
fn compact(iri: &str) -> String {
    for (prefix, namespace) in PREFIXES {
        if let Some(local) = iri.strip_prefix(namespace)
            && !local.is_empty()
            && local
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            return format!("{prefix}:{local}");
        }
    }
    format!("<{iri}>")
}

/// One cell of the table: no line break, so a row stays a line.
fn cell(term: Option<&Term>) -> String {
    let text = match term {
        Some(Term::NamedNode(n)) => compact(n.as_str()),
        other => plain(other),
    };
    text.replace('\n', "\\n").replace('\r', "\\r")
}

fn table(variables: &[String], rows: &[Vec<Option<Term>>], mut out: impl Write) -> io::Result<()> {
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(|c| cell(c.as_ref())).collect())
        .collect();
    let mut widths: Vec<usize> = variables.iter().map(|v| v.chars().count() + 1).collect();
    for row in &cells {
        for (width, text) in widths.iter_mut().zip(row) {
            *width = (*width).max(text.chars().count());
        }
    }
    let line = |texts: Vec<String>, out: &mut dyn Write| -> io::Result<()> {
        let padded: Vec<String> = texts
            .iter()
            .zip(&widths)
            .map(|(text, width)| format!("{text:<width$}"))
            .collect();
        writeln!(out, "{}", padded.join("  ").trim_end())
    };
    line(
        variables.iter().map(|v| format!("?{v}")).collect(),
        &mut out,
    )?;
    line(widths.iter().map(|w| "-".repeat(*w)).collect(), &mut out)?;
    for row in cells {
        line(row, &mut out)?;
    }
    Ok(())
}

fn graph(triples: &[Triple], turtle: bool, mut out: impl Write) -> io::Result<()> {
    if turtle {
        let mut serializer = oxttl::TurtleSerializer::new();
        for (prefix, namespace) in PREFIXES {
            serializer = serializer
                .with_prefix(prefix, namespace)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        }
        let mut w = serializer.for_writer(&mut out);
        for triple in triples {
            w.serialize_triple(triple)?;
        }
        w.finish()?;
    } else {
        let mut w = oxttl::NTriplesSerializer::new().for_writer(&mut out);
        for triple in triples {
            w.serialize_triple(triple)?;
        }
        w.finish();
    }
    Ok(())
}

fn io_error(e: io::Error) -> SparqlError {
    SparqlError::Format(format!("writing the answer: {e}"))
}

/// Write `answer` in `format`. A `SELECT` or `ASK` answer has no N-Triples or Turtle form, and a
/// graph answer none of the result formats; asking for one is an error, not a silent other format.
pub fn write_answer(
    answer: &Answer,
    format: ResultFormat,
    mut out: impl Write,
) -> Result<(), SparqlError> {
    match (answer, format.results()) {
        (Answer::Boolean(b), Some(results)) => {
            QueryResultsSerializer::from_format(results)
                .serialize_boolean_to_writer(&mut out, *b)
                .map_err(io_error)?;
        }
        (Answer::Boolean(b), None) if format == ResultFormat::Table => {
            writeln!(out, "{b}").map_err(io_error)?;
        }
        (
            Answer::Solutions {
                variables, rows, ..
            },
            Some(results),
        ) => {
            let names: Vec<Variable> = variables
                .iter()
                .map(|v| Variable::new_unchecked(v.as_str()))
                .collect();
            let mut w = QueryResultsSerializer::from_format(results)
                .serialize_solutions_to_writer(&mut out, names.clone())
                .map_err(io_error)?;
            for row in rows {
                w.serialize(
                    names
                        .iter()
                        .zip(row)
                        .filter_map(|(name, value)| value.as_ref().map(|v| (name, v))),
                )
                .map_err(io_error)?;
            }
            w.finish().map_err(io_error)?;
        }
        (
            Answer::Solutions {
                variables, rows, ..
            },
            None,
        ) if format == ResultFormat::Table => {
            table(variables, rows, &mut out).map_err(io_error)?;
        }
        (Answer::Graph { triples, .. }, None) => {
            graph(triples, format != ResultFormat::NTriples, &mut out).map_err(io_error)?;
        }
        (Answer::Graph { .. }, Some(_)) => {
            return Err(SparqlError::Format(
                "a CONSTRUCT or DESCRIBE answer is a graph: write it as turtle or ntriples".into(),
            ));
        }
        (Answer::Boolean(_) | Answer::Solutions { .. }, None) => {
            return Err(SparqlError::Format(
                "a SELECT or ASK answer is written as table, json, csv, tsv or xml".into(),
            ));
        }
    }
    out.flush().map_err(io_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let table = ekos_kir::KirObject::new("orders", ekos_kir::ObjectKind::Table);
        let dataset = crate::build(&[table], &[], &[], &crate::Options::default()).unwrap();
        Engine::load(&dataset).unwrap()
    }

    /// Whether a stopped query's thread is still alive depends on what the engine was doing,
    /// so the count is set by hand here: the rule is what is tested, not Oxigraph's timing.
    #[test]
    fn an_engine_at_its_limit_refuses_and_a_refusal_is_not_counted() {
        let e = engine();
        let ask = "ASK { ?t a ekos:Table }";
        e.running.store(Engine::MAX_RUNNING, Ordering::SeqCst);
        for _ in 0..3 {
            match e.query(ask, Limits::default()) {
                Err(SparqlError::Busy(n)) => assert_eq!(n, Engine::MAX_RUNNING),
                other => panic!("not refused: {other:?}"),
            }
        }
        assert_eq!(e.running.load(Ordering::SeqCst), Engine::MAX_RUNNING);
        assert!(SparqlError::Busy(4).to_string().contains("busy"));

        e.running.store(Engine::MAX_RUNNING - 1, Ordering::SeqCst);
        assert_eq!(
            e.query(ask, Limits::default()).unwrap(),
            Answer::Boolean(true)
        );
    }

    #[test]
    fn a_finished_query_is_no_longer_counted() {
        let e = engine();
        for _ in 0..(Engine::MAX_RUNNING * 3) {
            e.query("ASK { ?t a ekos:Table }", Limits::default())
                .unwrap();
        }
        // The answer is sent before the thread ends; give the last one a moment.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while e.running.load(Ordering::SeqCst) > 0 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(e.running.load(Ordering::SeqCst), 0);
    }
}
