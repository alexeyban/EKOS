# EKOS for Python — API reference

Every public name of the `ekos` package (`pip install ekos`), with its signature and what it
does. The [guide](python.md) explains how the pieces fit and has recipes; runnable scripts are in
[`python/examples`](../python/examples).

This page is generated from the package's source by `scripts/python-api-doc.py`; edit the
docstrings, not this file.

- Results are frozen dataclasses. Each has `to_dict()`, which gives plain dicts and lists.
- A time is an RFC 3339 string, a `datetime` (a naive one is taken as UTC), or a bare date
  (`"2026-10-01"`, midnight UTC).
- `JsonDict` is `dict[str, Any]`: the JSON the engine or the command produced, unchanged.

## Opening a ledger

Reading happens inside your process, in the native engine. It cannot change a ledger.

### `ekos.open`

```python
open(
    path: str | os.PathLike[str] | None = None,
    *,
    project: str | None = None,
    tenant: str | None = None,
    home: str | os.PathLike[str] | None = None,
    read_scope: JsonDict | None = None,
) -> Knowledge
```

Open a compiled ledger read-only: a workspace directory, or a project in the EKOS home.

```python
ekos.open("~/work/shop")                  # a workspace (it has `.ekos/`)
ekos.open(project="shop")                 # a home project, as `ekos --project shop`
ekos.open(project="erp", tenant="acme")
```

Never creates anything: a place with no compiled ledger raises `LedgerError`.
`read_scope` is a read scope (the `--read-scope` format): every read is then filtered
by it, and the reads that cannot be filtered raise `NotSupported`. If the ledger's
search index was written by another EKOS version, a `UserWarning` says so.

### `ekos.Knowledge`

A read-only view of one compiled ledger.

A handle is a snapshot taken when it was opened; `refresh` brings it up to date.
It serves one call at a time (a second thread waits), and the interpreter lock is released
while a call runs. Nothing here can change the ledger.

#### `Knowledge.status`

```python
status() -> Status
```

Counts, and where the store is.

#### `Knowledge.refresh`

```python
refresh() -> bool
```

Fold in what another process committed since the open; `True` if anything changed.

Reads never refresh on their own, so two reads in a row always agree.

#### `Knowledge.search`

```python
search(
    query: str,
    *,
    mode: str = 'lexical',
    limit: int = 20,
    embedding: Sequence[float] | None = None,
) -> list[Hit]
```

Objects matching `query`, best first.

`mode` is `"lexical"`, `"vector"` or `"hybrid"`. The last two need `embedding`,
the query as a vector from the model the ledger's index was built with: this package
makes no network call, so it does not compute one.

#### `Knowledge.ekl`

```python
ekl(query: str) -> list[JsonDict]
```

Run an Enterprise Knowledge Language query; one dict per row.

#### `Knowledge.query`

```python
query(question: str) -> Answer
```

A compiled answer to a question: claims with their evidence. No model is called.

#### `Knowledge.retrieve`

```python
retrieve(question: str) -> JsonDict
```

The same answer with its working: the query plan, the evidence set, what ran.

#### `Knowledge.get`

```python
get(object_id: str) -> ObjectState | None
```

The object, its relationships and its evidence; `None` when there is no such id.

#### `Knowledge.facts`

```python
facts(object_id: str) -> list[Fact]
```

Everything compiled about one object, attribute by attribute.

#### `Knowledge.history`

```python
history(object_id: str) -> list[Object]
```

Every version of one object, oldest first. The ledger never edits: a correction is a
new version.

#### `Knowledge.audit_trail`

```python
audit_trail(object_id: str) -> list[JsonDict]
```

Every write to this id, oldest first: its run, stage and source artifact.

#### `Knowledge.neighborhood`

```python
neighborhood(object_id: str, *, depth: int = 1, max_objects: int | None = None) -> Graph
```

The objects within `depth` relationships of one object (at most 3).

#### `Knowledge.dependents`

```python
dependents(object_id: str) -> list[Neighbor]
```

What points at this object: one relationship away, confirmed relationships only.

#### `Knowledge.dependencies`

