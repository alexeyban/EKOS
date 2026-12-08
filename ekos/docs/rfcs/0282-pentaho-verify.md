# RFC 0282 — `lakehouse pentaho verify`: run Kettle in Docker and compare with the dbt models

**Status:** Accepted (2026-12-08)
**Umbrella:** RFC 0278 (slice S6, plan Phase 3.2, with the parts of 3.4–3.6 that S5 left to a runner).
**Builds on:** RFC 0281 (`etl-verify`: comparer, control, tolerances, mutation check, generator), RFC 0268
phase 3 (the Talend differential run: plan file, runner, `talend verify`), RFC 0279 (`pentaho_files` sources and
their landing spec), RFC 0280 (`SourceMap`, one lakehouse source per engine).
**Code:** `ekos-lakehouse` — `docker/verify/` (PDI image, compose), `scripts/pentaho-sandbox/` (runner),
`lakehouse-ext` (`pentaho verify`, `pentaho gen-inputs`, the verify harness shared with Talend), `etl-verify`
(fixed-width and XML writers, source-table CSVs, Kettle step metrics). No EKOS code.

## Problem

Pentaho translations have no proof by execution. `docs/pentaho-verify.md` asks the community to run PDI and
compare by hand; nobody has. Every Pentaho number so far (52 % of steps translated natively, TPC-DI 85 %) says
the SQL *exists* and Trino *plans* it, not that it returns Kettle's rows.

Kettle is the easier engine to run: `pan` and `kitchen` read `.ktr` / `.kjb` directly, no build step, on Linux.
What is missing:

1. **A sandbox.** A package's transformations are third-party code. Kettle can run shell scripts, JavaScript, Java,
   SQL scripts, HTTP calls and mail. They must not reach the host's network or files.
2. **Sources.** Most packages read databases (SICONV only databases, TPC-DI writes PostgreSQL), so the runner needs
   throwaway source databases loaded with known rows, and the verifier must land **the same rows** in Trino.
3. **A harness.** `talend verify`'s steps (land, build in ref order, compare, run 2, control, mutants) live in
   `talend_cmd.rs` and take a Talend `Translation`.
4. **Path coverage.** S5 deferred it to the runners: an equal result on rows that never reached a filter's other
   branch proves little about that branch.

## Design

### 1. The plan file

As for Talend (`scripts/talend-sandbox/fixture-b.json`), every value the package does not state is a sandbox
setting, written down with why, and copied into the run's manifest:

```json
{
  "package": "tpcdi-pdi",
  "entry": [{"job": "ETLs/Launcher.kjb"}],
  "variables": {"tpcdi.input.path": "/data/in", "tpcdi.dbname": "tpcdi", "...": "..."},
  "variables_why": "the README names them; values point at the sandbox",
  "connections": {"tpcdi": {"engine": "postgresql", "database": "tpcdi"}},
  "sql": ["setup/create.sql"],
  "inputs": [{"from": "in/", "to": "/data/in"}],
  "runs": [{"name": "r1"}, {"name": "r2", "inputs": [{"from": "in-r2/", "to": "/data/in"}]}],
  "data": "own | sample | generated"
}
```

`entry` is an ordered list of jobs (`kitchen`) or transformations (`pan`). `pentaho verify` proposes one from the
package (`pentaho plan-verify <pkg>`, printed, never run): the jobs no other job calls, else every transformation
in the order the report lists, each with the variables the package reads and does not define.

### 2. The sandbox (Docker, no VM)

- **Image** `docker/verify/pdi.Dockerfile`: Temurin 11, PDI CE from a zip the owner supplies, its **version and SHA-256**
  recorded (Decision 1), the JDBC drivers for PostgreSQL, MySQL, SQL Server, H2 (Maven Central jars pinned by SHA-256; PDI already bundles some), a non-root user.
- **Compose** `docker/verify/compose.yml`: the PDI container and one database container per engine the plan's
  connections name (PostgreSQL 16, MySQL 8.4, SQL Server 2022 — the images RFC 0280's live test used). One network
  with **`internal: true`**: no route out, no published ports except the databases' on `127.0.0.1` for the dumps.
- **Hardening:** the package and inputs are mounted read-only; output goes to one writable volume; `cap_drop: ALL`,
  `no-new-privileges`, memory and PID limits, a wall-clock limit per run. The containers and the network are
  removed after each run, on failure too.
- **Connections:** the runner writes a staged copy of the package in which each named connection's host, port,
  database, user and password are replaced by the sandbox's (in `.ktr`, `.kjb`, `shared.xml` and
  `kettle.properties`). The original is never written; the manifest lists each replacement. A connection the plan
  does not map makes the run refuse to start, by name.

