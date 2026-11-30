//! `ekos sparql` (RFC 0270 R2): a SPARQL 1.1 query over the ledger.
//!
//! The query runs over exactly what `ekos export rdf` would write: this file builds that export
//! (`export_rdf::dataset`, through the store the CLI opened, so `--read-scope` limits a query as
//! it limits the export), loads it into an in-memory Oxigraph store and hands the text to
//! Oxigraph's engine. Nothing is kept between runs and nothing is written to the ledger.

use std::path::PathBuf;

/// The arguments of `ekos sparql`.
#[derive(Debug, Clone, Default)]
pub struct SparqlArgs {
    pub query: Option<String>,
    pub file: Option<PathBuf>,
    pub format: Option<String>,
    pub out: Option<PathBuf>,
    pub as_of: Option<String>,
    pub include: Option<Vec<String>>,
    pub base_iri: Option<String>,
    /// Seconds; `0` is no limit.
    pub timeout: u64,
    pub max_rows: Option<usize>,
}

#[cfg(not(feature = "sparql"))]
pub fn run(
    _config: &ekos_compiler_core::EkosConfig,
    _cwd: &std::path::Path,
    _args: &SparqlArgs,
) -> anyhow::Result<()> {
    anyhow::bail!(
        "this build of ekos has no SPARQL engine (it was built without the `sparql` feature). \
         `ekos export rdf` writes the same data for any SPARQL store"
    )
}

#[cfg(feature = "sparql")]
pub use with_engine::{EngineCache, agent_engine, agent_query, answer, engine_key, run};

/// The engines an MCP server keeps (none in a build without the `sparql` feature).
#[cfg(not(feature = "sparql"))]
#[derive(Default)]
pub struct EngineCache {
    _nothing: (),
}

#[cfg(not(feature = "sparql"))]
impl EngineCache {
    pub fn clear(&mut self) {}
}

#[cfg(feature = "sparql")]
mod with_engine {
    use std::io::Write;
    use std::path::Path;
    use std::time::Duration;

    use anyhow::{Context, Result, bail};
    use ekos_compiler_core::EkosConfig;
    use ekos_ledger::KnowledgeReader;
    use ekos_rdf_gen::sparql::{Answer, Engine, Limits, ResultFormat, write_answer};

    use super::SparqlArgs;
    use crate::commands::export_rdf::{self, RdfArgs};

