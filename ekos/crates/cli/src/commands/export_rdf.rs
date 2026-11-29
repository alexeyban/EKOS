//! `ekos export rdf` (RFC 0270): the ledger as an RDF 1.1 dataset.
//!
//! This file only reads the store and writes the file. What a thing becomes in RDF is decided in
//! `ekos-rdf-gen`, which is pure. Everything is read through the store the CLI opened, so a read
//! scope (`--read-scope`, RFC 0181) limits the export exactly as it limits `ekos ekl`; nothing
//! beside the ledger is read.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use ekos_compiler_core::EkosConfig;
use ekos_ledger::KnowledgeReader;
use ekos_rdf_gen::{Dataset, Format, Options};

/// The arguments of `ekos export rdf`.
#[derive(Debug, Clone, Default)]
pub struct RdfArgs {
    pub format: Option<String>,
    pub out: Option<PathBuf>,
    pub as_of: Option<String>,
    /// `claims`, `provenance`, `none`; `None`: `[rdf] include`, else `provenance`.
    pub include: Option<Vec<String>>,
    pub kinds: Vec<String>,
    pub rel_kinds: Vec<String>,
    pub base_iri: Option<String>,
    pub vocabulary: bool,
}

/// The format asked for: `--format`, else the extension of `--out`, else N-Quads.
fn format_of(args: &RdfArgs) -> Result<Format> {
    if let Some(name) = &args.format {
        return Format::from_name(name)
            .with_context(|| format!("unknown --format `{name}` (want nquads, trig or turtle)"));
    }
    let by_extension = args
        .out
        .as_deref()
        .and_then(Path::extension)
        .and_then(std::ffi::OsStr::to_str)
        .and_then(Format::from_extension);
    Ok(by_extension.unwrap_or(Format::NQuads))
}

/// `(claims, provenance)` from the names given on the command line or in `[rdf] include`.
fn includes(names: &[String]) -> Result<(bool, bool)> {
    let mut claims = false;
    let mut provenance = false;
    for name in names.iter().flat_map(|n| n.split(',')).map(str::trim) {
        match name {
            "claims" => claims = true,
            "provenance" => provenance = true,
            "none" | "" => {}
            other => bail!("unknown graph `{other}` to include (want claims, provenance or none)"),
        }
    }
    Ok((claims, provenance))
}

/// The options of one export, from the arguments and `[rdf]`.
pub fn options(config: &EkosConfig, args: &RdfArgs) -> Result<Options> {
    let (claims, provenance) = includes(args.include.as_deref().unwrap_or(&config.rdf.include))?;
    let as_of = match &args.as_of {
        Some(text) => Some(
            DateTime::parse_from_rfc3339(text)
                .with_context(|| format!("--as-of `{text}` is not an RFC 3339 time"))?
                .with_timezone(&Utc),
        ),
        None => None,
    };
    let split = |names: &[String]| -> Vec<String> {
        names
            .iter()
            .flat_map(|n| n.split(','))
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect()
    };
    Ok(Options {
        base_iri: args
            .base_iri
            .clone()
            .or_else(|| config.rdf.base_iri.clone()),
        claims,
        provenance,
        as_of,
        kinds: split(&args.kinds)
            .iter()
            .map(|k| ekos_read::kinds::parse_object_kind(k))
            .collect(),
        rel_kinds: split(&args.rel_kinds)
            .iter()
            .map(|k| k.parse().expect("parsing a relationship kind never fails"))
            .collect(),
        ekos_version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

/// The export of what `ledger` holds, read as of `opts.as_of` when set.
pub fn dataset(ledger: &dyn KnowledgeReader, opts: &Options) -> Result<Dataset> {
    let (objects, relationships) = match opts.as_of {
        Some(at) => (ledger.all_objects_at(at)?, ledger.all_relationships_at(at)?),
        None => (ledger.all_objects()?, ledger.all_relationships()?),
    };
    let mut evidence = Vec::new();
    if opts.provenance {
        for id in ekos_rdf_gen::evidence_needed(&objects, &relationships, opts) {
            // A record the reader may not see, or that the ledger lost, is counted as missing.
            if let Some(found) = ledger.get_evidence(&id)? {
                evidence.push(found);
            }
        }
    }
    Ok(ekos_rdf_gen::build(
        &objects,
        &relationships,
        &evidence,
        opts,
    )?)
}

/// What an export wrote and left out, for a person.
fn summary(path: &Path, bytes: u64, d: &Dataset) -> String {
    let s = &d.stats;
    let share = |part: usize, whole: usize| {
        if whole == 0 {
            0.0
        } else {
            100.0 * part as f64 / whole as f64
        }
    };
    let without_an_end: Vec<String> = s
        .without_an_end_by_kind
        .iter()
        .map(|(kind, n)| format!("{kind} {n}"))
        .collect();
    let without_an_end = if without_an_end.is_empty() {
        String::new()
    } else {
        format!(" ({})", without_an_end.join(", "))
    };
    format!(
        "Wrote {} — {} quad(s), {bytes} byte(s).\n\
         \x20 facts: {} object(s), {} relationship(s), {} quad(s)\n\
         \x20 provenance: {} evidence record(s), {} quad(s); {} could not be read\n\
         \x20 claims: {} object(s), {} relationship(s), {} quad(s)\n\
         \x20 left out: {} rejected, {} pending review, {} relationship(s) without an exported end{without_an_end}\n\
         \x20 property values: {}, of them rdf:JSON: {} ({:.1}%)\n\
         \x20 ids: {}, of them random (change on a re-compile): {} ({:.1}%)",
        path.display(),
        s.total_quads(),
        s.fact_objects,
        s.fact_relationships,
        s.quads[1],
        s.evidence,
        s.quads[2],
        s.evidence_missing,
        s.claim_objects,
        s.claim_relationships,
        s.quads[3],
        s.rejected,
        s.claims_omitted,
        s.relationships_without_an_end,
        s.property_values,
        s.json_values,
        share(s.json_values, s.property_values),
        s.ids,
        s.random_ids,
        share(s.random_ids, s.ids),
    )
}

/// `ekos export rdf`.
pub fn rdf(config: &EkosConfig, cwd: &Path, args: &RdfArgs) -> Result<()> {
    if args.vocabulary {
        let text = ekos_rdf_gen::vocab::turtle();
        return match &args.out {
            Some(path) => {
                std::fs::write(path, &text).with_context(|| format!("writing {}", path.display()))
            }
            None => {
                print!("{text}");
                Ok(())
            }
        };
    }
    let format = format_of(args)?;
    let opts = options(config, args)?;
    // Checked before the ledger is read: a bad base IRI should not cost a full read.
    ekos_rdf_gen::Iris::new(opts.base_iri.as_deref())?;
    let ledger = crate::commands::store::open_store_read_only(config, cwd)?;
    let dataset = dataset(&*ledger, &opts)?;
    match &args.out {
        Some(path) => {
            let file = std::fs::File::create(path)
                .with_context(|| format!("creating {}", path.display()))?;
            let mut out = std::io::BufWriter::new(file);
            ekos_rdf_gen::write(&dataset, format, &mut out)
                .with_context(|| format!("writing {}", path.display()))?;
            out.flush()?;
            let bytes = std::fs::metadata(path)
                .as_ref()
                .map_or(0, std::fs::Metadata::len);
            println!("{}", summary(path, bytes, &dataset));
        }
        None => {
            let stdout = std::io::stdout();
            let out = std::io::BufWriter::new(stdout.lock());
            ekos_rdf_gen::write(&dataset, format, out).context("writing to standard output")?;
        }
    }
    Ok(())
}
