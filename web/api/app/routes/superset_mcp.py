"""EKOS RFC 0319 §4.6 (P7.12): Superset's MCP tools behind the gateway — what is offered for a
project, and the owner's switch for the write tools (S7: off by default)."""

from __future__ import annotations

from fastapi import APIRouter, Depends
from pydantic import BaseModel

from .. import authz, models, superset_mcp
from ..auth import Principal
from ..authz import allow, require_workspace
from ..settings import Settings, get_settings

router = APIRouter(prefix="/workspaces/{workspace_id}/superset-mcp", tags=["superset-mcp"])
_READER = allow("read")
_ADMIN = allow("admin")


class SwitchIn(BaseModel):
    writes: bool


def _state(ws: models.Workspace, settings: Settings) -> dict:
    return {
        "configured": bool(settings.superset_mcp_url and settings.superset_mcp_secret),
        "writes": ws.superset_writes,
        "prefix": superset_mcp.PREFIX,
        "read_tools": sorted(superset_mcp.READ_TOOLS),
        "write_tools": sorted(superset_mcp.WRITE_TOOLS),
        "query_tools": sorted(superset_mcp.QUERY_TOOLS),
        "queries_per_day": settings.superset_mcp_queries_per_day,
    }


@router.get("")
async def superset_mcp_state(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    _: Principal = Depends(_READER),
) -> dict:
    """Whether Superset's MCP tools are offered here, which are reads and writes, and the switch."""
    return _state(ws, settings)


@router.put("")
async def superset_mcp_switch(
    body: SwitchIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_ADMIN),
) -> dict:
    """Turn Superset's MCP write tools on or off for this project (its owner: the admin right)."""
    with models.session() as s:
        row = s.get(models.Workspace, ws.id)
        assert row is not None  # require_workspace found it
        row.superset_writes = body.writes
        s.add(row)
        s.commit()
        s.refresh(row)
    authz.audit(
        principal,
        f"superset mcp writes {'on' if body.writes else 'off'}",
        "allowed",
        tenant_id=ws.tenant_id,
        workspace_id=ws.id,
    )
    return _state(row, settings)
