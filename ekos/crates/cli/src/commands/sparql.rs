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
pub use with_engine::{answer, run};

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
