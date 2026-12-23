//! OpenLineage in (RFC 0317 §5): run events other tools post (an Airflow DAG, a Spark job, another dbt) become
//! `OpenLineageRun` records, and the datasets they read and write become **imported** lineage — proposals, never an
//! overwrite of what EKOS compiled. Pure: a JSON event in, a sanitized record out; matching to assets is over the
//! catalog's index.
//!
//! - **Only names and counts arrive.** A dataset keeps its schema's field names and types, its column lineage and
//!   the counts of its quality and output facets (row count, bytes, null and distinct counts). Every other facet —
//!   a job's SQL, a quality facet's minimum, maximum or quantiles, a sample of rows — is dropped on the way in and
//!   only its name is kept, so a reader can see what was dropped (RFC 0043).
//! - **Matching never guesses.** A dataset is the asset its namespace and name name when exactly one asset does;
//!   otherwise it is an external asset of its own.

use crate::assets::{Asset, AssetType, Index, Layer};
use ekos_kir::{KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub const RUN_KIND: &str = "OpenLineageRun";
/// Limits on what one event may bring.
pub const MAX_DATASETS: usize = 500;
pub const MAX_FIELDS: usize = 2_000;
const MAX_TEXT: usize = 400;

/// Quality and output facet counts kept; anything else in those facets carries values and is dropped.
const COUNTS: &[&str] = &["rowCount", "bytes", "size", "fileCount"];
const COLUMN_COUNTS: &[&str] = &["nullCount", "distinctCount", "count"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub r#type: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InputField {
    pub namespace: String,
    pub name: String,
    pub field: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dataset {
    pub namespace: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Output field → the input fields it is computed from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub column_lineage: BTreeMap<String, Vec<InputField>>,
    /// `rowCount`, `bytes`, …, and `<column>.nullCount` / `.distinctCount` / `.count`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u64>,
}

impl Dataset {
    pub fn key(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }
}

/// One event of a run, as recorded: its type, time and producer, never its facets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EventRef {
    pub event_type: String,
    pub event_time: String,
    pub producer: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub job_namespace: String,
    pub job_name: String,
    pub run_id: String,
    pub events: Vec<EventRef>,
    pub inputs: Vec<Dataset>,
    pub outputs: Vec<Dataset>,
    /// Facets dropped on the way in, by path (`job.sql`, `inputs.<dataset>.dataQualityMetrics.max`, …).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub dropped: BTreeSet<String>,
}

/// One parsed, sanitized event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub job_namespace: String,
    pub job_name: String,
    pub run_id: String,
    pub event: EventRef,
    pub inputs: Vec<Dataset>,
    pub outputs: Vec<Dataset>,
    pub dropped: BTreeSet<String>,
}

fn text(v: &Value, path: &[&str]) -> Option<String> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str()
        .map(|s| s.chars().take(MAX_TEXT).collect::<String>())
        .filter(|s| !s.trim().is_empty())
}

fn need(v: &Value, path: &[&str]) -> Result<String, String> {
    text(v, path).ok_or_else(|| format!("an OpenLineage run event needs `{}`", path.join(".")))
}

fn counts_of(
    facet: &Value,
    keep: &[&str],
    prefix: &str,
    out: &mut BTreeMap<String, u64>,
    dropped: &mut BTreeSet<String>,
    at: &str,
) {
    let Some(m) = facet.as_object() else {
        return;
    };
    for (k, v) in m {
        if k.starts_with('_') {
            continue; // `_producer`, `_schemaURL`
        }
        match v.as_u64() {
            Some(n) if keep.contains(&k.as_str()) => {
                out.insert(format!("{prefix}{k}"), n);
            }
            _ => {
                dropped.insert(format!("{at}.{k}"));
            }
        }
    }
}

/// The `schema` facet: field names and types only.
fn schema_fields(f: &Value, d: &mut Dataset) {
    for field in f
        .get("fields")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_FIELDS)
    {
        if let Some(n) = text(field, &["name"]) {
            d.fields.push(Field {
                name: n,
                r#type: text(field, &["type"]).unwrap_or_default(),
            });
        }
    }
}

fn input_fields(spec: &Value) -> Vec<InputField> {
    spec.get("inputFields")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some(InputField {
                namespace: text(i, &["namespace"])?,
                name: text(i, &["name"])?,
                field: text(i, &["field"])?,
            })
        })
        .collect()
}

