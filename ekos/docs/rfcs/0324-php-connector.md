# RFC 0324: PHP connector and structural analyzer

- **Status:** Accepted, implemented (2026-12-17)
- **Plan:** Data Platform Phase 3, lane B (P3.B1–P3.B7); drafted as "RFC 0293" in the plan, renumbered
  because 0292–0298 are taken by the data-project documentation RFCs.
- **Depends on:** RFC 0323 (the MySQL grammar the assembled SQL is parsed with), RFC 0209 (the
  `EmbeddedSql` statement shape and `ModelTable`), RFC 0233 (reference integrity), RFC 0170 (predicates).
- **Needed by:** RFC 0325, the Dolibarr reference estate.

## 1. Motivation

Dolibarr, the MySQL reference estate (RFC 0325), is a PHP application. Before this RFC a PHP file got
nothing from EKOS but a `File` object: the ledger would hold Dolibarr's tables and nothing about the code
that reads and writes them — where LedgerSMB stood before the Perl connector (RFC 0147). The lakehouse's
questions are concrete: which code writes each table (the second-writer warning of RFC 0256 and the load
mode), what a status code means, which class owns a table. For iDempiere the Java analyzer answered them;
for Dolibarr PHP must.

P3.B1 confirmed there was no PHP support anywhere in the workspace: no observer, no analyzer, no
custom kind.

## 2. Goals and non-goals

Goals: an observer (`plugins/php`); a pass reading namespaces, classes, interfaces, traits, enums,
functions, methods (signatures, visibility, PHPDoc, spans), constants, `use` imports, inheritance and trait
use, `require` / `include`; SQL assembled from PHP strings, parsed, and linked to tables; the Dolibarr
application model read as claims; PHP in the reference-integrity check.

Non-goals: a call graph (variable functions and methods, `__call`, `$object->$method()` — reachability
reports PHP as unsupported, with that reason); executing PHP or shelling out to a PHP toolchain
(reproducible builds, no code execution on observed input); HTML templates; type inference beyond declared
types.

## 3. Design

### 3.1 Parser choice (P3.B1)

PHP has a fixed grammar, so this is a real parser. The bar: MIT or Apache-2.0, pure Rust (the workspace
has no C toolchain dependency in its parsers, which rules out a tree-sitter grammar), builds with the
workspace's Rust 1.98, PHP 5.6–8.x, error recovery and HTML outside `<?php … ?>`, byte spans, maintained.

**`mago-syntax` 1.51.0** (MIT OR Apache-2.0, part of the Mago toolchain, released weekly) meets it:

| Measured on Dolibarr 24.0.4 | Result |
|---|---|
| `.php` files outside `vendor/` | 4,122 (4,462 with `vendor/`) |
| Files with a syntax error | **0** (0 with `vendor/` too) |
| Time, release build, one thread | 2.2 s for 78 MB |

It is pinned with `=1.51.0`: 1.66 (and its `mago-php-version` / `mago-text-edit`) require rustc 1.100,
so the transitive Mago crates are held at 1.51 in `Cargo.lock` too. A file with syntax errors keeps the
declarations the parser recovered and is counted (`PHP003`).

### 3.2 Objects and edges

| Source | Object | Edges |
|---|---|---|
| file | `File` (from `ekos build`) | `Contains` its classes, functions and page script; `DependsOn` per resolved include (`via: include`, `line`) |
| class, interface, trait, enum | `Custom("PhpClass")`: `class_kind`, `qualified_name`, namespace, modifiers, PHPDoc `description`, literal `constants`, `table_element` / `element`, `source_span`, `source_path`, `external_supertypes` | `Extends`, `Custom("Implements")`, `Custom("UsesTrait")` to types declared in the tree; `Contains` its methods |
| method, function | `Custom("PhpSymbol")`, `symbol_kind` `method` / `function`: `signature`, `parameters` (type, default, by-reference, variadic), `return_type`, visibility, static, abstract, PHPDoc `description`, span, `owner` | — |
| a file's top-level code | `Custom("PhpSymbol")`, `symbol_kind: "script"`, named after the file | — |
| SQL a body runs | on its symbol: `sql` (statements), `reads`, `writes`, `predicates` | at commit: `ReadsFrom` / `WritesTo` / `DependsOn` to tables (`procedure_lineage`) |

Ids: a class by project and **case-folded** qualified name (PHP class names are case-insensitive); a method
by its class and case-folded name; a function by file and name; a script by file. Both kinds are
structurally keyed in `custom_kinds::REGISTRY`, so identity never merges two `fetch` methods. Names are
resolved through the namespace and its `use` imports (aliases, group uses, typed `use function`); a short
name with no namespace resolves when exactly one class in the project has it.

Page scripts matter for Dolibarr: `card.php`, `list.php` and the admin pages run their SQL at top level.
Without the `script` symbol, 1,332 of 4,540 SQL call sites (counted before branch
alternatives) would have no owner.

### 3.3 SQL text in PHP

