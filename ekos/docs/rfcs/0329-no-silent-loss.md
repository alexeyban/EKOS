# RFC 0329: no silent loss — source text is read by reference, and every cut says so

**Status:** accepted for parts A, B and D (2026-12-30, v1.10.0); draft for the rest. Parts A, B and D are implemented with this RFC; parts C, E and F are proposals.
**Builds on:** RFC 0043 (redaction), RFC 0140 (source evidence), RFC 0152 (coverage), RFC 0171 (freshness),
RFC 0177 (what search indexes), RFC 0181 (read scope).
**Number:** 0328 is reserved for the Spark SQL dialect (TODO, Phase 8).

## 1. Problem

EKOS promises that an answer can be traced to its source. In many places it keeps a part of that source and does
not say that it is a part.

Measured on typst (commit 88356d0, files under `crates/`, EKOS 1.9.1):

| | |
|---|---|
| Rust symbols under `crates/` | 6,140 |
| symbols whose fragment stops at line 40 | 576 (281 functions, 182 methods, 97 structs, 13 enums, 3 traits) |
| lines inside symbols that were dropped | 24,369 of 103,963 (23.4%; nested symbols count in each) |
| non-blank lines of code inside some symbol | 83.5% |
| non-blank lines a reader could reach through a symbol's fragment | 64.5% |

Three different things are lost:

1. **Cut text.** `source_evidence` kept 40 lines of a symbol. Its comment said a consumer "can go and read" the
   rest; the ledger holds no other copy, and `source_text_item` finds none on a real ledger, because a commit
   records the knowledge artifact's id (RFC 0177).
2. **Text no object covers.** Macros, constants, statics, `impl` headers, and every line of a file that does not
   parse (`typst-html/src/attr.rs`: one diagnostic, no text).
3. **The cache is the only full copy.** The whole redacted file is in `.ekos/artifacts`, which `ekos clean` deletes
   and which no MCP tool reads.

## 2. The rule

> Whatever EKOS observed can be read back through the ledger: from what it holds, or from the source it refers to.
> Where a stored or returned text is shorter than what it stands for, it says so, says by how much, and says where the
> rest is. Where the source cannot be read any more, the answer is that, with the reason.

**Decision (2026-12-30):** the ledger does not hold a full copy of the source by default. It holds a reference, and
the source is read when someone asks.

A limit stays allowed in an answer, a prompt or an index. It is not allowed as the only copy, and never unmarked.

Excluded on purpose: text that redaction removed (RFC 0043), and files `[observe]` / `[security]` leave out. Both
are counted (part D), never restored.

## 3. Inventory

| Site | Limit | Marked today |
|---|---|---|
| `recovery/source_evidence` (Rust, Python, Java, PHP, Perl, Elixir) | 40 lines | no → **`source_cut`, and readable whole (parts A, B)** |
| `recovery/*` SQL routines, views, triggers, schema history (`clip`) | 2,048–8,192 bytes | `…` only, no size |
| `recovery/java_sql` embedded SQL | 4,000 bytes | no |
| `recovery/column_mentions` | 100 per source, 400 chars | no |
| `recovery/github`, `confluence`, `governance` bodies | 600 chars | no |
| `plugins/file` excerpt / harvested symbols | 600 chars / 50 names | no |
| `plugins/localdocs` sections, section text, tables, rows, OCR, cells | 300 / 3,000 / 20 / 200 / 2,000 / 500 | not checked one by one |
| `semantic` cited evidence on rollups and risks | 5 | no |
| Oracle catalog text | driver limit | `text_truncated` |
| `ekos_neighborhood`, `ekos_graph_export`, `ekos_sparql`, Ossie export | request limits | `truncated` |

A routine in PL/pgSQL cites its header; its body is cited statement by statement, so a routine is not lost as a
whole, only statements over 4,096 bytes. How often that happens on iDempiere and Dolibarr has not been measured.

## 4. Design

### Part A — the reference (implemented)

- A symbol keeps its 40-line fragment and gains `source_sha256`: the hash of its whole span, taken from the redacted
  text the analyzer read. With the path and `source_span` that is a complete reference.
- A `File` object gains `content_sha256`, the hash of its bytes as observed.
- `ekos_state` returns `source_cut` (`lines_shown`, `lines_total`, `missing`, `read_with: ekos_source`) when the
  fragment is shorter than the span.
- Pass versions of the six analyzers and `PIPELINE_LOGIC_VERSION` are raised, or caches would replay objects without
  a reference. The Java analyzer was still on the default `v1`; the guard test now covers it.

### Part B — reading the source when asked (implemented)

MCP `ekos_source` and `Knowledge.source()` in Python: `{id}` of a symbol or file, or `{path}`; pages by `from_line` /
`max_lines`. One implementation, `ekos_common::source_ref`.

