"""Read-only subprocess seam (RFC 0129 §5).

R2 / R5 / R6 are CLI-only — the MCP tools expose leaner payloads — so the dashboard has to shell
out for them. It does **not** need the Phase 3 job runner (queue, per-workspace mutex,
cancellation, SSE, write-role gate): these three verbs are read-only, idempotent, and safe to run
concurrently.

The allowlist is a fixed set of exact argv shapes. There is no code path that runs an
arbitrary command.
"""

from __future__ import annotations

import asyncio
import json
import re
from pathlib import Path
from typing import Any

from . import _proc, envs, home

_MAX_OUTPUT = 1 << 20  # 1 MiB
_TIMEOUT = 20.0

# Each entry: an exact argv prefix (before `--workspace`/`cwd` handling) mapped to the set of
# `--flag value` options that may follow it. Nothing else is runnable — there is no code path
# that accepts an arbitrary command.
_ALLOWED: dict[tuple[str, ...], frozenset[str]] = {
    ("status", "--json"): frozenset(),
    ("doctor", "--json"): frozenset(),
    ("ledger", "timeline", "--json"): frozenset({"--bucket", "--since"}),
    ("config", "validate", "--json"): frozenset({"--file"}),
    ("config", "preview-scan", "--json"): frozenset({"--max-files"}),
    # RFC 0170 business semantics — reads only (the CLI opens the ledger read-only for these).
    ("semantics", "list", "--json"): frozenset({"--kind", "--status"}),
    ("semantics", "gaps", "--json"): frozenset(),
    ("export", "linkml", "--json"): frozenset({"--status"}),
    # The same schema as YAML text, for the console's editor (`read_text`).
    ("export", "linkml", "--yaml"): frozenset({"--status"}),
    # RFC 0245: the Apache Ossie model, as JSON for the viewer and as YAML for download.
    ("export", "ossie", "--json"): frozenset({"--status"}),
    ("export", "ossie", "--yaml"): frozenset({"--status"}),
    # RFC 0270: the ledger as an RDF file; the route checks both values against fixed lists.
    ("export", "rdf"): frozenset({"--format", "--include"}),
    # RFC 0172 conflicting evidence — read only.
    ("conflicts", "list", "--json"): frozenset({"--status", "--type"}),
    # RFC 0247 annotations, read only; the route checks `--target` (an entity id or `project`).
    ("annotate", "list", "--json"): frozenset({"--target"}),
    # RFC 0233 the integrity index the last commit wrote — one fixed argv, read only.
    ("check", "refs", "--from-index", "--format", "json", "--reachability"): frozenset(),
    # RFC 0213 review and the workflow bar — read only.
    ("review", "list", "--json"): frozenset(),
    ("workflow", "status", "--json"): frozenset(),
    # RFC 0223 a project's sources and databases (names and variable names only).
    ("source", "list", "--json"): frozenset(),
    ("database", "list", "--json"): frozenset(),
    # RFC 0253 people as a source: the inbox and the testimonies, read only. The longer
    # `testimony list` shape comes first: shapes are matched in order.
    ("inbox", "list", "--json"): frozenset({"--status"}),
    ("testimony", "list", "--json", "--all"): frozenset({"--about", "--author"}),
    ("testimony", "list", "--json"): frozenset({"--about", "--author"}),
    # RFC 0254 open questions: the ranked list and each person's digest.
    ("questions", "list", "--json"): frozenset(
        {"--status", "--type", "--table", "--addressee", "--limit"}
    ),
    ("questions", "digest", "--json"): frozenset(),
    # RFC 0256: who reads and writes each table, and the findings.
    ("interaction", "matrix", "--json"): frozenset({"--table", "--actor"}),
    ("interaction", "findings", "--json"): frozenset(),
    # RFC 0257 transformations as a chain of steps — reads only. The route checks `--object`
    # (an id) and `--expand` (`all` or statement numbers). The longer `list` shape comes first.
    ("transformation", "list", "--json", "--all"): frozenset({"--filter", "--limit"}),
    ("transformation", "list", "--json"): frozenset({"--filter", "--limit"}),
    ("transformation", "graph", "--json"): frozenset({"--object", "--expand"}),
}

# RFC 0213: `review show <subject> --json [--undecided] [--changed] [--limit <n>]` (`--changed`:
# RFC 0260 X4, only what changed since the sign-off) — the subject is one of a
# fixed set, the limit digits only.
REVIEW_SUBJECTS = ("scope", "pii", "conflicts", "identity", "write-behaviour", "glossary")
_DIGITS = re.compile(r"^[0-9]{1,6}$")