Legacy PHP builds SQL by concatenation:

```php
$sql = "SELECT f.rowid, f.total_ttc FROM ".MAIN_DB_PREFIX."facture as f";
$sql .= " WHERE f.fk_soc = ".((int) $socid);
$resql = $this->db->query($sql);
```

1. **Assemble** (`php_syntax`, per body, in source order): a variable's text follows `$v = …` and
   `$v .= …`; a call that executes SQL — `->query`, `->prepare`, `->exec`, `->executeQuery`,
   `mysqli_query`, `mysqli_real_query`, `mysqli_prepare`, `pg_query`, `mysql_query` — takes what its SQL
   argument folds to. Literals, interpolated strings, heredocs and `.` fold; `MAIN_DB_PREFIX` and every
   other constant, `$this->prop`, `self::CONST` / `Other::CONST` are kept as markers; Dolibarr's
   `$db->prefix()` is the prefix, `$db->order(…)` an `ORDER BY` with a placeholder, `$db->plimit(…)` a
   `LIMIT`. Anything else is a placeholder.
2. **Resolve** (`php_analyzer`, over the whole project): a constant from a `define()` whose value is one
   literal across the project — or a variable the defining file assigns exactly one literal
   (`$dolibarr_main_db_prefix = 'llx_'; define('MAIN_DB_PREFIX', $dolibarr_main_db_prefix);`) — or from
   `[recover.php] constants`, which wins; a property from the method's class or its nearest ancestor or
   trait that declares a literal default; a class constant likewise. What does not resolve becomes the
   placeholder `ekos_expr`.
3. **Parse** with the MySQL grammar (`mysql_footprint::statement`, RFC 0323) into the `EmbeddedSql`
   shape Java's statements have (RFC 0209): `status` `parsed` / `partial` (placeholders in the text) /
   `unparsed` (parser error kept), `reads`, `inserts`, `updates`, `deletes`, `update_sets`,
   `delete_shapes`. A relation name containing the placeholder — `llx_ekos_expr`, a known prefix joined to
   a run-time value — names no table; that filter is shared with Java (it used to drop only the bare
   placeholder).
4. **Link** at `ekos commit`: `procedure_lineage` gives a `PhpSymbol` a statement's `ReadsFrom` /
   `WritesTo` and a routine's `DependsOn` with `access` (`read` / `write` / `read_write`), by unique name
   only, as for every other source.

**Branches.** A variable holds up to 8 alternative texts (`php_syntax::MAX_ALTERNATIVES`).

- `if` / `elseif` / `else`, `switch` cases and `?:` are exclusive: each arm runs from the same
  starting variables, and the results are merged as alternatives. When no arm need run (no `else`
  after `elseif`s, no `default`), the text before the branch stays possible.
- An `if` with neither `elseif` nor `else` keeps its append in the one text. Dolibarr's list pages
  add a dozen optional `AND` filters this way; a conjunction of all of them parses, and following
  each as an alternative would be exponential.
- A call site emits one statement per distinct resolved text. Sites where the cap was hit are
  counted (`sql_sites_truncated`).

The first version concatenated exclusive arms into one superset text, which over-approximates the
tables. On Dolibarr it left 11 % of statements unparsed (two `WHERE`s, two `SET`s); alternatives
brought that to 3.5 %.

**A run-time piece by position.** A value known only at run time is written according to where it
sits:

- the identifier `ekos_expr` where SQL expects an operand or a name: after an operator, an
  operand-expecting keyword, inside quotes, or glued to a name such as `llx_`;
- a comment `/* ekos_expr */` after a complete operand (a number, `NULL`, a closing quote or
  parenthesis, a finished clause), since there it is a fragment, such as hook-appended conditions.

Adjacent run-time pieces are one placeholder.

**Confidence.** `parsed` is a statement whose text was entirely known; `partial` carries placeholders —
a value only known at run time; when the placeholder sits in a table position, that table is not named at
all (a dynamic reference, never guessed). `xref` reads PHP statements as Java's (extractor `php-sql`): a
reference from a partial statement is `uncertain`.

**One level across helpers.** A method's own `$this->prop` resolves; SQL returned by another method is a
placeholder. The plan's open question (follow helper calls one level by name) is left open: on Dolibarr
the helpers that build SQL fragments are `DoliDB` methods, which step 1 already models.

### 3.4 The Dolibarr application model

Dolibarr's business classes extend `CommonObject` and declare `$table_element` (the table without its
prefix) and, in the classes written in the newer style, `$fields`: one entry per column with `type`,
`label`, `notnull`, `default`, `comment`, `index`, `arrayofkeyval` (code → label) and more. The trigger is
narrow — a class with a non-empty `$fields` whose ancestry reaches `CommonObject` and whose
`$table_element` resolves. Each table becomes a `Custom("ModelTable")` with `family: "dolibarr"`,
`claim: "code"`, `coverage: "partial"`, columns in RFC 0209's shape (`type`, `business_name` from `label`,
`description` from `comment`, `mandatory` when `notnull` is 1, `default`, `indexed`, `values`,
`references`, `source` as `path:line`) and a `Custom("Models")` edge from every class that declares it. A
column of type `integer:Product:…` references `Product`'s table; `sellist:c_country:…` names its table.

