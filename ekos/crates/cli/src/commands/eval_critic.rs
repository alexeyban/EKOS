//! `ekos eval critic …` (RFC 0274) — BIRD-CRITIC: fix the SQL a user reports as broken.
//!
//! `prepare` checks (and downloads) the pinned files, unpacks the dumps for the evaluation server
//! and, with `--server`, makes the sandbox copies; `run` asks the cell's model for each task's fix
//! and writes BIRD's prediction format; `report` joins BIRD's evaluator output with the run's
//! trace. Scoring itself is BIRD's evaluator, run by the suite's `score.sh` — never this file.

use super::eval::{agent_label, check_not_mock};
use super::recover::resolved_key_env;
use anyhow::{Context, Result, bail};
use ekos_compiler_core::EkosConfig;
use ekos_compiler_core::config::LlmConfig;
use ekos_evals::bench::critic::{
    self, CriticConfig, CriticReport, CriticStrategy, CriticSuite, CriticTask, Sandbox, TaskOutcome,
};
use ekos_evals::bench::critic_pg::PgSandbox;
use ekos_evals::bench::report::Price;
use ekos_evals::bench::suite;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

pub const DEFAULT_SUITE: &str = "bird-critic-flash";

struct Dirs {
    suite: PathBuf,
    data: PathBuf,
}

fn open_suite(cwd: &Path, bench_dir: Option<&Path>, name: &str) -> Result<(CriticSuite, Dirs)> {
    let root = bench_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cwd.join("evals").join("bench"));
    let dir = root.join(name);
    let suite = CriticSuite::load(&dir.join("suite.toml"))?;
    Ok((
        suite,
        Dirs {
            data: dir.join("data"),
            suite: dir,
        },
    ))
}

pub struct PrepareOpts<'a> {
    pub suite: &'a str,
    pub bench_dir: Option<&'a Path>,
    pub offline: bool,
    /// Also make the sandbox copies on the evaluation server (its URL from the suite's variable).
    pub server: bool,
}

pub async fn prepare(cwd: &Path, opts: PrepareOpts<'_>) -> Result<()> {
    let (s, dirs) = open_suite(cwd, opts.bench_dir, opts.suite)?;
    for src in [&s.tasks, &s.schemas, &s.dumps] {
        let path = dirs.data.join(&src.file);
        if !path.exists()
            && !opts.offline
            && let Some(url) = &src.url
        {
            super::eval_bench::download(url, &path).await?;
        }
        suite::verify(src, &path)?;
        eprintln!("✓ {}", src.file);
    }
    let tasks = critic::load_tasks(&dirs.data.join(&s.tasks.file))?;
    let dumps_dir = dirs.data.join("dumps");
    let prefix = s.dumps.prefix.clone().unwrap_or_default();
    if !dumps_dir.join(prefix.trim_end_matches('/')).is_dir() {
        let n = unzip(&dirs.data.join(&s.dumps.file), &dumps_dir)?;
        eprintln!("Unpacked {n} dump files into {}", dumps_dir.display());
    }
    let dbs: BTreeSet<String> = tasks.iter().map(|t| t.db_id.clone()).collect();
    eprintln!(
        "{}: {} tasks on {} databases.",
        s.name,
        tasks.len(),
        dbs.len()
    );
    if opts.server {
        let url = std::env::var(&s.sandbox.url_env).with_context(|| {
            format!("--server needs the server's URL in ${}", s.sandbox.url_env)
        })?;
        let made = PgSandbox::new(&url)?.create_copies(&dbs.into_iter().collect::<Vec<_>>())?;
        eprintln!(
            "Sandbox copies: {} created{}.",
            made.len(),
            if made.is_empty() {
                " (all present)"
            } else {
                ""
            }
        );
    } else {
        eprintln!(
            "Start the evaluation server (docker compose -f {}/docker-compose.yml up -d --build), \
             then run prepare again with --server and ${} set.",
            dirs.suite.display(),
            s.sandbox.url_env
        );
    }
    Ok(())
}

