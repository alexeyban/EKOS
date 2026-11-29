#!/usr/bin/env python3
"""Write docs/python-api.md: every public class, method and function of the `ekos` package.

The reference is made from the package's own source — signatures and docstrings, read with
`ast` — so it cannot describe something the code does not have, and it needs neither the built
wheel nor an import of the package.

    scripts/python-api-doc.py            write docs/python-api.md
    scripts/python-api-doc.py --check    exit 1 when the file is not what would be written

Standard library only.
"""

from __future__ import annotations

import ast
import re
import sys
import textwrap
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
PACKAGE = REPO / "python" / "ekos"
OUT = REPO / "docs" / "python-api.md"

INTRO = """\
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
"""

# (heading, lead, module file, the names to document in order — None: every public name)
SECTIONS = [
    (
        "Opening a ledger",
        "Reading happens inside your process, in the native engine. It cannot change a ledger.",
        "_embedded.py",
        ["open", "Knowledge", "KnowledgeAt"],
    ),
    (
        "Projects",
        "Making and compiling a project runs the `ekos` command "
        "(see [Commands](#commands) for how the binary is found).",
        "_project.py",
        ["Project", "CompileRun", "Stage"],
    ),
    (
        "Commands",
        "Every command of the `ekos` binary, built from the binary's own catalogue "
        "(`ekos commands --json`) and started without a shell.",
        "_cli.py",
        ["Cli", "Result", "Command", "Argument", "find_binary", "build_argv"],
    ),
    (
        "asyncio",
        "`ekos.aio` has the same calls as coroutines. Each runs on a worker thread, so the event "
        "loop is not blocked; `.sync` is the blocking object underneath.",
        "aio.py",
        None,
    ),
    (
        "Result types",
        "What the reads return.",
        "_types.py",
        None,
    ),
]

Function = ast.FunctionDef | ast.AsyncFunctionDef

ERRORS = """\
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

"""

ASYNC_OF = {
    "AsyncKnowledge": "Knowledge",
    "AsyncCli": "Cli",
    "AsyncProject": "Project",
}
PREFIX = {"aio.py": "ekos.aio."}
SKIPPED = {"from_json", "to_dict"}
# The classes a caller constructs; the others are returned by a function or a method.
CONSTRUCTED = {"Cli", "Project", "AsyncCli"}
ROLE = re.compile(r":(?:class|meth|func|mod|exc):`~?([^`]+)`")
INDENTED = re.compile(r"^(?: {4}|\t)")


def prose(docstring: str | None) -> str:
    """A docstring as Markdown: roles and double backticks become code, indented blocks fenced."""
    if not docstring:
        return ""
    text = ROLE.sub(r"`\1`", textwrap.dedent(docstring)).replace("``", "`")
    out: list[str] = []
    block: list[str] = []

    def flush() -> None:
        while block and not block[-1].strip():
            block.pop()
        if block:
            code = textwrap.dedent("\n".join(block)).splitlines()
            out.extend(["", "```python", *code, "```", ""])
            block.clear()

    for line in text.splitlines():
        if INDENTED.match(line) or (block and not line.strip()):
            block.append(line)
        else:
            flush()
            out.append(line)
    flush()
    return "\n".join(out).strip() + "\n"


def parameter(arg: ast.arg, default: ast.expr | None, star: str = "") -> str:
    text = star + arg.arg
    if arg.annotation is not None:
        text += f": {ast.unparse(arg.annotation)}"
    if default is not None:
        text += (
            f" = {ast.unparse(default)}"
            if arg.annotation is not None
            else f"={ast.unparse(default)}"
        )
    return text


def parameters(args: ast.arguments) -> list[str]:
    """One text per parameter, without `self` / `cls`, written as the source writes them."""
    positional = [*args.posonlyargs, *args.args]
    defaults = [None] * (len(positional) - len(args.defaults)) + list(args.defaults)
    out = [parameter(a, d) for a, d in zip(positional, defaults)]
    if out and out[0] in ("self", "cls"):
        out = out[1:]
    if args.vararg is not None:
        out.append(parameter(args.vararg, None, "*"))
    elif args.kwonlyargs:
        out.append("*")
    out += [parameter(a, d) for a, d in zip(args.kwonlyargs, args.kw_defaults)]
    if args.kwarg is not None:
        out.append(parameter(args.kwarg, None, "**"))
    return out