1. The file as it is now, at the recorded lines.
2. The same file, elsewhere: the span moved, and is recognised by its first line and its hash.
3. Git, at the commit the last `ekos commit` compiled: the file was edited or deleted.
4. Otherwise `available: false` with the reason: changed, not reachable, excluded, or no reference.

**Text is returned only when its hash is the recorded one.** Today's code is never shown as the code the ledger
describes.

- *Secrets.* The file is redacted whole before a span is cut (RFC 0043); git text too. An excluded path is not opened.
- *Read scope.* The object is loaded through the caller's store first, so a hidden object is "not found" and its file
  is not opened. A path that exists in two sources returns only text with the visible object's hash. The leak suite
  (RFC 0181) calls the tool with every hidden id and path.
- *No file access by argument.* `path` finds a `File` object; it is not opened as given.

Measured on typst: 6,241 of 6,241 symbols and 564 of 564 files read back, 105,922 symbol lines equal to the source,
about 3 ms a symbol. One file differed from the disk because redaction changed it (see Redaction). Fact segments grow
16.34 → 16.66 MB. Index size went 9.9 → 23.0 MB, which is not the cost of this change: the base ledger ended 45 KB
under the 8 MB seal that flushes a second index run.

**What a reference cannot do.** A server without the sources (a deployed MCP server that got only the ledger) has
nothing to read, and says so. A source that is not in git loses its old text with the next edit. Whoever needs either
needs a copy: `[ledger] keep-source = true`, off by default, is left for a later part.

### Part C — the rest of the readers

- `ekos ask` attaches source text (RFC 0140 §3) from an artifact store that no CLI command passes to it, so it never
  does. It should use the same reader. This changes prompts and cost, so it is measured on the eval set first.
- SQL routines, views, Confluence, GitHub and documents get a reference like files and symbols have. A database
  routine's source is the live catalog; a page's is its API.

### Part D — loss is a number (implemented)

`ekos coverage --loss [--json]` reads every observed file and every cut text back and reports what cannot be. It fails
under `--fail-on-loss` for two things: an observed file that cannot be read back, and a cut text whose source cannot.
Beside them it lists files that did not parse, files with a redacted value, excluded files, and objects by kind that
have no observed file behind them (pages, issues, a live catalog): for those there is no reference yet, so the report
says "not measured" and not "fine".

| | typst | EKOS |
|---|---|---|
| files readable | 564 of 564 | 2,247 of 2,247 |
| cut texts, whole by reference | 588 of 588 | 1,436 of 1,436 |
| time | 3 s | 48 s |

Still open: one record shape (`cut: {kept, total, unit, where}`) in place of `…` and `text_truncated`; property texts
cut without any mark (600-character bodies) are not seen by the report.

### Redaction (implemented; RFC 0043)

A value redaction removes by mistake is a loss as well, and one it misses is worse. Both were found here.

- **Missed.** `API_KEY: &str = "…"`, `password: str = "…"`: the pattern read the type as the value and never reached
  the literal. Such secrets are in ledgers compiled before this change, as written. A new pattern takes them.
- **By mistake.** `pub const accesskey: HtmlAttr = …` became `accesskey: [REDACTED:…] = …`, which does not parse, and
  every symbol of the file was lost. Of 21,241 Rust files (EKOS, typst, the crates registry) 75 parsed before
  redaction and not after it; now none.

What is left alone now: an unquoted name after `let` / `const` / `static` / `pub`, in `name: Type = …`, and the types
that exist to hold a secret (`SecretString`, …), never inside a string literal or a comment. Everything else unquoted
is redacted as before, `password: Something` included, because in YAML that is a password. Where the removed value
could be a name, the placeholder is a name (`REDACTED_generic_assigned_secret`), so the file still parses.

`PIPELINE_LOGIC_VERSION` is raised, so the next build observes everything again. The ledger is append-only: an old
version of an object keeps the text it was written with. A ledger that may hold such a secret has to be compiled anew
from an empty workspace, and the secret changed.

### Part E — text outside symbols is findable

A search index over line windows of the source, built at commit, so a line in a macro or in an unparsed file can be
found. An index holds the words of the text, so this is a copy of a kind: it needs its own decision.

### Part F — behaviour as facts

Keeping text is not understanding it. In the 30-question pilot on typst, the ledger without raw fragments scored
the same as documentation alone (21 of 30). Error messages with their condition, default values, accepted argument
values and exit codes should become objects with evidence. Separate RFC; measured with raw fragments hidden.

## 5. Order

A, B, D (done) → C → E → F.

## 6. Open questions

1. Part E: is a search index over all source text acceptable when a full copy is not?
2. Should `ekos_source` report `changed` together with a diff summary, so an agent knows to recompile?
