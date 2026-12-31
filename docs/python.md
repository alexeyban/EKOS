# EKOS for Python

`ekos` is an embedded knowledge engine for Python: it opens a compiled, evidence-backed EKOS
knowledge ledger and reads it inside your process. There is no server to start and no Rust
toolchain to install.

```bash
pip install ekos
```

Every class and function is listed in the [API reference](python-api.md).

Python 3.10 or newer, on Linux (x86_64 and aarch64, glibc 2.28+ or musl), macOS (Apple silicon
and Intel) and Windows x86_64. The wheel has no dependencies.

**Status: provisional (RFC 0269).** The reads below are stable enough to use; names may still
change until the remote mode lands.

The package has two halves:

- **Reading** (`ekos.open`) happens inside your process, in the native engine. It cannot add to,
  change or delete from a ledger.
- **Everything else the `ekos` command does** — add a project, compile it, export, check — is
  `ekos.Project` and `ekos.Cli`, which run the `ekos` binary for you. See
  [Compile and run commands](#compile-and-run-commands). This half is new in 1.7.0.

## From nothing to a first answer

```bash
pip install ekos
# the ekos command, which the package runs to compile — see the README for Windows and installers
curl -fsSL https://raw.githubusercontent.com/alexeyban/EKOS/main/install.sh | sh
```

```python
import ekos

shop = ekos.Project.add("shop", source="~/src/shop", detect=True)   # nothing is written into ~/src/shop
shop.compile()                               # build, recover, resolve, compile, commit

kb = shop.open()                             # read-only, in this process
for hit in kb.search("orders"):
    state = kb.get(hit.id)
    print(state.object.kind, state.object.name)
    for evidence in state.evidence:          # where EKOS read it
        print("   ", evidence.path, evidence.line, evidence.fragment)
```

The same from a shell, if you prefer it there:

```bash
cd your-repo
ekos init --detect && ekos build && ekos recover && ekos resolve && ekos compile && ekos commit
```

and then `ekos.open("your-repo")`.

## Open a ledger

```python
import ekos

kb = ekos.open("~/work/shop")                    # a workspace: the directory with `.ekos/`
kb = ekos.open(project="shop")                   # a project in the EKOS home, as `ekos --project shop`
kb = ekos.open(project="erp", tenant="acme")     # home: `home=`, then EKOS_HOME, then ~/.ekos
```

- An open never creates anything. A place with no compiled ledger raises `ekos.LedgerError`.
- A handle is a **snapshot** of the ledger at the moment it was opened. `kb.refresh()` folds in
  what another process has committed since and returns whether anything changed. Reads never
  refresh on their own, so two reads in a row agree.
- One handle serves one call at a time; a second thread waits. The interpreter lock is released
  while a call runs. Separate handles on the same ledger are independent.
- A ledger kept in SQLite (a workspace from before the fact engine) is refused with
  `ekos.NotSupported`: convert it once with `ekos ledger migrate --v3`. A project that reads from
  a distributed cluster is refused the same way.
- If the search index was written by another EKOS version, the open emits a `UserWarning`;
  search still works, over the older text.

## Read

```python
kb.status()                                   # Status(entries, objects, relationships, ledger_path)

hits = kb.search("payment status", limit=10)  # [Hit(id, name)], best first
state = kb.get(hits[0].id)                    # ObjectState, or None for an unknown id
state.object.kind, state.object.properties
state.relationships                           # [Relationship(kind, from_id, to_id, ...)]
state.evidence                                # [Evidence(path, line, fragment, confidence)]
state.open_conflicts                          # where sources disagree and nobody has decided

kb.facts(id)                                  # [Fact(attribute, value)]
kb.history(id)                                # every version, oldest first
kb.audit_trail(id)                            # every write: run, stage, source artifact

kb.dependents(id)                             # what points at it, one step away
kb.dependencies(id)                           # what it points at
kb.impact(id, direction="dependents", hops=3) # [ImpactHop(hop, id, name, kind, via)]
kb.neighborhood(id, depth=2)                  # Graph(objects, relationships, truncated)

kb.ekl("FIND Object WHERE kind = 'Table' ORDER BY name")   # [dict], one per row
answer = kb.query("which tables reference customers?")     # no model is called
for claim in answer.claims:
    claim.text, claim.value, claim.confidence
    claim.evidence                            # always a list; empty means no evidence record
    claim.disputed, claim.conflicts           # sources disagree about this attribute
kb.retrieve("...")                            # the same answer with its plan and evidence set

kb.diff("2026-10-01", "2026-11-01")           # Diff(changed_total, changed, unchanged)
kb.at("2026-10-01").get(id)                   # the object as it was, or None
kb.graph(kinds=["Table"], max_nodes=500)      # the compact graph export
kb.rdf(kinds=["Table"], format="trig").text   # from 1.8.0: RDF text (nquads | trig | turtle | jsonld)
```

Every result is a frozen dataclass with `to_dict()`. Times are RFC 3339 strings, a `datetime`
(naive means UTC) or a bare date (midnight UTC).

**Evidence is part of every answer.** `ObjectState.evidence` and `Claim.evidence` are always
lists. An empty list is information — the ledger holds no evidence for that item — and the
types make it hard to overlook.

### Vector and hybrid search

```python
kb.search("customers who churned", mode="hybrid", embedding=vector)
```

`mode="vector"` and `"hybrid"` need the query as a vector, from the same model the ledger's
vector index was built with (`[embeddings]` in `ekos.toml`). The package makes no network call,
so it does not compute one for you. Without an index the vector arm does not run and the
lexical one answers.

### Read scope

```python
kb = ekos.open(path, read_scope={"default": "deny", "rules": [{"effect": "allow", "source": "app"}]})
```

The scope is the `--read-scope` format (RFC 0181). Every read is filtered by it. `status()` and
`audit_trail()` cannot be filtered and raise `ekos.NotSupported` for a restricted reader.

### asyncio

```python
import ekos.aio

kb = await ekos.aio.open("~/work/shop")
status, hits = await asyncio.gather(kb.status(), kb.search("orders"))
```

Each call runs on a worker thread, so the event loop is not blocked. `kb.sync` is the blocking
handle underneath.

## Compile and run commands

`ekos.Project` and `ekos.Cli` run the `ekos` binary, so what they do is what the command does —
the same code, the same files, the same output.

**The binary** is looked for in this order: `bin=` given to `Cli` / `Project`, the variable
`EKOS_BIN`, the `ekos` installed beside your interpreter, then `PATH`. With none,
`ekos.BinaryNotFound` says how to install one. If the binary and the package are different
versions you get a `UserWarning`.

Any install of the `ekos` command works: the installer script, a package, a release archive.
(`ekos-bin`, the same binary as a wheel, is built with every release; it is not on PyPI yet.)

### A project

```python
import ekos

# a project in the EKOS home (~/.ekos, or home=): config and compiled data live there
shop = ekos.Project.add("shop", source="~/src/shop", detect=True)
erp = ekos.Project.add("erp", source={"app": "~/src/erp", "db": "~/src/erp-schema"})

# or a directory workspace: ekos.toml and .ekos/ inside the directory
here = ekos.Project.init("~/work/shop", detect=True)

# one that exists already
shop = ekos.Project("shop")
here = ekos.Project(path="~/work/shop")
```

```python
run = shop.compile()                 # build, recover, resolve, compile, commit, in order
run.ok, run.seconds, run.warnings, run.model_calls
for stage in run.stages:             # Stage: name, returncode, seconds, stdout, stderr, events
    print(stage.name, stage.seconds)

shop.build(); shop.recover(); shop.resolve(); shop.compile_stage(); shop.commit()   # one at a time
shop.compile(echo=True)              # let the command print to your terminal as it goes
```

A stage that fails raises `ekos.CommandError` (with `returncode`, `stderr` and `argv`) and the run
stops there. With `check=False` you get the `CompileRun` back and `run.failed` is the stage.
`stage.events` is the stage's run log, one dict per line; `warnings` and `model_calls` are read
from it. No stage calls a model unless the project's `ekos.toml` configures one.

```python
shop.status()                        # counts, the store, whether the sources changed
shop.doctor()                        # environment and configuration checks
shop.coverage()                      # which input kinds compiled into objects
shop.freshness()                     # source files changed since the commit
shop.sources(); shop.add_source("billing", "~/src/billing"); shop.remove_source("billing")
ekos.Project.list(); shop.show(); shop.remove()       # remove keeps the data in the home's trash
kb = shop.open()                     # the reader, on what was compiled
```

These return the JSON the command prints with `--json`, as dicts.

### Any command

Every command of the binary is reachable. The words are the command's path; its arguments are
keywords:

```python
shop.run("export", "ossie", status="all", out="model.ossie.yaml")
shop.run("docs", "generate", layout="curated", output="doc")
rows = shop.run("semantics", "list", json=True).data        # parsed when json=True
shop.run("check", "refs", check=False).returncode

cli = ekos.Cli()                     # not tied to a project; home=, tenant=, env=, bin=
cli.run("project", "list", json=True).data
cli.run("home", "backup", out="ekos-home.tar.zst")
```

- An argument's keyword is its name in `ekos <command> --help` with `-` written `_`
  (`--dry-run` → `dry_run=True`). A flag takes `True`; a repeatable option takes a list; a
  positional argument is a keyword too (`name="shop"`). `from_=` stands for `--from`.
- An argument that is a file or directory is made absolute against your process's directory
  (and `~` is expanded), so `out="model.yaml"` is written where your script runs. From a shell,
  `ekos --project shop export … --out model.yaml` writes it in the project's source directory.
- `cli.commands()` lists every command with its arguments, read from the binary itself
  (`ekos commands --json`). That list is what command lines are built from, so a command added
  to the binary works here without a new version of the package — and an unknown command or
  argument is an `ekos.CommandError` before anything runs.
- `run` returns a `Result`: `argv`, `returncode`, `stdout`, `stderr`, `seconds`, `data`.
  `timeout=` stops a command that runs too long.
- Options are passed as `--name=value` and positionals after `--`, to `subprocess` as a list.
  There is no shell, so a value is never read as anything but a value.
- A command that serves keeps running; start it with `start`, which returns the
  `subprocess.Popen`:

  ```python
  server = shop.start("mcp", "serve", arguments={"tcp": "127.0.0.1:7331"})
  ...
  server.terminate()
  ```

### Human decisions

Some commands record a person's decision: confirming a definition, resolving a conflict, signing
a review off. They are refused (`ekos.NotSupported`) unless you made the `Cli` or `Project` with
`review=True`:

```python
me = ekos.Project("shop", review=True)
me.run("semantics", "confirm", targets=["order status"])
```

That switch is for a script a person runs and means to decide with. It changes nothing about who
may review: agents (MCP) and API tokens are refused by EKOS itself, and the reading half of this
package has no path to a decision at all.

### asyncio

```python
project = await ekos.aio.AsyncProject.add("shop", source="~/src/shop")
await project.compile()
kb = await project.open()
```

`ekos.aio.AsyncCli(...).run(...)` is the same for any command. Each call runs on a worker thread.

## Recipes: projects and commands

**Recompile only when the sources changed.**

```python
shop = ekos.Project("shop")
if shop.freshness()["status"] != "fresh":
    run = shop.compile()
    print(f"recompiled in {run.seconds} s: {shop.status()['objects']} objects")
```

**A check in CI.** Fail the job when a stage fails, when an input kind compiled into nothing, or
when the integrity check finds a broken reference:

```python
import sys

run = shop.compile(check=False)
if run.failed is not None:
    sys.exit(f"{run.failed.name} failed:\n{run.failed.stderr}")

empty = [row["kind"] for row in shop.coverage()["rows"]
         if row["files_present"] and not row["objects_produced"]]
if empty:
    sys.exit(f"nothing was compiled from: {', '.join(empty)}")

if shop.run("check", "refs", fail_on="error", check=False).returncode != 0:
    sys.exit("broken references: run `ekos check refs`")
```

**Export what was compiled.**

```python
shop.run("export", "ossie", status="all", out="shop.ossie.yaml")     # Apache Ossie model
shop.run("docs", "generate", layout="curated", output="shop-docs")   # README, Architecture, API…
graph = shop.run("graph", "export").stdout                           # the graph as JSON
```

**A project of several repositories.**

```python
erp = ekos.Project.add("erp", source={"app": "~/src/erp", "billing": "~/src/billing"})
erp.compile()
for source in erp.sources():
    print(source["name"], source["path"])
tables = erp.open().ekl("FIND Object WHERE kind = 'Table'")
```

**Every project in the home, compiled at once.**

```python
import asyncio
import ekos, ekos.aio

async def refresh(name: str) -> tuple[str, bool, float]:
    project = ekos.aio.AsyncProject(ekos.Project(name))
    run = await project.compile(check=False)
    return name, run.ok, run.seconds

async def main() -> None:
    names = [entry["project"] for entry in ekos.Project.list()]
    for name, ok, seconds in await asyncio.gather(*(refresh(n) for n in names)):
        print(f"{name:<12} {'ok' if ok else 'FAILED'} {seconds:6.2f} s")

asyncio.run(main())
```

**When a command fails.**

```python
try:
    ekos.Project("missing").compile()
except ekos.CommandError as error:
    print(error.returncode)        # 1
    print(error.argv)              # the command line that ran
    print(error)                   # `ekos build` failed (1): Error: no project "missing" …
```

**Find a command and its arguments.**

```python
for command in ekos.Cli().commands():
    if command.path[0] == "export":
        print(command.name, [argument.id for argument in command.arguments])
# export linkml ['status', 'out', 'name', 'json']
# export ossie ['status', 'out', 'name', 'json', 'database', 'source']
# export dbt-semantic ['out', 'with_time_spine']
```

**Back the home up.**

```python
ekos.Cli().run("home", "backup", out="ekos-home.tar.zst")
```

## Recipes: reading

**What breaks if I change this?**

```python
target = kb.search("customers")[0]
for step in kb.impact(target.id, hops=3):
    print(step.hop, step.kind, step.name, "via", step.via)
```

**Ground a model's prompt in cited facts.** `kb.query` calls no model; it returns claims with the
evidence each rests on. Number them and let the model cite the numbers:

```python
answer = kb.query("which tables reference customers?")
facts = [c for c in answer.claims if not c.weak]
context = "\n".join(
    f"[{n}] {c.text} (source: {c.evidence[0].location if c.evidence else 'none'})"
    + (" [DISPUTED]" if c.disputed else "")
    for n, c in enumerate(facts, 1)
)
```

**Every table with its columns.**

```python
for row in kb.ekl("FIND Object WHERE kind = 'Table' ORDER BY name"):
    table = kb.get(row["id"])
    print(table.object.name, [c["name"] for c in table.object.properties.get("columns", [])])
```

**What changed since last week, and what an object looked like before.**

```python
diff = kb.diff("2026-11-21")
print(diff.changed_total, [c.name for c in diff.changed if c.entity == "Object"][:10])
before = kb.at("2026-11-21").get(object_id)      # None if it did not exist yet
```

**A long-running service.** Open once, keep the handle, and refresh when you want new commits:

```python
kb = ekos.open(project="shop")
...
if kb.refresh():           # another process ran `ekos commit`
    log.info("ledger updated: %s objects", kb.status().objects)
```

## Errors

| Exception | Meaning |
|---|---|
| `ekos.EkosError` | the base of all of them |
| `ekos.LedgerError` | the path, its `ekos.toml` or its store cannot be opened or read |
| `ekos.QueryError` | a wrong argument: a malformed id, an EKL query that does not parse, a bound exceeded |
| `ekos.NotFound` (a `QueryError`) | a well-formed id that names nothing — `get` returns `None` instead |
| `ekos.NotSupported` | this kind of store, or this reader's scope, cannot serve the call; or a human decision asked for without `review=True` |
| `ekos.CommandError` | a command that could not be built (unknown command or argument), or that ran and failed (`returncode`, `stderr`, `argv`) |
| `ekos.BinaryNotFound` | no `ekos` binary to run |

## The same answers as MCP

Each read is the same Rust function the MCP server runs for the tool of the same name
(`kb.search` ↔ `ekos_search`, `kb.get` ↔ `ekos_state`, `kb.source` ↔ `ekos_source`, `kb.impact` ↔ `ekos_impact`, …), in the
crate `ekos-read`. A test compares the two on one ledger, so a program and an agent see the same
thing.

## Not yet

- Connecting to a remote EKOS (`ekos.connect`): RFC 0269 phase 2b.
- Contributing facts from an application: its own RFC. It will be a source that is compiled, not
  a direct append.
