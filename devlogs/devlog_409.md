# Devlog 409 — PHP: classes, methods, the SQL they run, and Dolibarr's application model (RFC 0324)

**Date:** 2026-12-17
**PRs:** — (direct to `main`)
**Branch:** main

---

## Summary

EKOS had no PHP support at all. RFC 0324 adds an observer, a parser module over `mago-syntax` (pure
Rust, error-recovering) and an analyzer that compiles a PHP tree as one project:

- classes, interfaces, traits and enums, with their inheritance edges;
- methods, functions and page scripts, with signatures and PHPDoc;
- include edges between files;
- the SQL each body runs, assembled from `$sql .=` chains, parsed with the MySQL grammar and
  linked to tables at commit;
- Dolibarr's `$fields` declarations, read as an application model.

On Dolibarr 24.0.4 the whole pipeline runs with zero LLM calls. Of PHP's references to tables,
97.6 % resolve to a table compiled from the install scripts; the rest are genuine (Sabre/DAV's own
schema, tables Dolibarr no longer creates). The same session also:

- fixed the three Sonar issues that turned 58f35972's gate red;
- moved builds to `/mnt/discd`, because `/home` was full.

---

## RFC 0324 — PHP connector and structural analyzer

### Problem / motivation

Dolibarr, the MySQL reference estate (RFC 0325), is PHP. Without a PHP analyzer the ledger would hold its
410 tables and nothing about the code that reads and writes them — so no writer per table (RFC 0256's
second-writer warning, load modes), no code meaning of a status value, no owning class.

### What was built

| Component | What it does |
|---|---|
| `plugins/php` | one artifact per `.php` file, `vendor/` skipped, read lossily as UTF-8 |
| `recovery/src/php_syntax.rs` | `mago-syntax` CST → owned model: classes, members, `$fields`, functions, includes, `define()`s, and per body the SQL handed to an executing call as `Piece` alternatives |
| `recovery/src/php_analyzer.rs` | `compile(parsed, constants)`: pure, order-independent; resolves constants, `$this->prop`, class constants and includes over the project; emits `PhpClass`, `PhpSymbol`, edges with evidence, and the Dolibarr `ModelTable`s |
| `java_sql::embedded` | the `EmbeddedSql` constructor shared with Java, given a footprint |
| semantic | `procedure_lineage` links a `PhpSymbol`'s `reads`/`writes`; `xref` reads PHP statements (`php-sql`); `write_behaviour` cites them; business semantics and code-vs-data take their predicates; `live_conflicts` skips `table_without_model` for a `coverage: partial` model |
| identity | `is_expected_php_declaration_group`: a class and functions sharing a case-folded name |
| CLI | observer at build, pass at recover with a stats block, `[recover.php] constants`, `SourceKind::Php` for `init --detect` / coverage |
| `tests/php_corpus.rs` | Dolibarr 24.0.4, 19 counts asserted (gated `EKOS_PHP_CORPUS`) |

### Implementation details worth remembering

- **SQL assembly is a walk in source order with alternatives.** A variable holds up to 8 texts.
  - `if`/`elseif`/`else`, `switch` and `?:` arms run from the same starting variables and are
    merged as alternatives.
  - An `if` with no `else` keeps its append in the single text: Dolibarr's list pages add optional
    `AND` filters this way, and a conjunction of all of them still parses. Treating those as
    alternatives would be exponential.
  - The cap was hit at 399 of 4,684 call sites; those sites are counted, not hidden.
- **A run-time piece's spelling depends on where it sits** (`placeholder_at`):
  - after an operator, an operand-expecting keyword, inside quotes, or glued to a name (`llx_`):
    the identifier `ekos_expr`;
  - after a complete operand (a number, `NULL`, a closing quote or parenthesis, whitespace after a
    finished clause): a comment `/* ekos_expr */`, because it is a hook-appended fragment;
  - adjacent run-time pieces collapse into one placeholder.

  This took Dolibarr's unparsed statements from 11 % (504 of 4,446, both arms concatenated) to
  3.5 % (262 of 7,451).