/// Unpacks a zip into `dest`, skipping macOS metadata; every path is checked to stay inside.
fn unzip(archive: &Path, dest: &Path) -> Result<usize> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)
        .with_context(|| format!("{} is not a zip", archive.display()))?;
    let mut n = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            bail!(
                "{}: entry {:?} leaves the directory",
                archive.display(),
                entry.name()
            );
        };
        if rel.components().any(|c| c.as_os_str() == "__MACOSX") {
            continue;
        }
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut f)?;
        n += 1;
    }
    Ok(n)
}

pub struct RunOpts<'a> {
    pub suite: &'a str,
    pub cell: &'a str,
    pub bench_dir: Option<&'a Path>,
    pub limit: Option<usize>,
    /// Only these instance ids (empty: all).
    pub ids: &'a [String],
    /// A run directory to continue: tasks already in its trace are not asked again.
    pub resume: Option<PathBuf>,
    pub model: Option<&'a str>,
    pub allow_metered: bool,
}

fn resolve_cell(dirs: &Dirs, cell: &str) -> PathBuf {
    let direct = PathBuf::from(cell);
    if direct.is_file() {
        return direct;
    }
    dirs.suite
        .join("configs")
        .join(format!("{}.toml", cell.trim_end_matches(".toml")))
}

/// The cell's price for its model, as `eval bench` computes it.
fn price_of(provider: &str, model: &str, llm: &LlmConfig) -> Option<Price> {
    if provider == "ollama" {
        return Some(Price::from((0.0, 0.0)));
    }
    ekos_recovery::pricing::price(model, &llm.prices).map(|p| Price {
        input: p.input,
        output: p.output,
        cache_read: p.cache_read.unwrap_or(p.input),
        cache_write: p.cache_write.unwrap_or(p.input),
    })
}

/// The header line of a run's trace: which cell and suite it belongs to.
#[derive(serde::Serialize, serde::Deserialize)]
struct TraceHeader {
    trace_version: u32,
    suite: String,
    cell: String,
    cell_hash: String,
    model: String,
    /// $ per million tokens: input, output, cache read, cache write (unknown: none).
    #[serde(default)]
    price: Option<[f64; 4]>,
}