```python
dependencies(object_id: str) -> list[Neighbor]
```

What this object points at: one relationship away, confirmed relationships only.

#### `Knowledge.impact`

```python
impact(
    object_id: str,
    *,
    direction: str = 'dependents',
    hops: int = 5,
    kinds: Sequence[str] | None = None,
) -> list[ImpactHop]
```

Everything reachable from one object, hop by hop.

`direction="dependents"` is what would be affected by a change to it;
`"dependencies"` is what it relies on. `kinds` limits the relationship kinds followed.

#### `Knowledge.source`

```python
source(
    object_id: str | None = None,
    *,
    path: str | None = None,
    from_line: int | None = None,
    max_lines: int | None = None,
) -> JsonDict
```

The source text of a symbol or a file, read from the source when asked for.

The ledger keeps a reference, not a copy. `available` is `False`, with a `reason`,
when the source is not reachable or is not what the ledger was compiled from. A long text
comes in pages: pass `next_from_line` as `from_line`.

#### `Knowledge.graph`

```python
graph(**options: Any) -> JsonDict
```

The compiled graph in the compact export format (`ekos graph export`'s options:
`level`, `kinds`, `rel_kinds`, `max_nodes`, `as_of`, …).

#### `Knowledge.rdf`

```python
rdf(
    *,
    format: str = 'nquads',
    include: Sequence[str] | None = None,
    kinds: Sequence[str] | None = None,
    rel_kinds: Sequence[str] | None = None,
    names: Sequence[str] | None = None,
    match: str | None = None,
    as_of: Timestamp | None = None,
    max_objects: int = 50,
) -> RdfExport
```