/// The `columnLineage` facet: which input fields each output field comes from; transformation text is dropped.
fn column_lineage(f: &Value, d: &mut Dataset, at: &str, dropped: &mut BTreeSet<String>) {
    for (out, spec) in f
        .get("fields")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .take(MAX_FIELDS)
    {
        if spec.get("transformationDescription").is_some() || spec.get("transformations").is_some()
        {
            dropped.insert(format!("{at}.columnLineage.{out}.transformations"));
        }
        let inputs = input_fields(spec);
        if !inputs.is_empty() {
            d.column_lineage
                .insert(out.chars().take(MAX_TEXT).collect(), inputs);
        }
    }
}

/// The `dataQualityMetrics` facet: row and byte counts, and per column the null, distinct and total counts.
fn quality_counts(f: &Value, d: &mut Dataset, here: &str, dropped: &mut BTreeSet<String>) {
    let top: serde_json::Map<String, Value> = f
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| k.as_str() != "columnMetrics")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    counts_of(
        &Value::Object(top),
        COUNTS,
        "",
        &mut d.counts,
        dropped,
        here,
    );
    for (col, m) in f
        .get("columnMetrics")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        counts_of(
            m,
            COLUMN_COUNTS,
            &format!("{col}."),
            &mut d.counts,
            dropped,
            &format!("{here}.{col}"),
        );
    }
}

fn dataset(v: &Value, side: &str, dropped: &mut BTreeSet<String>) -> Result<Dataset, String> {
    let mut d = Dataset {
        namespace: need(v, &["namespace"])?,
        name: need(v, &["name"])?,
        ..Dataset::default()
    };
    let at = format!("{side}.{}", d.key());
    for group in ["facets", "inputFacets", "outputFacets"] {
        let Some(facets) = v.get(group).and_then(Value::as_object) else {
            continue;
        };
        for (name, f) in facets {
            match name.as_str() {
                "schema" => schema_fields(f, &mut d),
                "columnLineage" => column_lineage(f, &mut d, &at, dropped),
                "dataQualityMetrics" => {
                    quality_counts(
                        f,
                        &mut d,
                        &format!("{at}.{group}.dataQualityMetrics"),
                        dropped,
                    );
                }
                "outputStatistics" => {
                    let here = format!("{at}.{group}.outputStatistics");
                    counts_of(f, COUNTS, "", &mut d.counts, dropped, &here);
                }
                other => {
                    dropped.insert(format!("{at}.{group}.{other}"));
                }
            }
        }
    }
    d.fields.sort();
    d.fields.dedup();
    Ok(d)
}

/// Reads one OpenLineage `RunEvent` (spec 2.x; `eventType` optional, as 2.0 allows) and keeps only names and counts.
pub fn parse(v: &Value) -> Result<Event, String> {
    if !v.is_object() {
        return Err("an OpenLineage event is a JSON object".into());
    }
    if v.get("run").is_none() {
        return Err("only run events are read (a dataset or job event has no `run`)".into());
    }
    let mut dropped = BTreeSet::new();
    for (group, path) in [("run", "run"), ("job", "job")] {
        for name in v
            .get(path)
            .and_then(|x| x.get("facets"))
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, _)| k)
        {
            dropped.insert(format!("{group}.{name}"));
        }
    }
    let side = |key: &str, dropped: &mut BTreeSet<String>| -> Result<Vec<Dataset>, String> {
        let list = v
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if list.len() > MAX_DATASETS {
            return Err(format!("at most {MAX_DATASETS} {key} per event"));
        }
        list.iter().map(|d| dataset(d, key, dropped)).collect()
    };
    let inputs = side("inputs", &mut dropped)?;
    let outputs = side("outputs", &mut dropped)?;
    Ok(Event {
        job_namespace: need(v, &["job", "namespace"])?,
        job_name: need(v, &["job", "name"])?,
        run_id: need(v, &["run", "runId"])?,
        event: EventRef {
            event_type: text(v, &["eventType"])
                .unwrap_or_else(|| "OTHER".into())
                .to_uppercase(),
            event_time: need(v, &["eventTime"])?,
            producer: need(v, &["producer"])?,
        },
        inputs,
        outputs,
        dropped,
    })
}

fn merge_sets(into: &mut Vec<Dataset>, more: Vec<Dataset>) {
    for d in more {
        match into.iter_mut().find(|x| x.key() == d.key()) {
            Some(x) => {
                x.fields.extend(d.fields);
                x.fields.sort();
                x.fields.dedup();
                x.column_lineage.extend(d.column_lineage);
                x.counts.extend(d.counts);
            }
            None => into.push(d),
        }
    }
    into.sort_by_key(Dataset::key);
}