Docker isolates less than the Talend VM does: a kernel escape reaches the host. The RFC accepts that for
open-source corpora; Customer packages get a VM path later (Decision 2).

### 3. The runner (`scripts/pentaho-sandbox/run.sh <package-root> <plan.json> <out>`)

1. Start the databases, run the plan's `sql`, load the **source tables** (§5).
2. **Dump every source table** the package reads, before any job runs, as PostgreSQL CSV (`parse_pg_csv` reads
   them): `out/sources/<connection>/<schema>.<table>.csv`. The verifier lands sources from these dumps, never from
   what it thinks was loaded, so the two sides read the same rows by construction. PDI's own `SampleData` H2
   database is dumped the same way.
3. Run each `entry` with `-level=Detailed`, the plan's variables as `-param`/`kettle.properties`, logs kept per
   entry. A non-zero exit is recorded and the run continues with the next entry (as Talend's runner does).
4. Dump every **target** table the translation's gold models name and every output file the package writes into
   the output volume: `out/r1/dumps/…`, `out/r1/files/…`.
5. For run 2: apply the run's inputs over run 1's database state, rerun, dump into `out/r2/…`.
6. Write `manifest.json` (image digest, PDI version, plan, exits, replacements, timings).

### 4. The shared harness and `lakehouse pentaho verify`

`talend_cmd.rs`'s `land`, `build_all`, `compare`, `second_run`, the control and the mutation check move into
`lakehouse-ext/src/verify_run.rs`, behind a small trait the two translations implement:

```rust
trait Verifiable {
    fn models(&self) -> Vec<ModelToVerify>;        // name, SQL, target table, key, materialization
    fn file_sources(&self) -> Vec<FileSource>;     // source name, spec, how it is landed
    fn table_sources(&self) -> Vec<TableSource>;   // silver model name ← (connection, schema, table)
}
```

Talend implements it from its `Translation` and `file_specs`; **`talend verify` must give fixture B the same
report as today** (the S5 proof again). Pentaho:

- `pentaho_files` sources are landed as RFC 0279 lands them: every field as text plus `ekos_file` / `ekos_line`,
  following the `_pentaho_files.yml` landing spec, so the models' own conversion SQL runs on them.
- Database sources: the translation runs with a **synthetic source map** (as `corpus-eval`'s `synth.rs`: one
  lakehouse source per engine), and each bound table is landed under its silver name from the runner's dump.
- Each enabled gold model with a target is compared with that table's dump; a file output is compared only when a
  model stands for it, otherwise listed as not compared.

`lakehouse pentaho verify <pkg> --run <dir> --trino-url <url> [--decimals N] [--fraction-digits N]
[--no-mutants]` writes `<state>/lakehouse/pentaho/<pkg>.verification.json`, the same shape as Talend's (RFC 0281
fields included).

**Trino `memory`, not `dbt build` on Iceberg.** The plan names a `dbt build` on the lakehouse. This RFC keeps the
Talend approach: the verifier builds each model's SQL itself in a throwaway Trino `memory` catalog (refs
resolved, incremental and snapshot runs emulated). What is compared is what Trino computes from the model's SQL;
the dbt adapter adds no semantics to that, and `dbt parse` is already a corpus gate. `dbt build` on Iceberg is
what the evidence pack and `migrate run` (S11, S12) run. (Decision 3.)

### 5. Data

Order of preference, as in the plan, recorded in the report's `data`:

| Package | Data | Where it comes from |
|---|---|---|
| Pentaho samples | `own` | the sample files in the repository and PDI's `SampleData` H2 database |
| SICONV-Analytics | `generated` (amended) | `dw-siconv.backup.zip` gives the schema only: its source tables (`ods.ods_siconv`, `dw.stg_convenios_sincov`) hold **0 rows** — the authors truncated them after loading — so the ODS table gets generated rows; the warehouse rows it holds are the authors' output, not loaded |
| TPC-DI | `generated` (DIGen later as `sample`, Decision 4) | `pentaho gen-inputs` |