- **A relation name containing the placeholder names no table.** `llx_ekos_expr` is a prefix
  joined to a run-time value. The filter lives in `java_sql::embedded`, so Java benefits too; it
  used to drop only the bare placeholder.
- **Constants resolve from the code first.** Dolibarr writes `$dolibarr_main_db_prefix = 'llx_';
  define('MAIN_DB_PREFIX', $dolibarr_main_db_prefix);`, so a `define()` from a variable the file
  assigns exactly one literal resolves. Two different literals for one constant anywhere in the
  project leave it unresolved. `[recover.php] constants` overrides.
- **`$this->prop` walks the class, its traits, then ancestors** (`Project::chain`). An empty-string
  default (`public $table_element = '';`) is skipped: it is a declaration for subclasses, and taking
  it produced a table named `llx_`.
- **Page scripts are symbols.** Without the `script` symbol, 1,332 of Dolibarr's 4,540 SQL call sites
  (counted before branch alternatives) had no owner: `card.php`, `list.php` and the admin pages run their SQL at top level.
- **Every PHP edge cites evidence.** Coverage attributes a relationship to a source kind by its
  evidence, so the first run printed "EDGES PHP: 23,780 objects, 0 relationships".
  - `Contains` cites the child's span;
  - supertype edges cite the class declaration;
  - an include cites its own line;
  - `Models`/`References` cite the `$fields` block.

  A test holds every edge to that.

### Decisions

- **Parser:** `mago-syntax` 1.51.0. tree-sitter is out (a C dependency in the parsers);
  `mago-syntax` is MIT/Apache and pure Rust, with 0 syntax errors on 4,343 Dolibarr files.
  - Pinned with `=1.51.0`, and the transitive `mago-php-version` / `mago-text-edit` /
    `mago-reporting` / `mago-syntax-core` are held at 1.51 in `Cargo.lock`: 1.66 requires rustc 1.100.
  - We walk the CST with mago's `Walker` (`walk_in_*` hooks give pre-order source order) and
    override `walk_if` / `walk_switch` for the branches.
- **Alternatives rather than a branch-free superset.** A superset text over-approximates tables but
  doesn't parse when arms are exclusive (two `WHERE`s, two `SET`s); alternatives keep both
  correctness and parseability. One statement per distinct text, so a call site can carry several.
- **The Dolibarr model is `partial`.** Only some Dolibarr classes declare `$fields` (94 tables of
  410), unlike iDempiere, where every table has a generated class. RFC 0211's `table_without_model`
  would have reported up to 316 false drifts (410 − 94).
- **PHP class/function name clashes are expected.** 101 identity conflicts on the first run: PHP 4
  constructors share their class's name, and Dolibarr has classes `Validate`, `Export`, `Link` beside
  hundreds of such methods. The narrowing is PHP-only; a `Table` or `View` in the group still conflicts.
- **No call graph.** `$object->$method()`, `__call`, and pages reached by URL. Reachability reports
  PHP as unsupported, with that reason.

---

## Sonar gate of 58f35972 and the disk