impl Run {
    /// UUID v5 of the job and the run: every event of one run lands on one record.
    pub fn id(job_namespace: &str, job_name: &str, run_id: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/openlineage/run/{job_namespace}/{job_name}/{run_id}")
                .as_bytes(),
        ))
    }

    /// The run with one more event: datasets merged, the event added once (a repeated post changes nothing).
    pub fn with(mut self, e: Event) -> Run {
        if self.run_id.is_empty() {
            self.job_namespace = e.job_namespace;
            self.job_name = e.job_name;
            self.run_id = e.run_id;
        }
        if !self.events.contains(&e.event) {
            self.events.push(e.event);
            self.events.sort_by(|a, b| {
                a.event_time
                    .cmp(&b.event_time)
                    .then(a.event_type.cmp(&b.event_type))
            });
        }
        merge_sets(&mut self.inputs, e.inputs);
        merge_sets(&mut self.outputs, e.outputs);
        self.dropped.extend(e.dropped);
        self
    }

    /// The newest event's type: `START`, `RUNNING`, `COMPLETE`, `FAIL`, `ABORT` or `OTHER`.
    pub fn state(&self) -> &str {
        self.events
            .last()
            .map_or("OTHER", |e| e.event_type.as_str())
    }

    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(
            format!("{}.{} {}", self.job_namespace, self.job_name, self.run_id),
            ObjectKind::Custom(RUN_KIND.into()),
        );
        o.id = Self::id(&self.job_namespace, &self.job_name, &self.run_id);
        if let Ok(Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Run> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == RUN_KIND) {
            return None;
        }
        serde_json::from_value(Value::Object(o.properties.clone().into_iter().collect())).ok()
    }
}

/// The newest version of every run.
pub fn latest(objects: &[KirObject]) -> Vec<Run> {
    let mut by: std::collections::HashMap<KirId, &KirObject> = std::collections::HashMap::new();
    for o in objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == RUN_KIND))
    {
        if by
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            by.insert(o.id, o);
        }
    }
    let mut runs: Vec<Run> = by.values().filter_map(|o| Run::from_object(o)).collect();
    runs.sort_by(|a, b| {
        (&a.job_namespace, &a.job_name, &a.run_id).cmp(&(&b.job_namespace, &b.job_name, &b.run_id))
    });
    runs
}

const LAKEHOUSE: &[&str] = &[
    "iceberg", "trino", "spark", "hive", "duckdb", "s3", "s3a", "gs", "abfss", "file",
];
const DATABASES: &[&str] = &[
    "postgres",
    "postgresql",
    "mysql",
    "mariadb",
    "oracle",
    "sqlserver",
    "mssql",
    "redshift",
    "snowflake",
    "clickhouse",
];

/// The catalog asset a dataset names, when exactly one does (RFC 0315 §3.1 names, OpenLineage's naming spec).
/// - a lakehouse namespace (`iceberg://…`, `trino://…`, …) with `[catalog.]schema.table`: the bronze table
///   `lakehouse/bronze/<schema>.<table>`, or the silver or gold model `<table>`;
/// - a database namespace (`postgres://…`, `mysql://…`, …) with `[database.]schema.table`: the live table whose
///   qualified name ends in `/<schema>.<table>`; with no live table, the script table `script/<dialect>/<table>`
///   in a dialect of that engine.
///
/// Names compare without case. Anything else, or two candidates, is no match.
pub fn match_dataset<'a>(idx: &'a Index, namespace: &str, name: &str) -> Option<&'a Asset> {
    let scheme = namespace
        .split("://")
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let parts: Vec<String> = name.split('.').map(str::to_lowercase).collect();
    let (schema, table) = match parts.as_slice() {
        [t] => (None, t.clone()),
        [.., s, t] => (Some(s.clone()), t.clone()),
        [] => return None,
    };
    let is_table = |a: &&Asset| {
        matches!(
            a.asset_type,
            AssetType::Table | AssetType::View | AssetType::Mart
        )
    };
    let candidates: Vec<&Asset> = if LAKEHOUSE.contains(&scheme.as_str()) {
        idx.assets
            .iter()
            .filter(is_table)
            .filter(|a| {
                let qn = a.qualified_name.to_lowercase();
                schema
                    .as_ref()
                    .is_some_and(|s| qn == format!("lakehouse/bronze/{s}.{table}"))
                    || qn == format!("lakehouse/silver/{table}")
                    || qn == format!("lakehouse/gold/{table}")
            })
            .collect()
    } else if DATABASES.contains(&scheme.as_str()) {
        let s = schema?;
        let suffix = format!("/{s}.{table}");
        let live: Vec<&Asset> = idx
            .assets
            .iter()
            .filter(is_table)
            .filter(|a| {
                a.layer == Layer::Source && a.qualified_name.to_lowercase().ends_with(&suffix)
            })
            .collect();
        if live.is_empty() {
            // No live catalog read: the table as the project's DDL scripts declare it, in a dialect of that engine.
            let script = format!("/{table}");
            idx.assets
                .iter()
                .filter(is_table)
                .filter(|a| a.layer == Layer::Script && dialect_fits(&scheme, &a.qualified_name))
                .filter(|a| a.qualified_name.to_lowercase().ends_with(&script))
                .collect()
        } else {
            live
        }
    } else {
        vec![]
    };
    match candidates.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Whether a script asset `script/<dialect>/<table>` is in a dialect of the engine a namespace names.
