"""OpenLineage in (RFC 0317 §5, P6.16).

* `POST /api/openlineage/{tenant}/{project}` — another tool posts run events (one object or a list).
  The caller needs the `operate` right on the project; an API token of class write has it. Rate
  limited per caller; a body of at most 1 MiB. Runs `ekos import openlineage`, which redacts every
  event and keeps only names and counts. 404 for a project that does not exist or that the caller
  has no role in, as everywhere.
* `GET /api/workspaces/{id}/catalog/openlineage` — the runs, each dataset with the asset it matched
  or its external asset, what was dropped, and how many imported edges they add.

Imported edges are proposals: they never replace a compiled edge. MCP never writes them.
"""

from __future__ import annotations

import json

from fastapi import APIRouter, Depends, HTTPException, Request

from .. import authz, models, openlineage_ingest, readproc, semantics_write
from ..auth import Principal
from ..authz import allow
from ..deps import require_workspace
from ..home_projects import workspace_id_for
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST, CONFLICT, NOT_FOUND

router = APIRouter(tags=["openlineage"])


@router.post(
    "/openlineage/{tenant_id}/{project}",
    responses={
        400: BAD_REQUEST,
        403: {"description": "The caller may not write to this project"},
        404: NOT_FOUND,
        409: CONFLICT,
        413: {"description": "The body is larger than 1 MiB"},
        429: {"description": "Too many posts in the last minute"},
    },
)
async def openlineage_post(
    tenant_id: str,
    project: str,
    request: Request,
    principal: Principal = Depends(authz.authenticated),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{events, refused, runs, runs_written, unchanged, datasets, dropped}` from the import."""
    ws = authz.workspace_for(principal, workspace_id_for(tenant_id, project))
    if ws.tenant_id != tenant_id:
        raise HTTPException(status_code=404, detail=f"unknown workspace {project!r}")
    if not authz.authorize(principal, "operate", ws.tenant_id, ws.id):
        raise HTTPException(status_code=403, detail="posting lineage needs the right to operate")
    if not openlineage_ingest.LIMITER.allow(f"{principal.kind}:{principal.subject}"):
        raise HTTPException(status_code=429, detail="too many OpenLineage posts; try in a minute")
    raw = await request.body()
    if len(raw) > openlineage_ingest.MAX_BODY:
        raise HTTPException(status_code=413, detail="the body is larger than 1 MiB")
    try:
        events = openlineage_ingest.events_of(json.loads(raw))
    except (ValueError, UnicodeDecodeError) as exc:
        raise HTTPException(status_code=400, detail=f"not OpenLineage events: {exc}") from exc
    try:
        return await openlineage_ingest.ingest(settings.ekos_bin, ws.path, events)
    except semantics_write.LedgerBusy as exc:
        raise HTTPException(
            status_code=409, detail=f"the workspace is busy (a run holds the ledger): {exc}"
        ) from exc
    except semantics_write.CliFailed as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc


@router.get(
    "/workspaces/{workspace_id}/catalog/openlineage",
    dependencies=[Depends(allow("read"))],
    responses={502: BAD_GATEWAY},
)
async def openlineage_runs(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{total, runs, imported_edges, external_assets, note}`."""
    try:
        out = await readproc.read_json(
            settings.ekos_bin, ws.path, ["govern", "openlineage", "--json"], time_limit=120.0
        )
    except readproc.ReadProcError as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from exc
    if not isinstance(out, dict):
        raise HTTPException(status_code=502, detail="unexpected output from `ekos govern`")
    return out