def _check_review_show(extra: list[str]) -> None:
    if not extra or extra[0] not in REVIEW_SUBJECTS:
        raise ReadProcError(f"unknown review subject {extra[:1]!r}")
    rest = extra[1:]
    if rest[:1] != ["--json"]:
        raise ReadProcError("review show needs --json")
    i = 1
    while i < len(rest):
        if rest[i] in ("--undecided", "--changed"):
            i += 1
        elif rest[i] == "--limit" and i + 1 < len(rest) and _DIGITS.match(rest[i + 1]):
            i += 2
        else:
            raise ReadProcError(f"disallowed argument {rest[i]!r}")


# Shapes that end in exactly one positional argument, which must match the pattern. The only one
# is an item id — a UUID, never a name, so nothing user-typed reaches the argv beyond 36 hex/dash
# characters.
_UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
# RFC 0252: `profile show --json <table>` — a table name (optionally `schema.table`) of letters,
# digits and `_ $ #`, never a path or a flag.
_TABLE = re.compile(r"^[A-Za-z_][A-Za-z0-9_$#]{0,127}(\.[A-Za-z_][A-Za-z0-9_$#]{0,127})?$")
_POSITIONAL: dict[tuple[str, ...], re.Pattern[str]] = {
    ("semantics", "show", "--json"): _UUID,
    ("profile", "show", "--json"): _TABLE,
}

# RFC 0254: `questions show --json [--reveal] <id>` — the id hex (a question's UUID or the first
# characters of one), `--reveal` the only option. Revealing runs one aggregate on the live
# source for the person reading; its answer is shown, never stored.
_QUESTION_ID = re.compile(r"^[0-9a-f][0-9a-f-]{3,35}$")


def _check_questions_show(extra: list[str]) -> None:
    if extra[:1] != ["--json"]:
        raise ReadProcError("questions show needs --json")
    rest = extra[1:]
    if rest[:1] == ["--reveal"]:
        rest = rest[1:]
    if len(rest) != 1 or not _QUESTION_ID.match(rest[0]):
        raise ReadProcError(f"disallowed arguments {extra!r}")


class ReadProcError(RuntimeError):
    pass


# RFC 0270 R2: `sparql --format <f> --max-rows <n> --timeout <s> [--include <graphs>]
# [--as-of <time>] -- <query>`. The query is the one thing a caller wrote; it comes after `--`, so
# the CLI cannot read it as an option, and the CLI parses it as a query and nothing else.
SPARQL_FORMATS = ("json", "xml", "csv", "tsv", "turtle", "ntriples")
SPARQL_INCLUDES = ("provenance", "claims", "claims,provenance", "none")
SPARQL_MAX_QUERY = 20_000
_RFC3339 = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?(Z|[+-]\d{2}:\d{2})$")


def _check_sparql(extra: list[str]) -> None:
    if len(extra) < 2 or extra[-2] != "--" or "--" in extra[:-2]:
        raise ReadProcError("sparql: the query must be the one argument after `--`")
    query = extra[-1]
    if not query.strip() or len(query) > SPARQL_MAX_QUERY or "\x00" in query:
        raise ReadProcError("sparql: the query is empty, too long or holds a NUL")
    flags = extra[:-2]
    if len(flags) % 2 or flags[:6:2] != ["--format", "--max-rows", "--timeout"]:
        raise ReadProcError(f"disallowed arguments {flags!r}")
    checks = {
        "--format": lambda v: v in SPARQL_FORMATS,
        "--max-rows": lambda v: bool(_DIGITS.match(v)),
        "--timeout": lambda v: bool(_DIGITS.match(v)) and int(v) > 0,
        "--include": lambda v: v in SPARQL_INCLUDES,
        "--as-of": lambda v: bool(_RFC3339.match(v)),
    }
    seen: set[str] = set()
    for flag, value in zip(flags[::2], flags[1::2], strict=True):
        if flag not in checks or flag in seen or not checks[flag](value):
            raise ReadProcError(f"disallowed argument {flag!r} {value!r}")
        seen.add(flag)


def _check_allowed(argv: list[str]) -> None:
    if argv[:1] == ["sparql"]:
        _check_sparql(argv[1:])
        return
    if argv[:2] == ["review", "show"]:
        _check_review_show(argv[2:])
        return
    if argv[:2] == ["questions", "show"]:
        _check_questions_show(argv[2:])
        return
    for prefix, pattern in _POSITIONAL.items():
        if tuple(argv[: len(prefix)]) == prefix:
            _check_one_positional(argv[len(prefix) :], pattern)
            return
    for prefix, allowed_flags in _ALLOWED.items():
        if tuple(argv[: len(prefix)]) == prefix:
            _check_flag_pairs(argv[len(prefix) :], allowed_flags)
            return
    raise ReadProcError(f"argv not on the read-only allowlist: {argv}")


def _check_one_positional(extra: list[str], pattern: re.Pattern[str]) -> None:
    if len(extra) != 1 or not pattern.match(extra[0]):
        raise ReadProcError(f"disallowed arguments {extra!r}")