`lakehouse pentaho gen-inputs <pkg> --plan <plan.json> --out <dir>` is `talend gen-inputs` for Pentaho: the S5
generator over `kettle-rel`'s IR. Two writers are added to `etl-verify`, each the inverse of the reader Kettle uses,
each tested by reading back through `kettle-rel`'s own file description:

- **fixed-width** (`Fixed`, TPC-DI's `FINWIRE`): field widths and padding from the step;
- **XML** (`XMLInputStream`, TPC-DI's `CustomerMgmt.xml`): one element per row at the step's path, attributes and
  child elements as the step reads them.

Database sources get one CSV per table (`<connection>/<schema>.<table>.csv`) that the runner loads. A source the
generator cannot write (JSON, YAML, Excel in this slice) is listed in `generated.json` with why, and its models are
`not verified` with that reason.

### 6. Path coverage (Kettle step metrics)

With `-level=Detailed` Kettle logs each step copy's final counts: `Finished processing (I=, O=, R=, W=, U=, E=)`.
`etl_verify::coverage` reads them from the run's logs into `{transformation, step, copy, read, written, input,
output, updated, errors}` and the report adds `coverage`: every step of a verified model's lineage with its counts,
and the list **not exercised** — a step that read 0 rows, a `FilterRows` whose true or false target read 0, a lookup
whose miss path read 0, an error hop with 0 rows. Counts are per step, not per hop: a step with two inputs shows
their sum, and the report says so. The generator's `purposes.json` is printed next to a not-exercised step so a
person sees which probe should have reached it.

### Not in this slice

- Customer packages in a VM (Decision 2).
- `dbt build` on Iceberg (Decision 3, S11/S12).
- `VerificationRun` facts in the ledger (S11).
- Generated JSON / YAML / Excel inputs.
- Translator fixes the runs find: each difference is a finding for the devlog and the TODO; a fix small enough to
  make in the slice is made with its own test, anything larger is a question for S10.

## Tests first

1. **Harness move:** `talend verify` on the saved fixture B run gives the same JSON as before the move (old binary
   vs new, as S5 proved it).
2. **Plan proposal:** on TPC-DI the proposed entry is `Launcher.kjb` with the five `tpcdi.*` variables; on the
   samples, every transformation in report order.
3. **Staged connections:** a package with a hard-coded host is rewritten in the copy only; the original files'
   hashes are unchanged; an unmapped connection refuses the run by name.
4. **Writers:** fixed-width and XML write then read back through `kettle-rel`'s description, for every such step of
   TPC-DI and the samples (gated on the corpus).
5. **Step metrics:** real `pan` log lines (a fixture captured from the first run, counts only) parse to the
   expected counts; a filter with a dead branch is listed as not exercised.
6. **Pentaho landing:** a `pentaho_files` source lands with `ekos_file` / `ekos_line` and its models build on it,
   on a throwaway Trino (gated, `EKOS_TRINO_URL`).
7. **Sandbox:** a transformation that tries an outbound HTTP call and a shell step that writes outside the output
   volume both fail inside the container (gated on Docker).

## Exit

- Both repos green (test, clippy, fmt); corpus-eval rerun and compared (no regression; a translator fix moves
  numbers only with an explanation).
- **Talend fixture B unchanged** on the shared harness.
- **Pentaho samples, SICONV-Analytics and TPC-DI each run in Docker with one command** (`run.sh` then
  `pentaho verify`), runs 1 and 2 where the package has an incremental path. For every enabled gold model with a
  target: `equal`, `differs` with the difference explained in the devlog (a translation bug fixed, a Kettle
  semantics question, or a defect of the original), or `not verified` with a named reason. The control passes on
  every run that compares a model; the mutation score and the not-exercised steps are reported per model.
- `docs/pentaho-verify.md` rewritten around the command; the manual steps kept as the fallback.
- Devlog with the numbers; commits pushed to main.

## Result (2026-12-08, devlog_380; lakehouse devlog_37)

| Package (data) | Equal | Differs | Not verified | Control | Mutants killed |
|---|---|---|---|---|---|
| SICONV-Analytics (generated) | 4 — `dim_ano`, `dim_municipio`, staging, **the fact** | 6 dimensions | 1 (`ods_siconv`: the run starts after it) | passed | 12 / 15 |
| TPC-DI (generated) | 5 — `dimdate`, `industry`, `statustype`, `taxrate`, `tradetype` | 1 (`dimtime`) | 2 (`factholdings`: two writers) | passed | 0 / 0 (no site) |
| Pentaho samples (own) | 2 of 2 — `CHECK_SEQUENCE`, `CUSTOMERS_POPULATE` | 0 | 0 | passed | 4 / 9 |

Every Kettle run in the sandbox ended without an error (11, 7 and 2 transformations). Talend
fixture B gives byte-identical JSON on the shared harness (own and generated inputs). Corpus-eval:
scoreboard identical, `compare` no regression.

**Found by execution and fixed** (each first a `differs` or a failed build):

1. A dimension's first version starts at the step's `min_year` (Kettle: `1900-01-01 00:00:00`),
   not at load time.
2. An open version ends at `max_year-12-31 23:59:59.999`, not `00:00:00`.
3. Kettle's unknown-member row (technical key 0, version 1, every other column null) is added.
4. A lookup of a translated dimension's technical key defaults to `'0'`: the integer `0` beside
   dbt's text version id made SICONV's fact fail to plan on Trino.
5. `parse_datetime` is cast to `timestamp(3)`: a Java date has no zone, and dates came out as
   `… 00:00:00.000 UTC` (TPC-DI `dimdate`, the samples' `birthdate`). Shared with Talend; fixture B
   unchanged.

**Left as questions** (S10 / the reviewer): a null business key (Kettle reads `''` as null) gives a
new dimension row per input row in Kettle, while the dbt snapshot's key folds null and `''` into one
key; duplicate business keys within one load keep one row per key in Kettle (in row order), while a
snapshot's first build keeps every row; the translation does not apply the target table's column
types (`dimtime`: Kettle writes a decimal into an `integer` column and PostgreSQL rounds it, and a
timestamp into a `time` column).

**Amended while running it:**

- SICONV's own dump has no source rows (above): it runs on generated data.
- No XML writer: `XMLInputStream` is outside RFC 0279, so TPC-DI's `CustomerMgmt.xml` models are
  disabled; fixed-width is written.
- PDI 9.4 bundles the PostgreSQL and H2 drivers; the three packages need only PostgreSQL, so no
  MySQL or SQL Server container was started (the samples' H2 connections are pointed at it, as the
  manual guide asks of an output connection).
- Plan options the runs needed, each recorded in the manifest with its reason: `sources` (the run's
  source tables, when it starts after the step that writes one — SICONV's ODS — or a table is
  written by a step that is not a sink); `drop_constraints` (keys, checks, `NOT NULL` and text
  lengths dropped, so a generated trap reaches the output instead of rolling Kettle's batch back —
  TPC-DI); `unix_paths` (backslashes in a staged file name); a `sql` item may be a job's SQL entry
  (TPC-DI creates its tables in `Launcher.kjb`) or a file beside the plan.
- `run.py --catalog` gives the generator the database's column types: an IR planned without the
  catalog typed SICONV's `bigint` money columns as decimals, and every generated row was refused.
- The generator takes the union of the columns of every query reading one table (SICONV reads its
  ODS table with a different select list per transformation).
- A source table the run itself writes through a step no model stands for (SICONV's time
  dimension, filled by an Insert / Update) is landed as the run left it, and the report says so.
- The plan proposal for TPC-DI is its five jobs nothing calls (the incremental-update jobs stand
  apart from the Launcher), with four `tpcdi.*` variables — the password is never a variable.
- Path coverage reads Kettle's step metrics; on these runs it found no step that read no row.

## Decisions (2026-12-08, owner)

1. **PDI build:** the owner supplies a PDI CE zip; the Dockerfile takes it as a local build argument, records its
   SHA-256 and version in every run's manifest, and the image is never published.
2. **Isolation:** Docker (internal network, read-only mounts, dropped capabilities) for the public corpora in this
   slice; customer packages get a VM path in a later slice.
3. **Build:** a throwaway Trino `memory` catalog, as `talend verify` does; `dbt build` on Iceberg is S11/S12.
4. **TPC-DI data:** generated now; DIGen output can be added later as local `sample` data.
