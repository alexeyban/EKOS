"""The governance catalog (RFC 0315 to 0318, console P6.11).

* `GET /workspaces/{id}/catalog` — the catalog home in one read (`ekos govern home --json`):
  assets by type and layer, domains with coverage, quality per domain and the worst tables,
  products, the glossary by status, sensitivity labels by class.
* `GET /workspaces/{id}/catalog/search` — assets, glossary terms and data products ranked together
  (`ekos govern search --json … -- <text>`), with the CLI's filters.
* `GET /workspaces/{id}/catalog/asset?name=<qualified name or id>` — one asset's page
  (`ekos govern asset --json -- <name>`): description, columns, lineage, domain, terms, labels,
  quality, review items, sign-offs and evidence.
* `GET /workspaces/{id}/catalog/lineage?name=…&direction=…&depth=…&level=…` — the asset's lineage
  graph (`ekos govern lineage --json … -- <name>`, RFC 0317 §2), with labels and quality on its
  nodes.

All four are reads. Every filter value is checked against a fixed list or a character pattern
here, and again by `readproc`; the search text and the asset name go after `--`, so they are never
read as a flag. None is marked `scoped`: the catalog reads the review state from a file beside the
ledger, which no read scope covers (the MCP tools are in `SCOPE_REFUSED_TOOLS` for the same reason).
"""

from __future__ import annotations

import re

from fastapi import APIRouter, Depends, HTTPException, Query

from .. import models, readproc
from ..authz import allow
from ..deps import require_workspace
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST

router = APIRouter(prefix="/workspaces/{workspace_id}/catalog", tags=["catalog"])

TYPES = ("system", "table", "view", "column", "routine", "mart", "code", "term", "product")
LAYERS = ("source", "script", "bronze", "silver", "gold", "application", "platform")
QUALITY = ("good", "warning", "failing", "unverified")
STATES = ("draft", "approved", "changed", "deprecated", "proposal", "published")
_NAME = re.compile(r"^[A-Za-z0-9_.@:/ -]{1,120}$")
_TEXT = re.compile(r"^[^\x00-\x1f\x7f]{1,400}$")
_BIG = 32 << 20


async def _read(settings: Settings, ws: models.Workspace, argv: list[str]) -> dict:
    try:
        out = await readproc.read_json(
            settings.ekos_bin, ws.path, argv, max_output=_BIG, time_limit=120.0
        )
    except readproc.ReadProcError as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from exc
    if not isinstance(out, dict):
        raise HTTPException(status_code=502, detail="unexpected output from `ekos govern`")
    return out


def _one_of(name: str, value: str | None, allowed: tuple[str, ...]) -> list[str]:
    if value is None or value == "":
        return []
    if value not in allowed:
        raise HTTPException(status_code=400, detail=f"{name}: one of {', '.join(allowed)}")
    return [f"--{name}", value]


def _named(name: str, value: str | None) -> list[str]:
    if value is None or value == "":
        return []
    if not _NAME.match(value):
        raise HTTPException(
            status_code=400, detail=f"{name}: letters, digits, `_ . @ : / -` and spaces"
        )
    return [f"--{name}", value]


@router.get("", dependencies=[Depends(allow("read"))], responses={502: BAD_GATEWAY})
async def catalog_home(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{assets, domains, quality, products, terms, labels, current_compile}`."""
    return await _read(settings, ws, ["govern", "home", "--json"])


@router.get(
    "/search", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def catalog_search(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    q: str | None = Query(default=None, max_length=400),
    type: str | None = Query(default=None, max_length=20),
    layer: str | None = Query(default=None, max_length=20),
    quality: str | None = Query(default=None, max_length=20),
    state: str | None = Query(default=None, max_length=20),
    system: str | None = Query(default=None, max_length=120),
    domain: str | None = Query(default=None, max_length=120),
    label: str | None = Query(default=None, max_length=120),
    owner: str | None = Query(default=None, max_length=120),
    limit: int = Query(default=50, ge=1, le=500),
) -> dict:
    """`{total, items: [{type, qualified_name | key, name, domain, labels, quality, score}]}`."""
    argv = ["govern", "search", "--json"]
    argv += _one_of("type", type, TYPES)
    argv += _one_of("layer", layer, LAYERS)
    argv += _one_of("quality", quality, QUALITY)
    argv += _one_of("state", state, STATES)
    for name, value in (("system", system), ("domain", domain), ("label", label), ("owner", owner)):
        argv += _named(name, value)
    argv += ["--limit", str(limit)]
    if q and q.strip():
        if not _TEXT.match(q):
            raise HTTPException(status_code=400, detail="q: no control characters")
        argv += ["--", q.strip()]
    return await _read(settings, ws, argv)


@router.get(
    "/asset", dependencies=[Depends(allow("read"))], responses={400: BAD_REQUEST, 502: BAD_GATEWAY}
)
async def catalog_asset(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    name: str = Query(max_length=400),
) -> dict:
    """One asset's page, by qualified name or asset id."""
    if not _TEXT.match(name):
        raise HTTPException(status_code=400, detail="name: a qualified name or an asset id")
    return await _read(settings, ws, ["govern", "asset", "--json", "--", name])


DIRECTIONS = ("up", "down", "both")
LEVELS = ("table", "column")


@router.get(
    "/lineage",
    dependencies=[Depends(allow("read"))],
    responses={400: BAD_REQUEST, 502: BAD_GATEWAY},
)
async def catalog_lineage(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    name: str = Query(max_length=400),
    direction: str = Query(default="both", max_length=10),
    depth: int = Query(default=3, ge=1, le=8),
    level: str = Query(default="table", max_length=10),
) -> dict:
    """`{root, level, direction, depth, nodes, edges, truncated, outside, not_yet}`."""
    if not _TEXT.match(name):
        raise HTTPException(status_code=400, detail="name: a qualified name or an asset id")
    argv = ["govern", "lineage", "--json"]
    argv += _one_of("direction", direction, DIRECTIONS)
    argv += ["--depth", str(depth)]
    argv += _one_of("level", level, LEVELS)
    return await _read(settings, ws, [*argv, "--", name])