def signature(node: ast.FunctionDef | ast.AsyncFunctionDef, owner: str | None) -> str:
    parts = parameters(node.args)
    decorators = {ast.unparse(d) for d in node.decorator_list}
    returns = f" -> {ast.unparse(node.returns)}" if node.returns else ""
    name = node.name
    if name == "__init__" and owner:
        name, returns = owner, ""
    elif owner and "classmethod" in decorators:
        name = f"{owner}.{name}"
    keyword = "async def " if isinstance(node, ast.AsyncFunctionDef) else ""
    line = f"{keyword}{name}({', '.join(parts)}){returns}"
    if len(line) <= 96:
        return line
    return f"{keyword}{name}(\n" + "".join(f"    {p},\n" for p in parts) + f"){returns}"


def is_property(node: ast.FunctionDef | ast.AsyncFunctionDef) -> bool:
    return any(ast.unparse(d) == "property" for d in node.decorator_list)


def fields(node: ast.ClassDef) -> list[tuple[str, str]]:
    return [
        (item.target.id, ast.unparse(item.annotation))
        for item in node.body
        if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name)
    ]


def render_function(
    node: ast.FunctionDef | ast.AsyncFunctionDef, owner: str | None, fallback: str = ""
) -> list[str]:
    text = prose(ast.get_docstring(node)) or fallback
    return ["```python", signature(node, owner), "```", "", text]


def escaped(kind: str) -> str:
    """A type for a table cell: `|` would end the cell."""
    return kind.replace("|", chr(92) + "|")


def field_table(node: ast.ClassDef) -> list[str]:
    listed = fields(node)
    if not listed:
        return []
    rows = [f"| `{name}` | `{escaped(kind)}` |" for name, kind in listed]
    return ["| Field | Type |", "|---|---|", *rows, ""]


def property_table(properties: list[Function]) -> list[str]:
    if not properties:
        return []
    out = ["| Property | Type | |", "|---|---|---|"]
    for item in properties:
        kind = ast.unparse(item.returns) if item.returns else ""
        about = " ".join((ast.get_docstring(item) or "").split()).replace("``", "`")
        out.append(f"| `{item.name}` | `{escaped(kind)}` | {about} |")
    return [*out, ""]


def documented(item: Function, owner: str) -> bool:
    """A method that gets its own entry: public, not a property, a constructor people call."""
    if item.name == "__init__":
        return owner in CONSTRUCTED
    return not item.name.startswith("_") and item.name not in SKIPPED and not is_property(item)


def render_class(node: ast.ClassDef, prefix: str) -> list[str]:
    functions = [n for n in node.body if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef))]
    out = [f"### `{prefix}{node.name}`", "", prose(ast.get_docstring(node))]
    out += field_table(node)
    out += property_table([f for f in functions if is_property(f)])
    sync = ASYNC_OF.get(node.name)
    for item in functions:
        if not documented(item, node.name):
            continue
        label = node.name if item.name == "__init__" else f"{node.name}.{item.name}"
        fallback = (
            f"`{sync}.{item.name}` as a coroutine: the same arguments and result.\n" if sync else ""
        )
        out += [f"#### `{label}`", "", *render_function(item, node.name, fallback)]
    return out


def render_module(file: str, names: list[str] | None) -> list[str]:
    tree = ast.parse((PACKAGE / file).read_text(encoding="utf-8"))
    nodes = {
        n.name: n
        for n in tree.body
        if isinstance(n, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef))
        and not n.name.startswith("_")
    }
    prefix = PREFIX.get(file, "ekos.")
    out: list[str] = []
    for name in names or list(nodes):
        node = nodes[name]
        if isinstance(node, ast.ClassDef):
            if node.bases and ast.unparse(node.bases[0]).endswith("EkosError"):
                continue
            out += render_class(node, prefix)
        else:
            out += [f"### `{prefix}{name}`", "", *render_function(node, None)]
    return out


def render() -> str:
    out = [INTRO]
    for heading, lead, file, names in SECTIONS:
        out += [f"## {heading}", "", lead, "", *render_module(file, names)]
    out.append(ERRORS)
    text = "\n".join(out)
    return re.sub(r"\n{3,}", "\n\n", text).rstrip() + "\n"


def main() -> int:
    text = render()
    if "--check" in sys.argv[1:]:
        if not OUT.is_file() or OUT.read_text(encoding="utf-8") != text:
            print("docs/python-api.md is stale: run scripts/python-api-doc.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text, encoding="utf-8")
    print(f"wrote {OUT.relative_to(REPO)} ({len(text.splitlines())} lines)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