pub async fn run(base: &EkosConfig, cwd: &Path, opts: RunOpts<'_>) -> Result<()> {
    let (s, dirs) = open_suite(cwd, opts.bench_dir, opts.suite)?;
    let mut cfg = CriticConfig::load(&resolve_cell(&dirs, opts.cell))?;
    if let Some(m) = opts.model {
        cfg.llm["model"] = serde_json::Value::String(m.to_string());
    }
    let llm_config: LlmConfig = serde_json::from_value(cfg.llm.clone())
        .context("the cell's [llm] table is not a valid ekos.toml [llm] section")?;
    let provider = llm_config
        .provider
        .clone()
        .unwrap_or_else(|| "anthropic".to_string());
    if provider != "ollama" && !opts.allow_metered {
        bail!(
            "cell {} routes to {provider:?}, a metered provider — pass --allow-metered to spend on \
             it (a local Ollama model needs no flag)",
            cfg.name
        );
    }
    suite::verify(&s.tasks, &dirs.data.join(&s.tasks.file))?;
    suite::verify(&s.schemas, &dirs.data.join(&s.schemas.file))?;
    let mut tasks = critic::load_tasks(&dirs.data.join(&s.tasks.file))?;
    let schemas = critic::parse_schemas(
        &tokio::fs::read_to_string(dirs.data.join(&s.schemas.file)).await?,
        &cfg.schema_field,
    )?;
    if !opts.ids.is_empty() {
        let want: BTreeSet<&str> = opts.ids.iter().map(String::as_str).collect();
        tasks.retain(|t| want.contains(t.id().as_str()));
        if tasks.len() != want.len() {
            bail!(
                "only {} of the {} ids asked for are tasks of {}",
                tasks.len(),
                want.len(),
                s.name
            );
        }
    }
    if let Some(n) = opts.limit {
        tasks.truncate(n);
    }
    if let Some(t) = tasks.iter().find(|t| !schemas.contains_key(&t.id())) {
        bail!("task {} has no schema in {}", t.id(), s.schemas.file);
    }

    let mut run_config = base.clone();
    run_config.llm = llm_config;
    let llm_dir = dirs.data.join("llm").join("artifacts");
    tokio::fs::create_dir_all(&llm_dir).await?;
    if let Some(cap) = &s.spend {
        // Every run of the suite logs to the same usage file (beside the artifact directory).
        let spent: f64 =
            ekos_recovery::usage::read_usage(&dirs.data.join("llm").join("llm-usage.jsonl"))?
                .iter()
                .filter_map(|u| u.cost_usd)
                .sum::<f64>()
                .max(0.0);
        let left = cap.cap_usd - spent;
        if left <= 0.0 {
            bail!(
                "the suite's spend cap of ${:.2} is used (${spent:.3} spent): raising it is the \
                 person's decision",
                cap.cap_usd
            );
        }
        let budget = run_config.llm.budget_usd.map_or(left, |b| b.min(left));
        run_config.llm.budget_usd = Some(budget);
        eprintln!(
            "Suite spend so far ${spent:.3} of ${:.2}; this run may spend up to ${budget:.3}.",
            cap.cap_usd
        );
    }
    let llm =
        super::recover::build_llm_provider_for(&run_config, ekos_recovery::Task::NlSql, &llm_dir);
    check_not_mock(
        llm.as_ref(),
        &agent_label(&run_config),
        resolved_key_env(&run_config),
    )?;
    let model = run_config
        .llm
        .model
        .clone()
        .unwrap_or_else(|| llm.model_name().to_string());
    let price = price_of(&provider, &model, &run_config.llm);

    let sandbox = match cfg.strategy {
        CriticStrategy::Baseline => None,
        CriticStrategy::Agent => {
            let url = std::env::var(&s.sandbox.url_env).with_context(|| {
                format!(
                    "cell {} tests fixes in the sandbox: set ${} to the evaluation server's URL",
                    cfg.name, s.sandbox.url_env
                )
            })?;
            Some(PgSandbox::new(&url)?)
        }
    };

    let run_dir = match &opts.resume {
        Some(d) => d.clone(),
        None => dirs.data.join("runs").join(format!(
            "{}-{}",
            cfg.name.to_lowercase(),
            chrono::Utc::now().format("%Y%m%dT%H%M%S")
        )),
    };
    tokio::fs::create_dir_all(&run_dir).await?;
    let trace_path = run_dir.join("trace.jsonl");
    let done = read_trace(&trace_path, &cfg)?;
    let mut trace = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&trace_path)
        .await?;
    if done.is_empty() {
        let header = serde_json::to_string(&TraceHeader {
            trace_version: 1,
            suite: s.name.clone(),
            cell: cfg.name.clone(),
            cell_hash: cfg.hash(),
            model: model.clone(),
            price: price.map(|p| [p.input, p.output, p.cache_read, p.cache_write]),
        })?;
        trace.write_all(format!("{header}\n").as_bytes()).await?;
    } else {
        eprintln!(
            "Resuming {}: {} tasks already done.",
            run_dir.display(),
            done.len()
        );
    }
    let done_ids: BTreeSet<String> = done
        .iter()
        .map(|o| critic::id_text(&o.instance_id))
        .collect();
    let todo: Vec<&CriticTask> = tasks
        .iter()
        .filter(|t| !done_ids.contains(&t.id()))
        .collect();
    eprintln!(
        "Running cell {} on {} ({} tasks, model {model}) → {}",
        cfg.name,
        s.name,
        todo.len(),
        run_dir.display()
    );
    let mut spent = done
        .iter()
        .map(|o| price.as_ref().map_or(0.0, |p| o.cost(p)))
        .sum::<f64>();
    let total = todo.len();
    let mut stopped = None;
    for (i, t) in todo.into_iter().enumerate() {
        let schema = &schemas[&t.id()];
        let o = critic::solve(
            llm.as_ref(),
            t,
            schema,
            sandbox.as_ref().map(|s| s as &dyn Sandbox),
            &cfg,
        )
        .await;
        spent += price.as_ref().map_or(0.0, |p| o.cost(p));
        eprintln!(
            "  [{}/{total}] {:>4} {:<26} {:<16} {} stmt, {} turns{}{} ${spent:.3}",
            i + 1,
            t.id(),
            t.db_id,
            t.category,
            o.pred_sqls.len(),
            o.turns,
            if o.final_failed {
                ", still failing"
            } else {
                ""
            },
            o.error
                .as_deref()
                .map(|e| format!(", ERROR {e}"))
                .unwrap_or_default(),
        );
        let line = serde_json::to_string(&o)?;
        trace.write_all(format!("{line}\n").as_bytes()).await?;
        trace.flush().await?;
        if let Some(e) = &o.error
            && e.contains("budget")
        {
            stopped = Some(e.clone());
            break;
        }
    }
    let outcomes = read_trace(&trace_path, &cfg)?;
    let preds = write_predictions(&run_dir, &tasks, &outcomes)?;
    eprintln!(
        "Predictions ({} tasks): {}",
        outcomes.len(),
        preds.display()
    );
    if let Some(e) = stopped {
        eprintln!(
            "Stopped: {e}. Continue later with --resume {}",
            run_dir.display()
        );
    }
    eprintln!(
        "Score with BIRD's evaluator: {}/score.sh {} <gold.jsonl>",
        dirs.suite.display(),
        run_dir.display()
    );
    Ok(())
}