Part of the ledger as an RDF 1.1 dataset, as text (`ekos export rdf`'s mapping).

`format` is `"nquads"`, `"trig"`, `"turtle"` or `"jsonld"`. `include` names
the optional graphs: `"provenance"` (evidence records) and `"claims"` (what is
pending review, in its own graph and never as a plain edge); the default is the
project's `[rdf] include`, else provenance. `kinds`, `names` (exact, any case) and
`match` (a part of the name) narrow the objects; at most 500 are written, in name
order. For the whole ledger as a file, run `ekos export rdf`.

#### `Knowledge.diff`

```python
diff(since: Timestamp, until: Timestamp | None = None) -> Diff
```

What was written between two times (`until` defaults to now).

#### `Knowledge.at`

```python
at(when: Timestamp) -> KnowledgeAt
```

The ledger as it was at `when`: a view with the reads that can be answered for a
past moment.

### `ekos.KnowledgeAt`

A `Knowledge` as of one moment. Only the reads the ledger can answer for the past
are here; for anything else, run an EKL query with `AS OF`.

#### `KnowledgeAt.get`

```python
get(object_id: str) -> ObjectState | None
```

The object as it was, or `None` if it did not exist yet.

#### `KnowledgeAt.graph`

```python
graph(**options: Any) -> JsonDict
```

The compiled graph as it was.

#### `KnowledgeAt.rdf`

```python
rdf(**options: Any) -> RdfExport
```

The RDF export as it was (the options of `Knowledge.rdf`).

## Projects

Making and compiling a project runs the `ekos` command (see [Commands](#commands) for how the binary is found).

### `ekos.Project`

One EKOS project.

```python
shop = ekos.Project.add("shop", source="~/src/shop", detect=True)   # in the EKOS home
shop = ekos.Project.init("~/work/shop", detect=True)                # a directory
shop = ekos.Project("shop")                 # one that exists
shop = ekos.Project(path="~/work/shop")

shop.compile()                              # build, recover, resolve, compile, commit
kb = shop.open()                            # read what was compiled
```

`cli` is the `ekos.Cli` to run through; without one, `bin`, `home`, `tenant`,
`env` and `review` make it.

#### `Project`

```python
Project(
    name: str | None = None,
    *,
    path: PathLike | None = None,
    cli: Cli | None = None,
    **cli_options: Any,
)
```

#### `Project.add`

```python
Project.add(
    name: str,
    *,
    source: PathLike | Sequence[PathLike] | Mapping[str, PathLike],
    detect: bool = False,
    cli: Cli | None = None,
    **cli_options: Any,
) -> Project
```

Create a project in the EKOS home (`ekos project add`).

`source` is the directory holding the sources — or, for a project of several inputs,
a mapping of source name to directory. Nothing is written into a source.

#### `Project.init`

```python
Project.init(
    path: PathLike,
    *,
    detect: bool = False,
    force: bool = False,
    cli: Cli | None = None,
    **cli_options: Any,
) -> Project
```

Make a directory a workspace (`ekos init`): `ekos.toml` and `.ekos/` in it.

#### `Project.show`

```python
show() -> JsonDict
```

Where a home project's sources, config and state are (`ekos project show`).

#### `Project.remove`

```python
remove(*, purge: bool = False) -> None
```

Remove a home project. Its data goes to the home's trash unless `purge`.

#### `Project.run`

```python
run(*path: str, **options: Any) -> Result
```

Run any `ekos` command against this project (see `ekos.Cli.run`).

shop.run("export", "ossie", status="all", out="model.yaml")
shop.run("semantics", "list", json=True).data

#### `Project.start`

```python
start(*path: str, **options: Any) -> subprocess.Popen[str]
```

Start a command that keeps running against this project (see `ekos.Cli.start`).

server = shop.start("mcp", "serve", arguments={"tcp": "127.0.0.1:7331"})

#### `Project.build`

```python
build(
    *,
    source: str | Sequence[str] | None = None,
    check: bool = True,
    echo: bool = False,
) -> Stage
```

Observe the sources (`ekos build`); `source` limits it to the named ones.

#### `Project.recover`

```python
recover(*, parallel: bool = False, check: bool = True, echo: bool = False) -> Stage
```

Run the knowledge-recovery passes (`ekos recover`).

#### `Project.resolve`

```python
resolve(*, force: bool = False, check: bool = True, echo: bool = False) -> Stage
```

Resolve identities across sources (`ekos resolve`).

#### `Project.compile_stage`

```python
compile_stage(*, check: bool = True, echo: bool = False) -> Stage
```

The semantic compiler alone (`ekos compile`); `compile` is the whole run.

#### `Project.commit`

```python
commit(*, yes: bool = False, check: bool = True, echo: bool = False) -> Stage
```

Write the compiled model to the ledger (`ekos commit`).

#### `Project.compile`

```python
compile(*, check: bool = True, echo: bool = False) -> CompileRun
```

The whole pipeline in order: build, recover, resolve, compile, commit.

It stops at the first stage that fails and raises `ekos.CommandError`; with
`check=False` the `CompileRun` is returned instead, its `failed` naming the
stage. No stage calls a model unless the project's `ekos.toml` configures one.

#### `Project.status`

```python
status() -> JsonDict
```

Counts, the store, and whether the sources changed (`ekos status --json`).

#### `Project.doctor`

```python
doctor() -> JsonDict
```

The environment and configuration checks (`ekos doctor --json`).

#### `Project.coverage`

```python
coverage() -> JsonDict
```

Which input kinds compiled into objects, and which produced nothing.

#### `Project.freshness`

```python
freshness() -> JsonDict
```

Which source files changed since the ledger was committed.

#### `Project.sources`

```python
sources() -> list[JsonDict]
```

The project's named inputs (`ekos source list --json`).

#### `Project.add_source`

```python
add_source(name: str, path: PathLike, *, kind: str | None = None) -> None
```

Add a directory to the project under a name (`ekos source add`).

#### `Project.remove_source`

```python
remove_source(name: str) -> None
```

Take a named input out of the project (`ekos source remove`).

#### `Project.open`

```python
open(*, read_scope: JsonDict | None = None) -> _embedded.Knowledge
```

The compiled ledger, read in this process (`ekos.open`).

#### `Project.list`

```python
Project.list(*, cli: Cli | None = None, **cli_options: Any) -> list[JsonDict]
```

The projects in the EKOS home (`ekos project list --json`).

### `ekos.CompileRun`

A run of the pipeline: the stages that ran, in order. It stops at the first failure.

| Field | Type |
|---|---|
| `stages` | `list[Stage]` |

| Property | Type | |
|---|---|---|
| `ok` | `bool` | Whether every stage ran and succeeded. |
| `failed` | `Stage \| None` | The stage that failed, or `None`. |
| `seconds` | `float` | The time the stages took, added up. |
| `warnings` | `int` | The warnings of every stage, added up. |
| `model_calls` | `int` | The model calls of every stage, added up. |

### `ekos.Stage`

One pipeline stage as it ran. `events` is its run log (RFC 0220), one dict per line.

| Field | Type |
|---|---|
| `name` | `str` |
| `returncode` | `int` |
| `seconds` | `float` |
| `stdout` | `str` |
| `stderr` | `str` |
| `events` | `list[JsonDict]` |

| Property | Type | |
|---|---|---|
| `ok` | `bool` | Whether the stage exited with 0. |
| `warnings` | `int` | How many warnings the stage reported. |
| `model_calls` | `int` | How many times the stage called a model (0 for a deterministic compile). |

## Commands

Every command of the `ekos` binary, built from the binary's own catalogue (`ekos commands --json`) and started without a shell.

### `ekos.Cli`

The `ekos` command, called from Python.

```python
cli = ekos.Cli()
cli.run("project", "add", name="shop", source="~/src/shop", detect=True)
cli.run("project", "list", json=True).data
```

`bin` is the binary (see `find_binary`), `home` and `tenant` are `--home` and
`--tenant` for every command, `env` is added to this process's environment. Commands
that record a human decision (class `review`) are refused unless `review=True`: set it
when a person runs the script and means to decide.

| Property | Type | |
|---|---|---|
| `version` | `str` | The binary's version. |

#### `Cli`

```python
Cli(
    *,
    bin: PathLike | None = None,
    home: PathLike | None = None,
    tenant: str | None = None,
    env: Mapping[str, str] | None = None,
    review: bool = False,
)
```

#### `Cli.commands`

```python
commands() -> list[Command]
```

Every command the binary has.

#### `Cli.command`

```python
command(*path: str) -> Command
```

One command by its path: `cli.command("project", "add")`.

#### `Cli.argv`

```python
argv(
    *path: str,
    arguments: Mapping[str, Any] | None = None,
    _project: str | None = None,
    **named: Any,
) -> list[str]
```

The full command line `run` would start, without starting it.

#### `Cli.run`

```python
run(
    *path: str,
    arguments: Mapping[str, Any] | None = None,
    check: bool = True,
    timeout: float | None = None,
    cwd: PathLike | None = None,
    echo: bool = False,
    env: Mapping[str, str] | None = None,
    _project: str | None = None,
    **named: Any,
) -> Result
```

Run one command and wait for it.

The words are the command's path; its arguments are keywords named by their catalogue
id (`arguments=` takes the same as a dict, for an id that collides with an option
here). A flag takes a bool, a repeatable argument a list. A non-zero exit raises
`CommandError` unless `check=False`. `echo=True` lets the command write to
this process's terminal instead of capturing its output.

#### `Cli.start`

```python
start(
    *path: str,
    arguments: Mapping[str, Any] | None = None,
    cwd: PathLike | None = None,
    env: Mapping[str, str] | None = None,
    _project: str | None = None,
    **popen: Any,
) -> subprocess.Popen[str]
```

Start a command that keeps running (`mcp serve`, `console run`) and return it.

The command's own arguments go in `arguments=`; other keywords go to
`subprocess.Popen` (`stdin=`, `stdout=` …). Stopping it is the caller's job.

### `ekos.Result`

What a command did. `data` is its output parsed, when it was run with `json=True`.

| Field | Type |
|---|---|
| `argv` | `list[str]` |
| `returncode` | `int` |
| `stdout` | `str` |
| `stderr` | `str` |
| `seconds` | `float` |
| `data` | `Any` |

| Property | Type | |
|---|---|---|
| `ok` | `bool` | Whether the command exited with 0. |

### `ekos.Command`

One command: its path (`("project", "add")`), what running it means, its arguments.

`access` is the catalogue class: `read`, `write`, `review`, `admin`, `external`
or `local`. `metered` says the command may call the configured model.

| Field | Type |
|---|---|
| `path` | `tuple[str, ...]` |
| `about` | `str` |
| `access` | `str` |
| `metered` | `bool` |
| `arguments` | `tuple[Argument, ...]` |

| Property | Type | |
|---|---|---|
| `name` | `str` | The path as one text: `"project add"`. |

### `ekos.Argument`

One argument of a command, as the binary describes it.

| Field | Type |
|---|---|
| `id` | `str` |
| `long` | `str \| None` |
| `index` | `int \| None` |
| `kind` | `str` |
| `multiple` | `bool` |
| `required` | `bool` |
| `possible` | `tuple[str, ...]` |
| `default` | `tuple[str, ...]` |
| `value_name` | `str \| None` |
| `help` | `str` |

### `ekos.find_binary`

```python
find_binary(explicit: PathLike | None = None) -> str
```

The `ekos` binary: `explicit`, then `EKOS_BIN`, then the one installed beside this
interpreter (where `ekos-bin` puts it), then `PATH`.

### `ekos.build_argv`

```python
build_argv(command: Command, arguments: Mapping[str, Any]) -> list[str]
```

The words after `ekos` for `command` with `arguments`.

Options are written `--long=value` and positionals after `--`, so no value can pose as
an option. Raises `CommandError` naming what is wrong.

## asyncio

`ekos.aio` has the same calls as coroutines. Each runs on a worker thread, so the event loop is not blocked; `.sync` is the blocking object underneath.

### `ekos.aio.AsyncKnowledge`

`ekos.Knowledge` with awaitable reads. `sync` is the handle underneath.

#### `AsyncKnowledge.status`

```python
async def status() -> Status
```

`Knowledge.status` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.refresh`

```python
async def refresh() -> bool
```

`Knowledge.refresh` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.search`

```python
async def search(
    query: str,
    *,
    mode: str = 'lexical',
    limit: int = 20,
    embedding: Sequence[float] | None = None,
) -> list[Hit]
```

`Knowledge.search` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.ekl`

```python
async def ekl(query: str) -> list[JsonDict]
```

`Knowledge.ekl` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.query`

```python
async def query(question: str) -> Answer
```

`Knowledge.query` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.retrieve`

```python
async def retrieve(question: str) -> JsonDict
```

`Knowledge.retrieve` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.get`

```python
async def get(object_id: str) -> ObjectState | None
```

`Knowledge.get` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.facts`

```python
async def facts(object_id: str) -> list[Fact]
```

`Knowledge.facts` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.history`

```python
async def history(object_id: str) -> list[Object]
```

`Knowledge.history` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.audit_trail`

```python
async def audit_trail(object_id: str) -> list[JsonDict]
```

`Knowledge.audit_trail` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.neighborhood`

```python
async def neighborhood(
    object_id: str,
    *,
    depth: int = 1,
    max_objects: int | None = None,
) -> Graph
```

`Knowledge.neighborhood` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.dependents`

```python
async def dependents(object_id: str) -> list[Neighbor]
```

`Knowledge.dependents` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.dependencies`

```python
async def dependencies(object_id: str) -> list[Neighbor]
```

`Knowledge.dependencies` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.impact`

```python
async def impact(
    object_id: str,
    *,
    direction: str = 'dependents',
    hops: int = 5,
    kinds: Sequence[str] | None = None,
) -> list[ImpactHop]
```

`Knowledge.impact` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.graph`

```python
async def graph(**options: Any) -> JsonDict
```

`Knowledge.graph` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.rdf`

```python
async def rdf(**options: Any) -> RdfExport
```

`Knowledge.rdf` as a coroutine: the same arguments and result.

#### `AsyncKnowledge.diff`

```python
async def diff(since: Timestamp, until: Timestamp | None = None) -> Diff
```

`Knowledge.diff` as a coroutine: the same arguments and result.

### `ekos.aio.AsyncCli`

`ekos.Cli` with awaitable runs: each command runs on a worker thread.

#### `AsyncCli`

```python
AsyncCli(cli: _cli.Cli | None = None, **cli_options: Any)
```

`Cli.__init__` as a coroutine: the same arguments and result.

#### `AsyncCli.commands`

```python
async def commands() -> list[Command]
```

`Cli.commands` as a coroutine: the same arguments and result.

#### `AsyncCli.run`

```python
async def run(*path: str, **options: Any) -> Result
```

`Cli.run` as a coroutine: the same arguments and result.

### `ekos.aio.AsyncProject`

`ekos.Project` with awaitable methods. `sync` is the project underneath.

#### `AsyncProject.add`

```python
async def AsyncProject.add(name: str, **options: Any) -> AsyncProject
```

`Project.add` as a coroutine: the same arguments and result.

#### `AsyncProject.init`

```python
async def AsyncProject.init(path: PathLike, **options: Any) -> AsyncProject
```

`Project.init` as a coroutine: the same arguments and result.

#### `AsyncProject.run`

```python
async def run(*path: str, **options: Any) -> Result
```

`Project.run` as a coroutine: the same arguments and result.

#### `AsyncProject.compile`

```python
async def compile(*, check: bool = True, echo: bool = False) -> CompileRun
```

`Project.compile` as a coroutine: the same arguments and result.

#### `AsyncProject.stage`

```python
async def stage(name: str, **options: Any) -> Stage
```

One stage by name: `build`, `recover`, `resolve`, `compile` or `commit`.

#### `AsyncProject.status`

```python
async def status() -> JsonDict
```

`Project.status` as a coroutine: the same arguments and result.

#### `AsyncProject.doctor`

```python
async def doctor() -> JsonDict
```

`Project.doctor` as a coroutine: the same arguments and result.

#### `AsyncProject.open`

```python
async def open(*, read_scope: JsonDict | None = None) -> AsyncKnowledge
```

`Project.open` as a coroutine: the same arguments and result.

### `ekos.aio.open`

```python
async def open(
    path: str | os.PathLike[str] | None = None,
    *,
    project: str | None = None,
    tenant: str | None = None,
    home: str | os.PathLike[str] | None = None,
    read_scope: JsonDict | None = None,
) -> AsyncKnowledge
```

`ekos.open` without blocking the event loop (an open reads the store's index).

## Result types

What the reads return.

### `ekos.Status`

How much the ledger holds and where it is.

| Field | Type |
|---|---|
| `entries` | `int` |
| `objects` | `int` |
| `relationships` | `int` |
| `ledger_path` | `str` |

### `ekos.Hit`

One search result. `Knowledge.get(hit.id)` gives the object and its evidence.

| Field | Type |
|---|---|
| `id` | `str` |
| `name` | `str` |

### `ekos.Evidence`

Where a conclusion came from: a place in a source, and the text found there.

| Field | Type |
|---|---|
| `id` | `str` |
| `path` | `str \| None` |
| `line` | `int \| None` |
| `column` | `int \| None` |
| `fragment` | `str` |
| `confidence` | `float` |
| `created_at` | `str` |

### `ekos.Object`

One compiled object. `evidence_ids` name the evidence it was derived from.

| Field | Type |
|---|---|
| `id` | `str` |
| `name` | `str` |
| `kind` | `str` |
| `properties` | `JsonDict` |
| `evidence_ids` | `list[str]` |
| `created_at` | `str` |

### `ekos.Relationship`

A directed, typed edge between two objects.

| Field | Type |
|---|---|
| `id` | `str` |
| `kind` | `str` |
| `from_id` | `str` |
| `to_id` | `str` |
| `properties` | `JsonDict` |
| `evidence_ids` | `list[str]` |
| `created_at` | `str` |
| `valid_from` | `str \| None` |
| `valid_until` | `str \| None` |

### `ekos.ObjectState`

An object with its direct relationships and the evidence behind it.

`evidence` is always a list. An empty one means the ledger holds no evidence for the
object, which is worth knowing, not a detail to skip. `open_conflicts` lists the places
where sources disagree about this object and nobody has decided.

| Field | Type |
|---|---|
| `object` | `Object` |
| `relationships` | `list[Relationship]` |
| `evidence` | `list[Evidence]` |
| `open_conflicts` | `list[JsonDict]` |

### `ekos.Fact`

One attribute of an object and its compiled value.

| Field | Type |
|---|---|
| `attribute` | `str` |
| `value` | `Any` |

### `ekos.Graph`

Objects and the relationships between them. `truncated` when a limit cut it short.

| Field | Type |
|---|---|
| `objects` | `list[Object]` |
| `relationships` | `list[Relationship]` |
| `truncated` | `bool` |

### `ekos.Neighbor`

An object one relationship away, with the relationship that links it.

| Field | Type |
|---|---|
| `id` | `str` |
| `name` | `str \| None` |
| `kind` | `str \| None` |
| `relationship` | `str` |
| `status` | `Any` |
| `properties` | `JsonDict` |

### `ekos.ImpactHop`

An object reached while tracing impact: how many hops away, and through what.

| Field | Type |
|---|---|
| `hop` | `int` |
| `id` | `str` |
| `name` | `str` |
| `kind` | `str` |
| `via` | `str` |

### `ekos.ClaimEvidence`

The evidence a claim rests on: the evidence record's id and where it points.

| Field | Type |
|---|---|
| `id` | `str` |
| `location` | `str` |
| `extracted_by` | `str` |

### `ekos.Claim`

One statement of a compiled answer.

`evidence` is always a list; empty means the claim has no evidence record. `disputed`
means sources disagree about this attribute and nobody has decided: `value` is then only
the side EKOS kept, and `conflicts` names the open conflicts. `weak` marks a partial
match, a candidate rather than support for the question's premise.

| Field | Type |
|---|---|
| `text` | `str` |
| `value` | `Any` |
| `entity` | `str \| None` |
| `attribute` | `str \| None` |
| `confidence` | `float` |
| `evidence` | `list[ClaimEvidence]` |
| `disputed` | `bool` |
| `conflicts` | `list[str]` |
| `weak` | `bool` |

### `ekos.Answer`

A compiled answer: claims read from the ledger. No model is called to make it.

| Field | Type |
|---|---|
| `claims` | `list[Claim]` |
| `diagnostics` | `list[JsonDict]` |

### `ekos.Change`

Something written to the ledger in a time window: an object or a relationship.

| Field | Type |
|---|---|
| `entity` | `str` |
| `id` | `str` |
| `name` | `str \| None` |
| `kind` | `str \| None` |
| `from_id` | `str \| None` |
| `to_id` | `str \| None` |

### `ekos.RdfExport`

Part of the ledger as RDF text (`ekos export rdf`'s mapping).

`text` is the dataset in `format`. `objects_matched` is how many objects the request
selected and `objects` how many were written; `truncated` says the answer was cut at
`max_objects`. `pending_review_omitted` counts what was left out because claims were not
asked for.

| Field | Type |
|---|---|
| `format` | `str` |
| `text` | `str` |
| `objects` | `int` |
| `objects_matched` | `int` |
| `relationships` | `int` |
| `evidence` | `int` |
| `quads` | `int` |
| `truncated` | `bool` |
| `pending_review_omitted` | `int` |

### `ekos.Diff`

What changed between two times. `changed` lists at most 200 of `changed_total`.

| Field | Type |
|---|---|
| `since` | `str` |
| `until` | `str` |
| `changed_total` | `int` |
| `changed` | `list[Change]` |
| `unchanged` | `int` |

## Errors

| Exception | Raised when |
|---|---|
| `ekos.EkosError` | the base of every error below |
| `ekos.LedgerError` | the path, its `ekos.toml` or its store cannot be opened or read |
| `ekos.QueryError` | an argument is wrong: a malformed id, an EKL query that does not parse, a bound exceeded |
| `ekos.NotFound` | a well-formed id names nothing (a `QueryError`; `Knowledge.get` returns `None` instead) |
| `ekos.NotSupported` | this kind of store or this read scope cannot serve the call, or a human decision was asked for without `review=True` |
| `ekos.CommandError` | a command could not be built, or ran and failed |
| `ekos.BinaryNotFound` | there is no `ekos` binary to run |
