"""Workspace pages declared by extensions (RFC 0198).

`GET /extensions` the pages the console's binary declares (any signed-in person).
`GET /workspaces/{id}/extensions/{ext}/{page}/{panel}` one panel's data: its read command, run in
the workspace, with the page selections it declares as query parameters (RFC 0207). Actions are
not here: a page's buttons go through `POST /workspaces/{id}/cli`, with the command's own class,
role and confirmation (RFC 0186).
"""

from __future__ import annotations

import time
from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Request

from .. import authz, catalogue, extensions, models, readproc
from ..authz import allow
from ..deps import require_workspace
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, NOT_FOUND, UNPROCESSABLE

router = APIRouter(tags=["extensions"])

_BIG = 16 << 20


@router.get("/extensions", dependencies=[Depends(authz.authenticated)])
async def list_pages(settings: Settings = Depends(get_settings)) -> dict[str, Any]:
    """Every extension page, with its panels and actions."""
    spec = await extensions.load(settings.ekos_bin)
    return {"pages": extensions.pages(spec)}


@router.get(
    "/workspaces/{workspace_id}/extensions/{ext}/{page_id}/{panel_id}",
    dependencies=[Depends(allow("read"))],
    responses={404: NOT_FOUND, 422: UNPROCESSABLE, 502: BAD_GATEWAY},
)
async def panel_data(
    ext: str,
    page_id: str,
    panel_id: str,
    request: Request,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> Any:
    """The JSON the panel's command prints in this workspace."""
    spec = await extensions.load(settings.ekos_bin)
    panel = extensions.find_panel(spec, ext, page_id, panel_id)
    if panel is None:
        raise HTTPException(status_code=404, detail=f"no panel {ext}/{page_id}/{panel_id}")
    cat = await catalogue.load(settings.ekos_bin)
    selections = {k: v for k, v in request.query_params.items()}
    try:
        argv = extensions.panel_argv(cat, panel, selections)
    except extensions.SelectionError as exc:
        raise HTTPException(status_code=422, detail=str(exc)) from exc
    except extensions.PanelError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    try:
        return await readproc.read_checked_json(settings.ekos_bin, ws.path, argv, max_output=_BIG)
    except readproc.ReadProcError as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from exc


# RFC 0320 §4.1: health answers per (workspace, argv), kept a minute so the menu does not run every
# check on each page load.
_HEALTH_TTL = 60.0
_health: dict[tuple[str, tuple[str, ...]], tuple[float, bool, str]] = {}


async def _healthy(settings: Settings, ws: models.Workspace, argv: list[str]) -> tuple[bool, str]:
    key = (ws.id, tuple(argv))
    hit = _health.get(key)
    if hit is not None and time.monotonic() - hit[0] < _HEALTH_TTL:
        return hit[1], hit[2]
    try:
        out = await readproc.read_checked_json(settings.ekos_bin, ws.path, argv, max_output=1 << 20)
        ok = isinstance(out, dict) and out.get("ok") is True
        reason = str(out.get("reason", "")) if isinstance(out, dict) else "no answer"
    except readproc.ReadProcError as exc:
        ok, reason = False, str(exc)
    _health[key] = (time.monotonic(), ok, reason)
    return ok, reason


@router.get(
    "/workspaces/{workspace_id}/modules",
    dependencies=[Depends(allow("read"))],
)
async def modules(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict[str, Any]:
    """RFC 0320 §4.1 (P7.13): each extension page with its module and whether it is shown — a
    page with a health check is shown only when the check answers `ok` in this workspace."""
    spec = await extensions.load(settings.ekos_bin)
    cat = await catalogue.load(settings.ekos_bin)
    out = []
    for page in extensions.pages(spec):
        shown, reason = True, ""
        try:
            argv = extensions.health_argv(cat, page)
        except extensions.PanelError as exc:
            argv, shown, reason = None, False, str(exc)
        if argv is not None:
            shown, reason = await _healthy(settings, ws, argv)
        out.append(
            {
                "extension": page["extension"],
                "id": page["id"],
                "title": page["title"],
                "module": page.get("module") or "",
                "shown": shown,
                "reason": reason,
            }
        )
    return {"modules": [{"id": m, "label": label} for m, label in extensions.MODULES], "pages": out}
