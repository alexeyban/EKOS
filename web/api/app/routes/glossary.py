"""The business glossary (RFC 0316 §2, console P6.12).

Reads, `read` role:

* `GET /workspaces/{id}/glossary` — every term with its status (`ekos govern term list --json`,
  filtered by domain and status);
* `GET /workspaces/{id}/glossary/term?key=<domain>/<name>` — one term: definition, links, what
  changed since it was approved, who may decide it, what a change affects, its versions;
* `GET /workspaces/{id}/glossary/proposals` — drafts from business meanings (RFC 0170);
* `GET /workspaces/{id}/glossary/domains` — the domains a term can belong to.

Writes run the CLI under the signed-in person's identity:

* `POST /workspaces/{id}/glossary/term` (`operate`) — a draft, or a new version of a term;
* `POST /workspaces/{id}/glossary/term/approve|deprecate` (`review`) — human-only; the CLI lets
  only the term's owner or an owner of its domain decide, and a token principal never has `review`.

Nothing here goes through MCP. Like the catalog, none of it is marked `scoped`.
"""

from __future__ import annotations

import re

from fastapi import APIRouter, Depends, HTTPException, Query
from pydantic import BaseModel, Field

from .. import glossary_write, models, readproc, semantics_write
from ..auth import Principal
from ..authz import allow
from ..deps import require_workspace
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST, CONFLICT

router = APIRouter(prefix="/workspaces/{workspace_id}/glossary", tags=["glossary"])

_OPERATOR = allow("operate")
_REVIEWER = allow("review")
STATUSES = ("draft", "approved", "changed", "deprecated")
_DOMAIN = re.compile(r"^[A-Za-z0-9_.@:/ -]{1,120}$")
_BIG = 32 << 20


async def _read(settings: Settings, ws: models.Workspace, argv: list[str], limit: float) -> dict:
    try:
        out = await readproc.read_json(
            settings.ekos_bin, ws.path, argv, max_output=_BIG, time_limit=limit
        )
    except readproc.ReadProcError as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from exc
    if not isinstance(out, dict):
        raise HTTPException(status_code=502, detail="unexpected output from `ekos govern`")
    return out


@router.get(
    "", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def glossary(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    domain: str | None = Query(default=None, max_length=120),
    status: str | None = Query(default=None, max_length=20),
) -> dict:
    """`{total, terms: [{term, domain, name, status, definition, synonyms, owner, links, …}]}`."""
    argv = ["govern", "term", "list", "--json"]
    if domain:
        if not _DOMAIN.match(domain):
            raise HTTPException(
                status_code=400, detail="domain: letters, digits, `_ . @ : / -`, spaces"
            )
        argv += ["--domain", domain]
    if status:
        if status not in STATUSES:
            raise HTTPException(status_code=400, detail=f"status: one of {', '.join(STATUSES)}")
        argv += ["--status", status]
    return await _read(settings, ws, argv, 120.0)


@router.get(
    "/term", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def glossary_term(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    key: str = Query(max_length=330),
) -> dict:
    """One term's page."""
    try:
        key = glossary_write.check_key(key)
    except semantics_write.ReviewError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return await _read(settings, ws, ["govern", "term", "show", "--json", "--", key], 120.0)


@router.get("/proposals", dependencies=[Depends(allow("read"))], responses={502: BAD_GATEWAY})
async def glossary_proposals(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{semantics, proposals: [{name, definition, source, links, status, existing?}]}`. Reads every
    object, so a large ledger takes longer than the other reads."""
    return await _read(settings, ws, ["govern", "term", "propose", "--json"], 300.0)


@router.get("/domains", dependencies=[Depends(allow("read"))], responses={502: BAD_GATEWAY})
async def glossary_domains(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """The domains (`ekos govern domain list --json`)."""
    return await _read(settings, ws, ["govern", "domain", "list", "--json"], 120.0)


class TermIn(BaseModel):
    key: str = Field(max_length=330)
    definition: str | None = Field(default=None, max_length=2000)
    synonyms: list[str] = Field(default_factory=list, max_length=50)
    parent: str | None = Field(default=None, max_length=330)
    owner: str | None = Field(default=None, max_length=200)
    links: list[str] = Field(default_factory=list, max_length=50)
    from_concept: str | None = Field(default=None, max_length=36)
    # Token or local mode only: who acts (recorded as `token:<name>` / `local:<name>`).
    reviewer: str | None = Field(default=None, max_length=80)


class DecisionIn(BaseModel):
    key: str = Field(max_length=330)
    reviewer: str | None = Field(default=None, max_length=80)


async def _write(settings: Settings, ws: models.Workspace, argv: list[str], who: str) -> dict:
    try:
        message = await semantics_write.review(settings.ekos_bin, ws.path, argv)
    except semantics_write.LedgerBusy as exc:
        raise HTTPException(
            status_code=409, detail=f"the workspace is busy (a run holds the ledger): {exc}"
        ) from exc
    except semantics_write.CliFailed as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return {"ok": True, "by": who, "message": message}


@router.post("/term", responses={400: BAD_REQUEST, 409: CONFLICT, 502: BAD_GATEWAY})
async def glossary_term_add(
    body: TermIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_OPERATOR),
) -> dict:
    """A draft term or a new version — `ekos govern term add … -- <domain>/<name>`."""
    try:
        who = semantics_write.reviewer_for(principal, settings.signs_in, body.reviewer)
        argv = glossary_write.add_argv(
            body.key,
            who,
            definition=body.definition,
            synonyms=body.synonyms,
            parent=body.parent,
            owner=body.owner,
            links=body.links,
            from_concept=body.from_concept,
        )
    except semantics_write.ReviewError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return await _write(settings, ws, argv, who)


async def _decide(
    action: glossary_write.Decision,
    body: DecisionIn,
    ws: models.Workspace,
    settings: Settings,
    principal: Principal,
) -> dict:
    try:
        who = semantics_write.reviewer_for(principal, settings.signs_in, body.reviewer)
        argv = glossary_write.decide_argv(action, body.key, who)
    except semantics_write.ReviewError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return await _write(settings, ws, argv, who)


@router.post("/term/approve", responses={400: BAD_REQUEST, 409: CONFLICT, 502: BAD_GATEWAY})
async def glossary_term_approve(
    body: DecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Approve a term as it is now — human-only, its owner or a domain owner."""
    return await _decide("approve", body, ws, settings, principal)


@router.post("/term/deprecate", responses={400: BAD_REQUEST, 409: CONFLICT, 502: BAD_GATEWAY})
async def glossary_term_deprecate(
    body: DecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Deprecate a term — human-only, its owner or a domain owner."""
    return await _decide("deprecate", body, ws, settings, principal)