def _check_flag_pairs(extra: list[str], allowed_flags: frozenset[str]) -> None:
    """`extra` is `<flag> <value>` pairs, each flag one of `allowed_flags`."""
    for flag in extra[::2]:  # every other item is the flag's value
        if flag not in allowed_flags:
            raise ReadProcError(f"disallowed argument {flag!r}")


async def read_text(
    ekos_bin: str,
    workspace_path: str,
    argv: list[str],
    *,
    max_output: int = _MAX_OUTPUT,
    time_limit: float = _TIMEOUT,
) -> str:
    """[`read_json`] for a command whose output is text. `--yaml` is a console-side marker on the
    allowlist only; it is stripped before the CLI runs (YAML is `export linkml`'s and
    `export ossie`'s default)."""
    text, _notes = await read_text_and_notes(
        ekos_bin, workspace_path, argv, max_output=max_output, time_limit=time_limit
    )
    return text


async def read_text_and_notes(
    ekos_bin: str,
    workspace_path: str,
    argv: list[str],
    *,
    max_output: int = _MAX_OUTPUT,
    time_limit: float = _TIMEOUT,
) -> tuple[str, str]:
    """[`read_text`], with what the command wrote to standard error beside its output (the
    first 2000 characters): `ekos sparql` says there when it cut an answer."""
    _check_allowed(argv)
    argv = [a for a in argv if a != "--yaml"]
    root = Path(workspace_path).resolve()
    if not root.is_dir():
        raise ReadProcError(f"workspace path is not a directory: {root}")
    cmd, cwd = home.command(ekos_bin, str(root), argv)
    proc = await _proc.spawn(cmd, cwd=cwd, env=envs.for_path(str(root)))
    # A query is long and is the caller's own text: an error names the command only.
    shown = "sparql" if argv[:1] == ["sparql"] else " ".join(argv)
    try:
        stdout, stderr = await asyncio.wait_for(proc.communicate(), timeout=time_limit)
    except TimeoutError:
        proc.kill()
        await proc.wait()
        raise ReadProcError(f"`ekos {shown}` timed out after {time_limit}s") from None
    if proc.returncode != 0:
        tail = stderr[:500].decode(errors="replace")
        raise ReadProcError(f"`ekos {shown}` exited {proc.returncode}: {tail}")
    if len(stdout) > max_output:
        raise ReadProcError(f"output exceeded {max_output} bytes")
    return stdout.decode(errors="replace"), stderr[:2000].decode(errors="replace")


async def read_json(
    ekos_bin: str,
    workspace_path: str,
    argv: list[str],
    *,
    max_output: int = _MAX_OUTPUT,
    time_limit: float = _TIMEOUT,
) -> Any:
    """Run `<ekos_bin> <argv...>` in the workspace directory and parse stdout as JSON.

    `status` / `doctor` / `ledger timeline` take the workspace from the working directory (they
    have no `--workspace` flag — that is a `mcp serve` argument), so the subprocess is launched
    with `cwd` set to the resolved workspace root. `argv` must match one of the three allowlisted
    shapes; the caller has already confirmed `workspace_path` is a registered workspace root.
    """
    _check_allowed(argv)
    return await _run_json(
        ekos_bin, workspace_path, argv, max_output=max_output, time_limit=time_limit
    )


async def read_checked_json(
    ekos_bin: str, workspace_path: str, argv: list[str], *, max_output: int = _MAX_OUTPUT
) -> Any:
    """[`read_json`] for an argv the caller has checked another way: an extension panel's
    command, which `extensions.panel_argv` accepts only when the catalogue says it is a read
    command with fixed flags (RFC 0198). Never call it with anything a request supplied."""
    return await _run_json(ekos_bin, workspace_path, argv, max_output=max_output)


async def _run_json(
    ekos_bin: str,
    workspace_path: str,
    argv: list[str],
    *,
    max_output: int,
    time_limit: float = _TIMEOUT,
) -> Any:
    root = Path(workspace_path).resolve()
    if not root.is_dir():
        raise ReadProcError(f"workspace path is not a directory: {root}")

    cmd, cwd = home.command(ekos_bin, str(root), argv)
    proc = await _proc.spawn(cmd, cwd=cwd, env=envs.for_path(str(root)))
    try:
        stdout, _stderr = await asyncio.wait_for(proc.communicate(), timeout=time_limit)
    except TimeoutError:
        proc.kill()
        await proc.wait()
        raise ReadProcError(f"`ekos {' '.join(argv)}` timed out after {time_limit}s") from None

    if proc.returncode != 0:
        tail = _stderr[:500].decode(errors="replace")
        raise ReadProcError(f"`ekos {' '.join(argv)}` exited {proc.returncode}: {tail}")
    if len(stdout) > max_output:
        raise ReadProcError(f"output exceeded {max_output} bytes")
    try:
        return json.loads(stdout)
    except json.JSONDecodeError as exc:
        raise ReadProcError(f"output was not JSON: {exc}") from exc
