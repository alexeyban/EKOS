"""SPARQL over a workspace's ledger, and the ledger as an RDF file (RFC 0270).

* `GET /workspaces/{id}/sparql?query=…`
* `POST /workspaces/{id}/sparql` with the query as the body (`application/sparql-query`)
* `GET /workspaces/{id}/rdf?format=nquads|trig|turtle|jsonld[&include=…]` — the whole export
  (`ekos export rdf`) as a file to save: what the graph page's RDF link downloads.

A query is answered by the MCP tool `ekos_sparql` of the workspace's server, through the
caller's scoped client: the server keeps the export loaded in memory between queries (it is
rebuilt when the ledger changes — the first query after that waits for it), and a reader who
sees part of a workspace queries that part. Read-only: the engine parses the text as a query, so
an update is a syntax error (400 here), and it has no network client. The answer's format
follows `Accept`: SPARQL results JSON by default, XML, CSV or TSV for `SELECT` / `ASK`; Turtle or
N-Triples for `CONSTRUCT` / `DESCRIBE`.

The answer is capped (`max_rows`, default 10 000 — the header `X-Ekos-Truncated: true` says when
it was cut) and the query is stopped after `timeout` seconds. The file route runs the CLI, which
is not given a read scope here, so it is not offered to a reader who sees part of a workspace.
"""

from __future__ import annotations

import json
import re
from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Query, Request, Response

from .. import models, readproc
from ..authz import allow
from ..deps import mcp_for_workspace, require_workspace
from ..mcp_client import McpToolError, ScopedMcp
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST

router = APIRouter(prefix="/workspaces/{workspace_id}", tags=["rdf"])

# `Accept` media type → (`ekos sparql --format`, the response's content type).
_RESULTS_JSON = "application/sparql-results+json"
_FORMATS = {
    _RESULTS_JSON: ("json", _RESULTS_JSON),
    "application/json": ("json", _RESULTS_JSON),
    "application/sparql-results+xml": ("xml", "application/sparql-results+xml"),
    "text/csv": ("csv", "text/csv; charset=utf-8"),
    "text/tab-separated-values": ("tsv", "text/tab-separated-values; charset=utf-8"),
    "text/turtle": ("turtle", "text/turtle; charset=utf-8"),
    "application/n-triples": ("ntriples", "application/n-triples"),
}
_DEFAULT = _FORMATS[_RESULTS_JSON]
_BIG = 32 << 20
SPARQL_MAX_QUERY = 20_000
_INCLUDE = "^(provenance|claims|claims,provenance|none)$"
# What `ekos_sparql` says when the request, not the server, is at fault.
_CALLER_ERRORS = (
    "not a SPARQL query",
    "the query failed",
    "the query was stopped after",
    "answer is written as",
    "is not an RFC 3339 time",
    "unknown graph",
)


def _format(accept: str | None) -> tuple[str, str]:
    """The first media type of `Accept` this endpoint can write; JSON results otherwise."""
    for part in (accept or "").split(","):
        found = _FORMATS.get(part.split(";")[0].strip().lower())
        if found:
            return found
    return _DEFAULT


def _result_text(answer: dict[str, Any]) -> str:
    """The body of an `ekos_sparql` answer: the result document for JSON, else its text."""
    if "results" in answer:
        return json.dumps(answer["results"], ensure_ascii=False, separators=(",", ":"))
    return str(answer.get("text", ""))


async def _answer(
    request: Request,
    mcp: ScopedMcp,
    query: str,
    include: str | None,
    as_of: str | None,
    max_rows: int,
    seconds: int,
) -> Response:
    if not query.strip() or len(query) > SPARQL_MAX_QUERY:
        raise HTTPException(status_code=400, detail="sparql: the query is empty or too long")
    fmt, content_type = _format(request.headers.get("accept"))
    args: dict[str, Any] = {
        "query": query,
        "format": fmt,
        "max_rows": max_rows,
        "timeout": seconds,
    }
    if include:
        args["include"] = include.split(",")
    if as_of:
        args["as_of"] = as_of
    try:
        answer = await mcp.call_tool("ekos_sparql", args)
    except McpToolError as exc:
        said = str(exc)
        status = 400 if any(marker in said for marker in _CALLER_ERRORS) else 502
        raise HTTPException(status_code=status, detail=said) from exc
    if not isinstance(answer, dict):
        raise HTTPException(status_code=502, detail="unexpected answer from `ekos_sparql`")
    # A graph answer is Turtle or N-Triples whatever was asked for: say what was written.
    written = answer.get("format", fmt)
    if written != fmt:
        content_type = next((ct for name, ct in _FORMATS.values() if name == written), content_type)
    cut = "true" if answer.get("truncated") else "false"
    return Response(
        content=_result_text(answer),
        media_type=content_type,
        headers={"X-Ekos-Truncated": cut},
    )