/// The outcomes in a trace; refuses a trace of another cell.
fn read_trace(path: &Path, cfg: &CriticConfig) -> Result<Vec<TaskOutcome>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(Vec::new());
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head) = lines.next() else {
        return Ok(Vec::new());
    };
    let h: TraceHeader = serde_json::from_str(head).context("the trace has no header line")?;
    if h.cell_hash != cfg.hash() {
        bail!(
            "{} belongs to cell {} ({}), not this cell ({}): a resumed run must use the same cell",
            path.display(),
            h.cell,
            h.cell_hash,
            cfg.hash()
        );
    }
    let mut by_id = BTreeMap::new();
    for l in lines {
        let o: TaskOutcome = serde_json::from_str(l)?;
        // A task retried after a model error: the later line wins.
        by_id.insert(critic::id_text(&o.instance_id), o);
    }
    // Errored tasks (no answer from the model) are asked again on resume.
    Ok(by_id.into_values().filter(|o| o.error.is_none()).collect())
}

/// `predictions.jsonl`: BIRD's evaluator input minus the gold — the public task fields plus
/// `pred_sqls`, in task-file order.
fn write_predictions(
    dir: &Path,
    tasks: &[CriticTask],
    outcomes: &[TaskOutcome],
) -> Result<PathBuf> {
    let by_id: BTreeMap<String, &TaskOutcome> = outcomes
        .iter()
        .map(|o| (critic::id_text(&o.instance_id), o))
        .collect();
    let path = dir.join("predictions.jsonl");
    let mut f = std::fs::File::create(&path)?;
    for t in tasks {
        let Some(o) = by_id.get(&t.id()) else {
            continue;
        };
        let mut v = serde_json::to_value(t)?;
        v["pred_sqls"] = serde_json::to_value(&o.pred_sqls)?;
        writeln!(f, "{}", serde_json::to_string(&v)?)?;
    }
    Ok(path)
}

pub struct ReportOpts<'a> {
    pub run: &'a Path,
    /// BIRD's `*_output_with_status.jsonl`; default: the one `score.sh` writes in the run.
    pub status: Option<&'a Path>,
    pub against: Option<&'a Path>,
    pub json: bool,
}

