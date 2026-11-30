"""SPARQL over a workspace's ledger, and the ledger as an RDF file (RFC 0270 R2, R3).

* `GET /workspaces/{id}/sparql?query=…`
* `POST /workspaces/{id}/sparql` with the query as the body (`application/sparql-query`)

Both run `ekos sparql`, which loads what `ekos export rdf` writes into memory and answers with
Oxigraph's engine. Read-only: the CLI parses the text as a query, so an update is a syntax error
(400 here), and the engine has no network client. The answer's format follows `Accept`: SPARQL
results JSON by default, XML, CSV or TSV for `SELECT` / `ASK`; Turtle or N-Triples for
`CONSTRUCT` / `DESCRIBE`.

* `GET /workspaces/{id}/rdf?format=nquads|trig|turtle|jsonld[&include=…]` — the whole export
  (`ekos export rdf`) as a file to save: what the graph page's RDF link downloads.

The answer is capped (`max_rows`, default 10 000 — the header `X-Ekos-Truncated: true` says when
it was cut) and the query is stopped after `timeout` seconds. Not served to a reader who sees
only part of a workspace: the CLI is not run under a read scope here, so the routes are not
marked `scoped` (`ekos sparql --read-scope` does that on the command line).
"""

from __future__ import annotations

import re

from fastapi import APIRouter, Depends, HTTPException, Query, Request, Response

from .. import models, readproc
from ..authz import allow
from ..deps import require_workspace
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
# What `ekos sparql` says when the request, not the server, is at fault.
_CALLER_ERRORS = (
    "not a SPARQL query",
    "the query failed",
    "the query was stopped after",
    "answer is written as",
    "answer is a graph",
)


def _format(accept: str | None) -> tuple[str, str]:
    """The first media type of `Accept` this endpoint can write; JSON results otherwise."""
    for part in (accept or "").split(","):
        found = _FORMATS.get(part.split(";")[0].strip().lower())
        if found:
            return found
    return _DEFAULT


async def _answer(
    request: Request,
    settings: Settings,
    ws: models.Workspace,
    query: str,
    include: str | None,
    as_of: str | None,
    max_rows: int,
    seconds: int,
) -> Response:
    fmt, content_type = _format(request.headers.get("accept"))
    argv = ["sparql", "--format", fmt, "--max-rows", str(max_rows), "--timeout", str(seconds)]
    if include:
        argv += ["--include", include]
    if as_of:
        argv += ["--as-of", as_of]
    argv += ["--", query]
    try:
        text, notes = await readproc.read_text_and_notes(
            settings.ekos_bin, ws.path, argv, max_output=_BIG, time_limit=seconds + 60.0
        )
    except readproc.ReadProcError as exc:
        said = str(exc)
        if said.startswith(("sparql:", "disallowed argument")):
            raise HTTPException(status_code=400, detail=said) from exc
        if any(marker in said for marker in _CALLER_ERRORS):
            raise HTTPException(status_code=400, detail=said) from exc
        raise HTTPException(status_code=502, detail=said) from exc
    cut = "true" if "--max-rows" in notes else "false"
    return Response(content=text, media_type=content_type, headers={"X-Ekos-Truncated": cut})


@router.get(
    "/sparql", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def sparql_get(
    request: Request,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    query: str = Query(min_length=1, max_length=readproc.SPARQL_MAX_QUERY),
    include: str | None = Query(default=None, max_length=20),
    as_of: str | None = Query(default=None, max_length=40),
    max_rows: int = Query(default=10_000, ge=1, le=100_000),
    seconds: int = Query(default=30, ge=1, le=300, alias="timeout"),
) -> Response:
    """The answer to `query`, in the format `Accept` names."""
    return await _answer(request, settings, ws, query, include, as_of, max_rows, seconds)


@router.post(
    "/sparql", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def sparql_post(
    request: Request,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    include: str | None = Query(default=None, max_length=20),
    as_of: str | None = Query(default=None, max_length=40),
    max_rows: int = Query(default=10_000, ge=1, le=100_000),
    seconds: int = Query(default=30, ge=1, le=300, alias="timeout"),
) -> Response:
    """The answer to the query in the request body (`Content-Type: application/sparql-query`)."""
    body = await request.body()
    if len(body) > 4 * readproc.SPARQL_MAX_QUERY:
        raise HTTPException(status_code=400, detail="sparql: the query is too long")
    try:
        query = body.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise HTTPException(status_code=400, detail="sparql: the query is not UTF-8") from exc
    return await _answer(request, settings, ws, query, include, as_of, max_rows, seconds)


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