_SCOPED_READ = [Depends(allow("read", scoped=True))]
_ERRORS: dict[int | str, dict[str, Any]] = {400: BAD_REQUEST, 502: BAD_GATEWAY}


@router.get("/sparql", dependencies=_SCOPED_READ, responses=_ERRORS)
async def sparql_get(
    request: Request,
    mcp: ScopedMcp = Depends(mcp_for_workspace),
    query: str = Query(min_length=1, max_length=SPARQL_MAX_QUERY),
    include: str | None = Query(default=None, pattern=_INCLUDE),
    as_of: str | None = Query(default=None, max_length=40),
    max_rows: int = Query(default=10_000, ge=1, le=100_000),
    seconds: int = Query(default=30, ge=1, le=300, alias="timeout"),
) -> Response:
    """The answer to `query`, in the format `Accept` names."""
    return await _answer(request, mcp, query, include, as_of, max_rows, seconds)


@router.post("/sparql", dependencies=_SCOPED_READ, responses=_ERRORS)
async def sparql_post(
    request: Request,
    mcp: ScopedMcp = Depends(mcp_for_workspace),
    include: str | None = Query(default=None, pattern=_INCLUDE),
    as_of: str | None = Query(default=None, max_length=40),
    max_rows: int = Query(default=10_000, ge=1, le=100_000),
    seconds: int = Query(default=30, ge=1, le=300, alias="timeout"),
) -> Response:
    """The answer to the query in the request body (`Content-Type: application/sparql-query`)."""
    body = await request.body()
    if len(body) > 4 * SPARQL_MAX_QUERY:
        raise HTTPException(status_code=400, detail="sparql: the query is too long")
    try:
        query = body.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise HTTPException(status_code=400, detail="sparql: the query is not UTF-8") from exc
    return await _answer(request, mcp, query, include, as_of, max_rows, seconds)


# `format` → (file extension, content type) of an export.
_EXPORTS = {
    "nquads": ("nq", "application/n-quads"),
    "trig": ("trig", "application/trig"),
    "turtle": ("ttl", "text/turtle; charset=utf-8"),
    "jsonld": ("jsonld", "application/ld+json"),
}
_EXPORT_LIMIT = 256 << 20
_FILE_NAME = re.compile(r"[^A-Za-z0-9._-]")


@router.get("/rdf", dependencies=[Depends(allow("read"))], responses={502: BAD_GATEWAY})
async def rdf_export(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    format: str = Query(default="nquads", pattern="^(nquads|trig|turtle|jsonld)$"),
    include: str = Query(
        default="provenance", pattern="^(provenance|claims|claims,provenance|none)$"
    ),
) -> Response:
    """The ledger as an RDF 1.1 dataset, as a file (`ekos export rdf`). Without `claims` in
    `include`, nothing pending review is in it. An export larger than 256 MB is refused: run
    `ekos export rdf --out` on the machine instead."""
    extension, content_type = _EXPORTS[format]
    argv = ["export", "rdf", "--format", format, "--include", include]
    try:
        text = await readproc.read_text(
            settings.ekos_bin, ws.path, argv, max_output=_EXPORT_LIMIT, time_limit=300.0
        )
    except readproc.ReadProcError as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from exc
    name = _FILE_NAME.sub("_", ws.id) or "ledger"
    return Response(
        content=text,
        media_type=content_type,
        headers={"Content-Disposition": f'attachment; filename="{name}.{extension}"'},
    )