fn load_run(dir: &Path, status: Option<&Path>) -> Result<CriticReport> {
    let trace = dir.join("trace.jsonl");
    let text = std::fs::read_to_string(&trace)
        .with_context(|| format!("{} has no trace.jsonl", dir.display()))?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let h: TraceHeader = serde_json::from_str(lines.next().unwrap_or("{}"))
        .context("the trace has no header line")?;
    let mut by_id = BTreeMap::new();
    for l in lines {
        let o: TaskOutcome = serde_json::from_str(l)?;
        by_id.insert(critic::id_text(&o.instance_id), o);
    }
    let outcomes: Vec<TaskOutcome> = by_id.into_values().collect();
    let status_path = status
        .map(Path::to_path_buf)
        .unwrap_or_else(|| dir.join("eval").join("scored_output_with_status.jsonl"));
    let statuses =
        critic::parse_statuses(&std::fs::read_to_string(&status_path).with_context(|| {
            format!(
                "no evaluator output at {} — run score.sh first",
                status_path.display()
            )
        })?)?;
    let price = h
        .price
        .map(|[input, output, cache_read, cache_write]| Price {
            input,
            output,
            cache_read,
            cache_write,
        });
    let mut r = CriticReport::assemble(&h.cell, &outcomes, &statuses, price.as_ref());
    if r.model.is_empty() {
        r.model = h.model;
    }
    Ok(r)
}

