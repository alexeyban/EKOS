# RFC 0279 — Pentaho file inputs as lakehouse sources

**Status:** Accepted (2026-12-07)
**Umbrella:** RFC 0278 (slice S3, plan item C1). **Builds on:** RFC 0204 (Pentaho → dbt), RFC 0202 (Kettle
lowering), RFC 0268 §files (Talend's `talend_files`), RFC 0266 (shared IR).
**Code:** `ekos-lakehouse` — `etl-rel` (a file source in the IR), `kettle-rel` (lowering), `pentaho-dbt`
(sources and models). No EKOS code.

## Problem

A Pentaho step that reads a file is not translated: «file inputs are not translated yet (RFC 0279)» is the root
cause of **1 017** steps on the corpus (PostgreSQL mode), every step behind them is a cascade, and no package
built on files (tranSMART-ETL, TPC-DI, national-voter-file, the Pentaho samples) gets a model past its first
step.

| Step type | Root causes | Step type | Root causes |
|---|---|---|---|
| `TextFileInput` | 669 | `XMLInputStream` | 17 |
| `ExcelInput` | 98 | `JsonInput` | 10 |
| `GetFileNames` | 97 | `LoadFileInput` | 9 |
| `CsvInput` | 69 | `TextFileOutput` | 5 |
| `getXMLData` | 41 | `YamlInput` | 2 |

By project: transmart-etl 586, monitoramentopde 176, pentaho-kettle samples 64, packt-learning-pdi8 52, tpcdi-pdi
36, rir-gov-bg 36, breadboard 28, eawag-sdwh 18, national-voter-file 13, four others 8. TPC-DI translates 61 of
126 steps (48 %); 18 of its other root causes are `TableInput`s over staging tables that file steps load, so they
resolve once those loads are models.

Talend already reads a file as a dbt source on the landed file (`talend_files.<name>`, RFC 0268, plan V.4). Pentaho
does the same here, with one difference that matters for Pentaho: **the step's field types and formats are
translated too**, because Kettle converts text to types inside the input step (format masks, decimal and grouping
symbols, trim, null-if), and that conversion is part of the transformation's meaning.

## Design

### 1. The landed file: a contract, not a loader

Each file a package reads is one table in the dbt source **`pentaho_files`**, named after the file. Its contract:

- one column per field the step declares, **as text** (`varchar`), exactly as the step splits it — after the
  separator, the enclosure, the header lines and the encoding, **before** trimming, null-if and type conversion;
- two columns the landing adds: `ekos_file` (the file's path) and `ekos_line` (its line or record number, from 1);
- every file a mask matches lands in the same table (`ekos_file` tells them apart).

How a file gets there is not in this RFC: the proposal asks, per file, «which lakehouse table is it landed in,
and how often?», as Talend's does. The landing spec the step states is written beside the source (§4), so
whoever lands the file has what Kettle had. Text landing is what makes the conversion translatable: a loader that
typed the columns would have to repeat Kettle's conversion rules, and differ from them silently.

### 2. The IR: `SourceQuery::File`

`etl-rel` gains an engine-neutral variant:

```rust
SourceQuery::File(FileSource {
    name: String,                         // the source table: slug of the file's base name
    path: String,                         // as written, variables resolved where static
    format: FileFormat,                   // Delimited | Fixed | Excel | Json | Xml | FileNames
    options: BTreeMap<String, String>,    // separator, enclosure, header_lines, encoding, sheet, loop path, …
    fields: Vec<FileField>,               // name, where the landing reads it (Json/Xml path,
                                          // `position:length` for Fixed), and `expr`: the field's
                                          // value over the landed text (§3)
})
```

Its node's schema is every field as `String`, plus `ekos_file` / `ekos_line` when the step uses them. Talend keeps
its `files.<name>` SQL source for now (moving it is a later, golden-gated change).

### 3. Lowering (`kettle-rel`)

A file step lowers to **one** node, the file source, whose fields each carry the expression that converts
their landed text (built: a separate projection node would give the step two report rows and count it twice):

| Field setting (Kettle) | Projection |
|---|---|
| `type` + `format` | `convert(text, String, type, format)` — the same rules `Select values` uses (Trino `parse_datetime` for date masks; plain numbers) |
| `decimal` / `group` symbols | `,` decimal → `replace` before the cast; a grouping symbol in the text → removed, **rewritten** with a note |
| `currency`, percent masks | gap for that field (as `convert` already says) |
| `trim_type` | `trim` / `ltrim` / `rtrim` before conversion |
| `nullif` / `ifnull` | `nullif(text, '<v>')` / `coalesce(…, '<v>')` |
| `repeat` = Y (repeat the last non-null value) | gap: needs `ekos_line` ordering across rows; named |
| step's file-name field, row-number field | `ekos_file`, `ekos_line` |
| `empty_string_is_null` (package setting) | applied as for database sources |

The step's fidelity is the worst of its fields'. Per step type:

| Step | Read from the step |
|---|---|
| `TextFileInput` | files and masks, `file_type` (CSV / Fixed), separator, enclosure, escape, header and footer lines, encoding, `format` (DOS / Unix / mixed), compression, fields with positions and lengths for Fixed |
| `CsvInput` | file name, separator, enclosure, header, encoding, fields |
| `ExcelInput` | files, sheets with start row and column, header, fields |
| `JsonInput`, `getXMLData` | files, the loop path, each field's path — the landing applies them; nested arrays beyond the loop are a gap |
| `GetFileNames` | `format = FileNames`: one row per file the masks match; fields `filename`, `short_filename`, `path`, `size`, `lastmodifiedtime`, … as Kettle names them |

Refused, each with its own reason, never «file inputs are not translated yet»:

- the file name comes from a field of the previous step (`accept_filenames`, `IsInFields`, `filefield`):
  «the file name is read from field `f` at run time (RFC 0285)»;
- the file name's base has no static value (`${VAR}` with no default in `kettle.properties` or the
  transformation): «the file name `…` has no value at design time» — the D3 rule;
- error handling that skips bad rows (`error_ignored` = Y): «Kettle drops rows that fail to convert; the model
  would keep them» — a gap, not a silent `try_cast`;
- `XMLInputStream`, `LoadFileInput`, `YamlInput`, `HL7Input`: «<step> is not translated (RFC 0279 scope)»;
- `TextFileOutput` and the other file **outputs** are sinks and stay out of this RFC.

### 4. dbt output (`pentaho-dbt`)

- `dbt/models/silver/pentaho/<pkg>/_pentaho_files.yml`: source `pentaho_files`, one table per file, name quoted,
  every column with `data_type: varchar`, and the landing spec under `meta.ekos` (`step`, `transformation`,
  `path`, `format`, `options`, field paths). Description: «Pentaho reads `<file>`».
- The step's silver model: `SELECT <conversions> FROM {{ source('pentaho_files', '<name>') }}`.
- Two steps reading one file the **same** way (path, format, options, fields) share a source; read another
  way, the second is `<name>__<step slug>`.
- The report gains `files` — one entry per reading step, so a shared table lists every step that reads it — and
  the proposal a *Files to land* section; one question per landed table (Pentaho's questions have no kind).
- `etl-dbt::sources_as_tables` (moved from `talend-dbt`) replaces `source()` for the Trino parse gate, and
  `plannable_sql` replaces it with the target catalog, so a file model plans like any other.
- Every rule of RFC 0204 applies unchanged: Trino parse gate, readers of a disabled model (D1), `dbt parse`.

## Tests first

- `kettle-rel` (`tests/ir.rs`): a `TextFileInput` with `|` separator, a header line, a `yyyy-MM-dd` date, a
  `,`-decimal number, `trim_type both`, a null-if ⇒ a file source with the options and a projection whose
  expressions are the table above; a `CsvInput`, an `ExcelInput`, a `JsonInput`, a `GetFileNames` ⇒ their
  formats; each refusal of §3 ⇒ its reason.
- `pentaho-dbt`: `_pentaho_files.yml` parses as YAML, names quoted, `meta.ekos` holds the spec; two steps on one
  file share a source; a reader of a file step `ref()`s its silver model.
- **Execution** (opt-in, `EKOS_TRINO_URL`): a landed text table in Trino's memory catalog with rows chosen to hit
  each conversion (dates, decimal comma, trims, null-if, empty strings) ⇒ the generated model's rows equal the
  values Kettle produces, written by hand from Kettle's rules and checked by hand once against a PDI run of the
  same step (recorded in the devlog; PDI itself arrives with S6).
- Corpus: scoreboard rerun and `compare` with no regression; every package still passes `dbt parse`.

## Exit

- Root causes with the reason «file inputs are not translated yet» = **0**; what is left is named (§3 refusals),
  with counts in the devlog.
- TPC-DI ≥ 80 % of steps translated (translated / (translated + root causes), PostgreSQL mode), or the devlog names
  what stands in the way, step by step.
- Pentaho golden manifests change only where a file step now lowers, listed in the devlog.

## Result (2026-12-07, devlog_377; lakehouse devlog_34)

| Number (corpus scoreboard) | Before | After |
|---|---|---|
| Pentaho translated / (translated + root causes), PostgreSQL mode | 2 495 / 5 920 | **3 452 / 6 724** |
| Pentaho translated, native | 1 099 / 5 050 | **2 071 / 5 860** |
| TPC-DI share (PostgreSQL mode) | 48 % (61 / 126) | **85 %** (252 / 298) |
| root causes «file inputs are not translated yet» | 1 017 | **0** |
| `dbt parse` (Talend · Pentaho pg · Pentaho) | 99/99 · 13/13 · 13/13 | unchanged |

The denominator grows because steps that were cascades now reach their own first gap. What file steps report
now (PostgreSQL mode): «the file name `…` has no value at design time» 649 (577 in tranSMART-ETL, whose file
names are per-study run parameters such as `${DATA_LOCATION}/${FILENAME}`: RFC 0285), «Kettle drops rows that fail
to convert» 25, out of scope by name 26 (`XMLInputStream` 17, `LoadFileInput` 9), «read from field … at run time»
13. The execution test passes on Trino 483: dates, decimal comma, grouping, trims, null-if, if-null and empty
fields equal Kettle's values. Pentaho golden manifests: only new files (56 in the samples, `dim_date`'s seasons
file in AdventureWorks) plus the report and proposal; no existing model changed.

Found on the way: two TPC-DI models (`MarketingNameplate`, a JavaScript step behind `Prospect.csv`) are now
generated for the first time, and their SQL does not parse as Trino; the gate disables them (gate hits 0 → 2).
The JavaScript lowering bug goes to S10 (RFC 0286).

## Not in this RFC

- Landing files into the lakehouse (a loader, a schedule): the spec is written; the loader is a later slice or the
  customer's ingest. Verification on real files comes with the Pentaho runner (S6, RFC 0282).
- File outputs, and moving Talend onto `SourceQuery::File`.
- File names chosen at run time (RFC 0285).