fn dialect_fits(scheme: &str, qualified_name: &str) -> bool {
    let dialect = qualified_name.split('/').nth(1).unwrap_or_default();
    match scheme {
        "postgres" | "postgresql" | "redshift" => dialect == "postgres",
        "mysql" | "mariadb" => dialect == "mysql",
        "oracle" => dialect == "oracle",
        "sqlserver" | "mssql" => matches!(dialect, "mssql" | "tsql"),
        "snowflake" => dialect == "snowflake",
        "clickhouse" => dialect == "clickhouse",
        _ => false,
    }
}

/// The qualified name an external dataset is given: `openlineage/<namespace>/<name>`.
pub fn external_name(d: &Dataset) -> String {
    format!("openlineage/{}/{}", d.namespace, d.name)
}

/// What the runs add to the catalog: external assets for datasets no asset stands for, and the imported edges
/// (table and column) between assets, each naming the run that reported it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub externals: Vec<Asset>,
    /// (upstream qualified name, downstream qualified name) → runs (`<job> <run id>`).
    pub tables: BTreeMap<(String, String), BTreeSet<String>>,
    /// (upstream column node, downstream column node) → runs.
    pub columns: BTreeMap<(String, String), BTreeSet<String>>,
    /// Dataset key → the asset it matched, for the runs page.
    pub matched: BTreeMap<String, String>,
}

/// External datasets become assets of their own (type table, layer external), keyed to the run object that first
/// reported them; matched datasets point at their asset.
pub fn import(idx: &Index, runs: &[Run]) -> Imported {
    let mut out = Imported::default();
    let mut externals: BTreeMap<String, Asset> = BTreeMap::new();
    let mut resolve = |d: &Dataset, run: &Run, out: &mut Imported| -> String {
        if let Some(a) = match_dataset(idx, &d.namespace, &d.name) {
            out.matched.insert(d.key(), a.qualified_name.clone());
            return a.qualified_name.clone();
        }
        let qn = external_name(d);
        externals.entry(qn.clone()).or_insert_with(|| Asset {
            id: crate::assets::asset_id(AssetType::Table, &qn),
            asset_type: AssetType::Table,
            qualified_name: qn.clone(),
            name: d.name.clone(),
            system: d.namespace.clone(),
            layer: Layer::External,
            object: Run::id(&run.job_namespace, &run.job_name, &run.run_id),
            kind: RUN_KIND.into(),
            also: vec![],
        });
        out.matched.insert(d.key(), qn.clone());
        qn
    };
    for run in runs {
        let label = format!("{}.{} {}", run.job_namespace, run.job_name, run.run_id);
        let ins: Vec<(String, &Dataset)> = run
            .inputs
            .iter()
            .map(|d| (resolve(d, run, &mut out), d))
            .collect();
        for o in &run.outputs {
            let to = resolve(o, run, &mut out);
            for (from, _) in &ins {
                if from != &to {
                    out.tables
                        .entry((from.clone(), to.clone()))
                        .or_default()
                        .insert(label.clone());
                }
            }
            for (field, inputs) in &o.column_lineage {
                for i in inputs {
                    let src = Dataset {
                        namespace: i.namespace.clone(),
                        name: i.name.clone(),
                        ..Dataset::default()
                    };
                    let from = resolve(&src, run, &mut out);
                    out.columns
                        .entry((format!("{from}.{}", i.field), format!("{to}.{field}")))
                        .or_default()
                        .insert(label.clone());
                }
            }
        }
    }
    out.externals = externals.into_values().collect();
    out
}