pub fn report(opts: ReportOpts<'_>) -> Result<()> {
    let r = load_run(opts.run, opts.status)?;
    std::fs::write(
        opts.run.join("report.json"),
        serde_json::to_string_pretty(&r)?,
    )?;
    let cmp = match opts.against {
        Some(other) => {
            let o = load_run(other, None)?;
            let ids: BTreeSet<String> = r
                .passed_ids
                .union(&o.passed_ids)
                .cloned()
                .collect::<BTreeSet<_>>();
            Some((o.cell.clone(), o.overall, r.compare(&o, &ids)))
        }
        None => None,
    };
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&r)?);
        return Ok(());
    }
    print!("{}", r.render());
    if let Some((cell, rate, (b, c, p))) = cmp {
        println!(
            "\nAgainst {cell} ({:.1}%): {b} tasks only this run passed, {c} only {cell} passed, \
             McNemar p = {p:.3}",
            rate.pct()
        );
    }
    println!("Report: {}", opts.run.join("report.json").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_evals::bench::critic::{CriticConfig, TaskOutcome};
    use ekos_sqlgen::agent::CallStat;

    const TASKS: &str = "{\"instance_id\": 0, \"db_id\": \"financial\", \"query\": \"q0\", \"issue_sql\": [\"SELECT 1\"], \"category\": \"Query\", \"efficiency\": false}\n{\"instance_id\": 1, \"db_id\": \"card_games\", \"query\": \"q1\", \"issue_sql\": [\"SELECT 2\"], \"category\": \"Management\", \"efficiency\": false}\n";
    const SCHEMAS: &str = "{\"instance_id\": 0, \"preprocess_schema\": \"S0\"}\n{\"instance_id\": 1, \"preprocess_schema\": \"S1\"}\n";

    fn zip_bytes() -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            z.add_directory("postgre_table_dumps/financial_template/", o)
                .unwrap();
            z.start_file("postgre_table_dumps/financial_template/loan.sql", o)
                .unwrap();
            z.write_all(b"-- dump").unwrap();
            z.start_file("__MACOSX/._loan.sql", o).unwrap();
            z.write_all(b"junk").unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    /// A suite directory with the three files and their checksums.
    fn suite_dir() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("t");
        let data = dir.join("data");
        std::fs::create_dir_all(dir.join("configs")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("tasks.jsonl"), TASKS).unwrap();
        std::fs::write(data.join("schemas.jsonl"), SCHEMAS).unwrap();
        std::fs::write(data.join("dumps.zip"), zip_bytes()).unwrap();
        let sha = |f: &str| suite::sha256_file(&data.join(f)).unwrap();
        std::fs::write(
            dir.join("suite.toml"),
            format!(
                "name = \"t\"\nversion = \"test\"\n[tasks]\nfile = \"tasks.jsonl\"\nsha256 = \"{}\"\n\
                 [schemas]\nfile = \"schemas.jsonl\"\nsha256 = \"{}\"\n[dumps]\nfile = \"dumps.zip\"\n\
                 sha256 = \"{}\"\nprefix = \"postgre_table_dumps/\"\n[sandbox]\nurl-env = \"EKOS_TEST_NO_SUCH_VAR\"\n\
                 [spend]\ncap-usd = 1.0\n",
                sha("tasks.jsonl"),
                sha("schemas.jsonl"),
                sha("dumps.zip")
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("configs").join("c.toml"),
            "name = \"c\"\nstrategy = \"baseline\"\n[llm]\nprovider = \"anthropic\"\nmodel = \"claude-haiku-5-5\"\n",
        )
        .unwrap();
        root
    }

    fn outcome(id: i64, cat: &str) -> TaskOutcome {
        TaskOutcome {
            instance_id: serde_json::json!(id),
            db_id: "financial".into(),
            category: cat.into(),
            pred_sqls: vec![format!("SELECT {id}")],
            turns: 1,
            calls: vec![CallStat {
                model: "claude-haiku-5-5".into(),
                input_tokens: 1000,
                output_tokens: 100,
                ..Default::default()
            }],
            ..TaskOutcome::default()
        }
    }

    fn cfg() -> CriticConfig {
        serde_json::from_value(serde_json::json!({ "name": "c" })).unwrap()
    }

    #[tokio::test]
    async fn prepare_checks_the_files_and_unpacks_the_dumps_without_macos_metadata() {
        let root = suite_dir();
        prepare(
            Path::new("/unused"),
            PrepareOpts {
                suite: "t",
                bench_dir: Some(root.path()),
                offline: true,
                server: false,
            },
        )
        .await
        .unwrap();
        let dumps = root.path().join("t/data/dumps");
        assert!(
            dumps
                .join("postgre_table_dumps/financial_template/loan.sql")
                .is_file()
        );
        assert!(!dumps.join("__MACOSX").exists());
        // A second prepare finds them unpacked; --server needs the URL variable.
        let err = prepare(
            Path::new("/unused"),
            PrepareOpts {
                suite: "t",
                bench_dir: Some(root.path()),
                offline: true,
                server: true,
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("EKOS_TEST_NO_SUCH_VAR"), "{err}");
        // A changed file fails its checksum.
        std::fs::write(root.path().join("t/data/tasks.jsonl"), "{}").unwrap();
        let err = prepare(
            Path::new("/unused"),
            PrepareOpts {
                suite: "t",
                bench_dir: Some(root.path()),
                offline: true,
                server: false,
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("sha256"), "{err}");
    }

    #[tokio::test]
    async fn run_refuses_a_metered_route_without_the_flag_and_a_used_cap() {
        let root = suite_dir();
        let opts = |allow| RunOpts {
            suite: "t",
            cell: "c",
            bench_dir: Some(root.path()),
            limit: None,
            ids: &[],
            resume: None,
            model: None,
            allow_metered: allow,
        };
        let base = EkosConfig::default();
        let err = run(&base, Path::new("/unused"), opts(false))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("--allow-metered"), "{err}");
        let usage = root.path().join("t/data/llm");
        std::fs::create_dir_all(&usage).unwrap();
        std::fs::write(
            usage.join("llm-usage.jsonl"),
            "{\"at\":\"x\",\"task\":\"nl-sql\",\"provider\":\"anthropic\",\"model\":\"m\",\"prompt_version\":\"v\",\"ok\":true,\"input_tokens\":1,\"output_tokens\":1,\"cost_usd\":1.5,\"latency_ms\":1}\n",
        )
        .unwrap();
        let err = run(&base, Path::new("/unused"), opts(true))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("spend cap"), "{err}");
    }

    #[test]
    fn a_trace_resumes_the_same_cell_only_and_predictions_follow_task_order() {
        let dir = tempfile::tempdir().unwrap();
        let c = cfg();
        let header = TraceHeader {
            trace_version: 1,
            suite: "t".into(),
            cell: c.name.clone(),
            cell_hash: c.hash(),
            model: "claude-haiku-5-5".into(),
            price: Some([0.1, 0.5, 0.01, 0.125]),
        };
        let mut errored = outcome(1, "Management");
        errored.error = Some("llm budget: spent".into());
        let lines = [
            serde_json::to_string(&header).unwrap(),
            serde_json::to_string(&outcome(1, "Management")).unwrap(),
            serde_json::to_string(&outcome(0, "Query")).unwrap(),
            serde_json::to_string(&errored).unwrap(),
        ];
        let trace = dir.path().join("trace.jsonl");
        std::fs::write(&trace, lines.join("\n")).unwrap();
        // The later, errored line for task 1 wins, and an errored task is asked again.
        let done = read_trace(&trace, &c).unwrap();
        assert_eq!(done.len(), 1);
        let mut other = c.clone();
        other.max_turns = 99;
        assert!(read_trace(&trace, &other).is_err());
        assert!(
            read_trace(&dir.path().join("none.jsonl"), &c)
                .unwrap()
                .is_empty()
        );

        let tasks = critic::parse_tasks(TASKS).unwrap();
        let preds = write_predictions(
            dir.path(),
            &tasks,
            &[outcome(1, "Management"), outcome(0, "Query")],
        )
        .unwrap();
        let text = std::fs::read_to_string(preds).unwrap();
        let ids: Vec<i64> = text
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["instance_id"]
                    .as_i64()
                    .unwrap()
            })
            .collect();
        assert_eq!(ids, vec![0, 1]);
        assert!(text.contains("\"pred_sqls\":[\"SELECT 0\"]"));
        assert!(!text.contains("sol_sql"));
    }

    #[test]
    fn report_joins_the_evaluator_output_and_compares_two_runs() {
        let c = cfg();
        let write_run = |passed: &[i64]| {
            let dir = tempfile::tempdir().unwrap();
            let header = TraceHeader {
                trace_version: 1,
                suite: "t".into(),
                cell: c.name.clone(),
                cell_hash: c.hash(),
                model: "claude-haiku-5-5".into(),
                price: Some([0.1, 0.5, 0.01, 0.125]),
            };
            let mut lines = vec![serde_json::to_string(&header).unwrap()];
            let mut status = String::new();
            for (i, cat) in [(0, "Query"), (1, "Management"), (2, "Efficiency")] {
                lines.push(serde_json::to_string(&outcome(i, cat)).unwrap());
                let s = if passed.contains(&i) {
                    "success"
                } else {
                    "failed"
                };
                status.push_str(&format!("{{\"instance_id\": {i}, \"status\": \"{s}\"}}\n"));
            }
            std::fs::write(dir.path().join("trace.jsonl"), lines.join("\n")).unwrap();
            std::fs::create_dir_all(dir.path().join("eval")).unwrap();
            std::fs::write(
                dir.path().join("eval/scored_output_with_status.jsonl"),
                status,
            )
            .unwrap();
            dir
        };
        let a = write_run(&[0, 1]);
        let b = write_run(&[1]);
        let r = load_run(a.path(), None).unwrap();
        assert_eq!((r.overall.passed, r.overall.total), (2, 3));
        assert!(r.cost_usd.unwrap() > 0.0);
        report(ReportOpts {
            run: a.path(),
            status: None,
            against: Some(b.path()),
            json: false,
        })
        .unwrap();
        assert!(a.path().join("report.json").is_file());
        report(ReportOpts {
            run: b.path(),
            status: Some(&b.path().join("eval/scored_output_with_status.jsonl")),
            against: None,
            json: true,
        })
        .unwrap();
        let empty = tempfile::tempdir().unwrap();
        assert!(load_run(empty.path(), None).is_err());
    }

    #[test]
    fn a_cell_is_a_name_under_configs_or_a_path() {
        let root = suite_dir();
        let (_, dirs) = open_suite(Path::new("/unused"), Some(root.path()), "t").unwrap();
        assert!(resolve_cell(&dirs, "c").ends_with("configs/c.toml"));
        assert!(resolve_cell(&dirs, "c.toml").ends_with("configs/c.toml"));
        let direct = dirs.suite.join("configs/c.toml");
        assert_eq!(resolve_cell(&dirs, direct.to_str().unwrap()), direct);
        assert!(price_of("ollama", "x", &LlmConfig::default()).is_some());
    }
}