    /// The query text: the argument, or the file, or standard input for `-`.
    fn text(args: &SparqlArgs, invoked_from: &Path) -> Result<String> {
        match (&args.query, &args.file) {
            (Some(_), Some(_)) => bail!("give the query as an argument or with --file, not both"),
            (Some(query), None) if query == "-" => {
                std::io::read_to_string(std::io::stdin()).context("reading the query from stdin")
            }
            (Some(query), None) => Ok(query.clone()),
            (None, Some(file)) => {
                let path = invoked_from.join(file);
                std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))
            }
            (None, None) => {
                bail!("no query: give it as an argument, with --file, or `-` for stdin")
            }
        }
    }

    /// The format asked for: `--format`, else the extension of `--out`, else a table.
    fn format_of(args: &SparqlArgs) -> Result<ResultFormat> {
        if let Some(name) = &args.format {
            return ResultFormat::from_name(name).with_context(|| {
                format!("unknown --format `{name}` (want table, json, csv, tsv, xml, turtle or ntriples)")
            });
        }
        Ok(args
            .out
            .as_deref()
            .and_then(Path::extension)
            .and_then(std::ffi::OsStr::to_str)
            .and_then(ResultFormat::from_name)
            .unwrap_or(ResultFormat::Table))
    }

    /// The answer to `query` over what `ledger` holds, as `ekos export rdf` with the same
    /// `--as-of`, `--include` and `--base-iri` would write it.
    pub fn answer(
        config: &EkosConfig,
        ledger: &dyn KnowledgeReader,
        args: &SparqlArgs,
        query: &str,
    ) -> Result<Answer> {
        let opts = export_rdf::options(
            config,
            &RdfArgs {
                as_of: args.as_of.clone(),
                include: args.include.clone(),
                base_iri: args.base_iri.clone(),
                ..RdfArgs::default()
            },
        )?;
        let dataset = export_rdf::dataset(ledger, &opts)?;
        let engine = Engine::load(&dataset)?;
        let limits = Limits {
            timeout: (args.timeout > 0).then(|| Duration::from_secs(args.timeout)),
            max_rows: args.max_rows,
        };
        Ok(engine.query(query, limits)?)
    }

    /// The engines the MCP server keeps between calls, newest last: one per reader's scope,
    /// set of graphs and point in time. Building one reads the whole ledger (minutes on a large
    /// one), so `ekos_sparql` reuses it until the store changes ([`EngineCache::clear`]). Each
    /// holds the export in memory, so only [`EngineCache::KEPT`] are kept.
    #[derive(Default)]
    pub struct EngineCache {
        engines: Vec<(String, std::sync::Arc<Engine>)>,
    }

    impl EngineCache {
        /// How many engines are kept; the least recently used one goes first.
        pub const KEPT: usize = 2;

        pub fn get(&mut self, key: &str) -> Option<std::sync::Arc<Engine>> {
            let at = self.engines.iter().position(|(k, _)| k == key)?;
            let found = self.engines.remove(at);
            let engine = std::sync::Arc::clone(&found.1);
            self.engines.push(found);
            Some(engine)
        }

        pub fn put(&mut self, key: String, engine: std::sync::Arc<Engine>) {
            self.engines.retain(|(k, _)| *k != key);
            self.engines.push((key, engine));
            while self.engines.len() > Self::KEPT {
                self.engines.remove(0);
            }
        }

        pub fn clear(&mut self) {
            self.engines.clear();
        }

        pub fn len(&self) -> usize {
            self.engines.len()
        }

        pub fn is_empty(&self) -> bool {
            self.engines.is_empty()
        }
    }

    /// What of `ekos_sparql`'s arguments decides which export is loaded: the graphs and the
    /// point in time. The caller adds the reader's scope.
    pub fn engine_key(args: &serde_json::Value) -> String {
        let include = args
            .get("include")
            .map(std::string::ToString::to_string)
            .unwrap_or_default();
        let as_of = args
            .get("as_of")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        format!("{include}\u{1f}{as_of}")
    }

    fn include_arg(args: &serde_json::Value) -> Result<Option<Vec<String>>> {
        match args.get("include") {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(one)) => Ok(Some(vec![one.clone()])),
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .context("`include` must hold graph names")
                })
                .collect::<Result<Vec<_>>>()
                .map(Some),
            Some(_) => bail!("`include` must be a list of graph names"),
        }
    }

    /// The engine for `ekos_sparql`'s `include` and `as_of`, over what `ledger` lets its reader
    /// see.
    pub fn agent_engine(
        config: &EkosConfig,
        ledger: &dyn KnowledgeReader,
        args: &serde_json::Value,
    ) -> Result<Engine> {
        let opts = export_rdf::options(
            config,
            &RdfArgs {
                as_of: args
                    .get("as_of")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string),
                include: include_arg(args)?,
                ..RdfArgs::default()
            },
        )?;
        Ok(Engine::load(&export_rdf::dataset(ledger, &opts)?)?)
    }

    /// `ekos_sparql`: one query on a loaded engine. `format` is `json` (the default: the W3C
    /// result document, as JSON in `results`), or a text format in `text`.
    pub fn agent_query(
        engine: &Engine,
        args: &serde_json::Value,
        reused: bool,
    ) -> Result<serde_json::Value> {
        use serde_json::{Value, json};
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .context("`query` is required: a SPARQL 1.1 query")?;
        if query.len() > 20_000 {
            bail!("`query` is longer than 20000 characters");
        }
        let format_name = args.get("format").and_then(Value::as_str).unwrap_or("json");
        let format = ResultFormat::from_name(format_name).with_context(|| {
            format!("unknown format `{format_name}` (want json, csv, tsv, xml, table, turtle or ntriples)")
        })?;
        let number = |key: &str, default: u64, most: u64| -> Result<u64> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(v) => match v.as_u64() {
                    Some(n) if (1..=most).contains(&n) => Ok(n),
                    _ => bail!("`{key}` must be a whole number from 1 to {most}"),
                },
            }
        };
        let limits = Limits {
            timeout: Some(Duration::from_secs(number("timeout", 30, 300)?)),
            max_rows: Some(number("max_rows", 1000, 100_000)? as usize),
        };
        let answer = engine.query(query, limits)?;
        // A graph answer has no result document: Turtle unless N-Triples was asked for.
        let (format, format_name) = match (&answer, format) {
            (Answer::Graph { .. }, ResultFormat::NTriples) => (format, "ntriples"),
            (Answer::Graph { .. }, _) => (ResultFormat::Turtle, "turtle"),
            _ => (format, format_name),
        };
        let mut text = Vec::new();
        write_answer(&answer, format, &mut text)?;
        let text = String::from_utf8(text).context("the answer is not UTF-8")?;
        let mut out = json!({
            "format": format_name,
            "truncated": answer.truncated(),
            "quads_loaded": engine.len(),
            "engine_reused": reused,
        });
        let body = if format == ResultFormat::Json {
            (
                "results",
                serde_json::from_str(&text).context("the result document")?,
            )
        } else {
            ("text", Value::String(text))
        };
        out[body.0] = body.1;
        Ok(out)
    }

    /// `ekos sparql`.
    pub fn run(config: &EkosConfig, cwd: &Path, args: &SparqlArgs) -> Result<()> {
        let query = text(args, cwd)?;
        let format = format_of(args)?;
        let ledger = crate::commands::store::open_store_read_only(config, cwd)?;
        let answer = answer(config, &*ledger, args, &query)?;
        match &args.out {
            Some(path) => {
                let file = std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?;
                write_answer(&answer, format, std::io::BufWriter::new(file))
                    .with_context(|| format!("writing {}", path.display()))?;
                println!("Wrote {}.", path.display());
            }
            None => {
                let stdout = std::io::stdout();
                let mut out = std::io::BufWriter::new(stdout.lock());
                write_answer(&answer, format, &mut out)?;
                out.flush()?;
            }
        }
        if answer.truncated() {
            // On stderr: stdout may be a result document another program reads.
            eprintln!(
                "note: the answer was cut at --max-rows {}",
                args.max_rows.unwrap_or_default()
            );
        }
        Ok(())
    }
}