- The gate was red on security:
  - two blockers: `secrets:S6697` for the MySQL fixture's root password written in default
    `mysql://` URLs of two live tests. The tests now take `EKOS_MYSQL_ROOT_PW` (documented in
    `docker-compose.mysql.yml`) or the full URL variables, and panic with that message when the
    live gate is on and neither is set;
  - one minor `shell:S5332` in `deploy/e2e/package.sh`: the loopback wizard URL now sits on its own
    `export` line with a justified `NOSONAR`, since a comment cannot follow a `\` continuation.
- CI's only failure was GitHub not acquiring a macOS runner for the console job: infrastructure,
  not code.
- `/home` had 0.8 GB free: build output was 515 GB in EKOS's `target` (345 GB of it
  `debug/incremental`), 176 GB in ekos-lakehouse's and 166 GB across eight old `wt/` worktrees.
  Builds now go to `/mnt/discd/ekos-build/ekos-target` (`CARGO_TARGET_DIR`). Clearing `/home` is
  the user's to do; the permission check blocked deleting caches from the session.

---

## Knowledge Captured

- **Redaction makes PHP syntax errors, by design.** RFC 0043 replaces `$password = getDolGlobalString(
  'AADE_WEBSERVICE_KEY')` with a `[REDACTED:…]` marker, which is not PHP. 29 Dolibarr files then
  carry 483 syntax errors at `ekos recover`, where the unredacted corpus test finds none. The parser
  recovers the declarations around each marker. Compare against the corpus test, never against the
  pipeline's error count.
- **`ekos recover` and the corpus test count different trees.** The project observes `htdocs/`:
  4,122 files, 7,320 statements. The corpus test reads the whole checkout including `dev/` and
  `test/`: 4,343 files, 7,451 statements.
- **mago's transitive crates float.** `mago-syntax = "=1.51.0"` alone resolved `mago-php-version`
  1.66, which needs rustc 1.100. Pin each with `cargo update <crate> --precise 1.51.0`.
- **Coverage's "EDGES … 0 relationships" means edges without evidence,** not missing edges. It
  counts relationships by their evidence's source path.
- **The JavaScript row of Dolibarr's coverage says 0 objects** although `JsSymbol`s exist (they
  appeared in identity groups). This attribution gap predates RFC 0324; noted for RFC 0325.
- **Sonar's secret scanner flags `scheme://user:password@host` in test code** even for a
  local-only fixture password, and one blocker sets the security rating to E. Read fixture
  passwords from the environment.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/plugins/php/` | new observer crate |
| `ekos/crates/recovery/src/php_syntax.rs` | new: parser module, SQL alternatives, includes, defines |
| `ekos/crates/recovery/src/php_analyzer.rs` | new: the pass, project-wide resolution, Dolibarr model |
| `ekos/crates/recovery/src/java_sql.rs` | `embedded` and `looks_like_sql` public; names containing the placeholder dropped |
| `ekos/crates/recovery/{tests/php_corpus.rs,examples/php_census.rs}` | corpus assertions, census tool |
| `ekos/crates/recovery/src/{lib.rs,llm_description.rs}`, `Cargo.toml` | module, kinds, mago deps |
| `ekos/crates/semantic/src/{procedure_lineage,xref,write_behaviour,business_semantics,code_vs_data,live_conflicts,doc_links,xref_reach}.rs` | PHP symbols in linking, integrity, write behaviour, semantics; partial models |
| `ekos/crates/identity/src/lib.rs` | PHP namespace and declaration-group narrowing |
| `ekos/crates/kir/src/custom_kinds.rs`, `ekos/crates/rdf-gen/ekos.ttl` | `PhpClass`, `PhpSymbol` rows; vocabulary regenerated |
| `ekos/crates/docs-gen/src/lib.rs` | PHP kinds on entity pages, symbol lists, API grouping |
| `ekos/crates/compiler-core/src/config.rs` | `[recover.php] constants` |
| `ekos/crates/cli/src/{commands/build.rs,commands/recover.rs,detect.rs}`, `Cargo.toml` | observer, pass, stats, detection |
| `ekos/Cargo.toml`, `Cargo.lock` | member, mago pins |
| `ekos/plugins/sql-dialect-mysql/tests/facts.rs`, `ekos/crates/ddl-replay/tests/live.rs`, `docker-compose.mysql.yml` | fixture password from `EKOS_MYSQL_ROOT_PW` |
| `deploy/e2e/package.sh` | loopback URL line with a justified NOSONAR |
| `ekos/docs/rfcs/0324-php-connector.md` | the RFC with results |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `TODO.md`, `CLAUDE.md` | PHP sections |