The model is a claim, never merged into the database `Table` (RFC 0211 compares the two). Unlike
iDempiere's, where every table has a generated class, only some Dolibarr classes declare `$fields`, so a
live table no class models is not drift: RFC 0211's `table_without_model` rule is skipped when any model
is `coverage: "partial"`; column comparisons (`mandatory_but_nullable`, missing columns) still run.

### 3.5 Configuration

```toml
[recover.php]
constants = { MAIN_DB_PREFIX = "llx_" }   # only needed when the code does not define it
```

### 3.6 Touch points

Registry rows (`PhpClass`, `PhpSymbol`), identity's cross-namespace group (`php`), `doc_links`
(`CODE_KINDS`), `llm_description` (module and symbol kinds), docs-gen (entity pages, symbol kinds,
doc-bearing kinds, `render_api` grouping by class), reachability (`Unsupported`, family `php`), business
semantics and code-vs-data carriers (`PhpSymbol` predicates), `xref` (`php-sql`), `write_behaviour` (PHP
statements cited with `source: "php"`), `procedure_lineage`, `live_conflicts` (partial models), `init
--detect` / `ekos coverage` (`SourceKind::Php`, `vendor/` excluded like the observer).

## 4. Tests

- `php_syntax` (pure): declarations, namespaces and imports, modifiers, PHPDoc, `$fields`, includes
  (`__DIR__`, constants), `define()` through a variable, SQL through variables, `.=`, helpers, page scripts.
- `php_analyzer` (pure, five files): inheritance across files, a base-class `$this->table_element` that
  stays partial, class constants, the placeholder never a table, includes by tail and relative path, the
  Dolibarr model with references, output independent of input order, registry rows.
- `procedure_lineage`: a PHP method's edges; `live_conflicts`: a partial model.
- `tests/php_corpus.rs` (gated by `EKOS_PHP_CORPUS`): Dolibarr 24.0.4, every count asserted.

## 5. Results on Dolibarr 24.0.4

**Corpus test** (`tests/php_corpus.rs`): the whole checkout, 4,343 files, asserted in CI when
`EKOS_PHP_CORPUS` is set.

| Measure | Count |
|---|---|
| syntax errors | 0 |
| classes / methods / functions / page scripts | 3,066 / 21,647 / 1,610 / 516 |
| supertypes resolved in the tree / external | 3,106 / 179 |
| includes resolved | 13,402 of 15,264 (87.8 %) |
| SQL call sites (cap hit) | 4,684 (399) |
| distinct statement texts | 7,451: 336 parsed, 6,853 partial, 262 unparsed (3.5 %) |
| distinct tables named | 391 |
| PHPDoc descriptions on symbols | 19,665 of 23,773 (82.7 %) |
| Dolibarr model | 94 tables, 1,964 columns; `MAIN_DB_PREFIX = llx_` from `filefunc.inc.php` |

`partial` dominates because nearly every statement carries an escaped run-time value
(`'".$db->escape($ref)."'`); a placeholder in a value position still leaves its tables named.

**Pipeline** (`ekos build → recover → resolve → compile → commit` on `htdocs/`, MySQL dialect, zero
LLM calls):

- **PHP:** 4,122 files, 2,482 classes, 19,201 methods, 1,571 functions, 491 page scripts, and 7,320
  statements (260 unparsed).
- **Syntax errors:** 483 in 29 files. All of them come from RFC 0043's redaction of
  secret-looking assignments, which the unredacted corpus test does not see; the parser recovers
  the declarations around each marker.
- **Edges at commit:** 4,023 `ReadsFrom`, 1,124 `WritesTo` and 4,940 `DependsOn` from PHP symbols to
  tables, with 0 ambiguous names.
- **Cross-references (RFC 0233):** 5,272 PHP references to relations, of which **5,147 resolve
  (97.6 %)**. The 125 unresolved are real:
  - 82 name the schemas of bundled third-party code: Sabre/DAV's `calendarobjects`, `principals`,
    `cards`, SPIP's `spip_auteurs`;
  - 40 references name 21 `llx_` tables Dolibarr's install scripts do not create (`llx_livraison`,
    `llx_categorie_association`, `llx_co_exp`, the module template's `llx_myobject`).
- **Identity:** `resolve` needed no `--force` once PHP class/function name pairs were narrowed.
  The first run had 101 conflicts, all a class and a method of one name.

## 6. Open questions

- Following SQL through helper methods one level (§3.3).
- A second corpus of a different style (framework-based, with an ORM): not yet measured.
- Dolibarr module descriptors (`core/modules/mod*.class.php`: which module owns which tables, menus,
  rights) as ownership facts.
