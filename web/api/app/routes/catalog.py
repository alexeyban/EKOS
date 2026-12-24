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

* `GET /workspaces/{id}/catalog/quality` — tables worst first with their scores, and per domain
  (`ekos govern quality --json`, RFC 0318 §3);
* `GET /workspaces/{id}/catalog/health` — estate health per domain, and with `list` that list's
  items with their actions (`ekos govern health --json`, RFC 0318 §7);
* `GET /workspaces/{id}/catalog/products` and `/catalog/product?name=` — data products
  (`ekos govern product list|show --json`, RFC 0318 §4).

Writes run the CLI under the signed-in person's identity (`catalog_write`):

* `POST …/catalog/product` (`operate`) — a product's draft or a new version;
* `POST …/catalog/product/publish` (`review`) — human-only, the product's owner only;
* `POST …/catalog/label/confirm|downgrade` (`review`) — human-only label decisions;
* `POST …/catalog/domain` (`admin`) — a domain's owners and membership rules.

The reads are reads. Every filter value is checked against a fixed list or a character pattern
here, and again by `readproc`; the search text and the asset name go after `--`, so they are never
read as a flag. None is marked `scoped`: the catalog reads the review state from a file beside the
ledger, which no read scope covers (the MCP tools are in `SCOPE_REFUSED_TOOLS` for the same reason).
"""

from __future__ import annotations

import re

from fastapi import APIRouter, Depends, HTTPException, Query
from pydantic import BaseModel, Field

from .. import catalog_write, models, readproc, semantics_write
from ..auth import Principal
from ..authz import allow
from ..deps import require_workspace
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST, CONFLICT

router = APIRouter(prefix="/workspaces/{workspace_id}/catalog", tags=["catalog"])

TYPES = (
    "system",
    "table",
    "view",
    "column",
    "routine",
    "mart",
    "code",
    "dashboard",
    "chart",
    "term",
    "product",
)
LAYERS = ("source", "script", "bronze", "silver", "gold", "application", "bi", "platform")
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


SCORE_STATES = ("scored", "unverified", "no_rules")
BANDS = ("good", "warning", "failing")
QUALITY_LAYERS = ("bronze", "silver", "gold")
HEALTH_LISTS = (
    "unowned",
    "undescribed",
    "no_rules",
    "failing",
    "unverified",
    "draft_terms",
    "unconfirmed_labels",
)


@router.get(
    "/quality",
    dependencies=[Depends(allow("read"))],
    responses={400: BAD_REQUEST, 502: BAD_GATEWAY},
)
async def catalog_quality(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    domain: str | None = Query(default=None, max_length=120),
    state: str | None = Query(default=None, max_length=20),
    band: str | None = Query(default=None, max_length=20),
    layer: str | None = Query(default=None, max_length=20),
    limit: int = Query(default=200, ge=1, le=2000),
) -> dict:
    """`{rules, thresholds, tables_without_rules, domains, total, assets: [{asset, layer, domain,
    score}]}`."""
    argv = ["govern", "quality", "--json"]
    argv += _named("domain", domain)
    argv += _one_of("state", state, SCORE_STATES)
    argv += _one_of("band", band, BANDS)
    argv += _one_of("layer", layer, QUALITY_LAYERS)
    return await _read(settings, ws, [*argv, "--limit", str(limit)])


@router.get(
    "/health",
    dependencies=[Depends(allow("read"))],
    responses={400: BAD_REQUEST, 502: BAD_GATEWAY},
)
async def catalog_health(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    which: str | None = Query(default=None, alias="list", max_length=30),
    domain: str | None = Query(default=None, max_length=120),
    limit: int = Query(default=200, ge=1, le=2000),
) -> dict:
    """`{domains: [{domain, owners, assets, owned, columns, described, terms, approved_terms,
    labels_own, labels_confirmed, counts}], estate, lists, not_yet, list?}`."""
    argv = ["govern", "health", "--json"]
    argv += _one_of("list", which, HEALTH_LISTS)
    argv += _named("domain", domain)
    return await _read(settings, ws, [*argv, "--limit", str(limit)])


@router.get("/products", dependencies=[Depends(allow("read"))], responses={502: BAD_GATEWAY})
async def catalog_products(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{total, products: [{name, status, owner, domain, purpose, tables, quality,
    missing_for_publication}]}`."""
    return await _read(settings, ws, ["govern", "product", "list", "--json"])


@router.get(
    "/product",
    dependencies=[Depends(allow("read"))],
    responses={400: BAD_REQUEST, 502: BAD_GATEWAY},
)
async def catalog_product(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    name: str = Query(max_length=120),
) -> dict:
    """The product page: `{product, status, terms, quality, service_levels,
    missing_for_publication, history}`."""
    if not _TEXT.match(name):
        raise HTTPException(status_code=400, detail="name: a product's name")
    return await _read(settings, ws, ["govern", "product", "show", "--json", "--", name])


_OPERATOR = allow("operate")
_REVIEWER = allow("review")
_ADMIN = allow("admin")


class ProductIn(BaseModel):
    name: str = Field(max_length=120)
    purpose: str | None = Field(default=None, max_length=2000)
    owner: str | None = Field(default=None, max_length=200)
    domain: str | None = Field(default=None, max_length=120)
    access: str | None = Field(default=None, max_length=2000)
    terms: list[str] = Field(default_factory=list, max_length=50)
    # Token or local mode only: who acts (recorded as `token:<name>` / `local:<name>`).
    reviewer: str | None = Field(default=None, max_length=80)


class PublishIn(BaseModel):
    name: str = Field(max_length=120)
    reviewer: str | None = Field(default=None, max_length=80)


class LabelIn(BaseModel):
    column: str = Field(max_length=400)
    label: str = Field(max_length=40)
    reason: str | None = Field(default=None, max_length=2000)
    reviewer: str | None = Field(default=None, max_length=80)


class DomainIn(BaseModel):
    name: str = Field(max_length=120)
    owners: list[str] = Field(default_factory=list, max_length=50)
    rules: list[str] = Field(default_factory=list, max_length=50)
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


def _who(principal: Principal, settings: Settings, reviewer: str | None) -> str:
    try:
        return semantics_write.reviewer_for(principal, settings.signs_in, reviewer)
    except semantics_write.ReviewError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc


def _argv(build) -> list[str]:
    try:
        return build()
    except semantics_write.ReviewError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc


_WRITES = {400: BAD_REQUEST, 409: CONFLICT, 502: BAD_GATEWAY}


@router.post("/product", responses=_WRITES)
async def catalog_product_add(
    body: ProductIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_OPERATOR),
) -> dict:
    """A product's draft or a new version — `ekos govern product add … -- <name>`."""
    who = _who(principal, settings, body.reviewer)
    argv = _argv(
        lambda: catalog_write.product_add_argv(
            body.name,
            who,
            purpose=body.purpose,
            owner=body.owner,
            domain=body.domain,
            access=body.access,
            terms=body.terms,
        )
    )
    return await _write(settings, ws, argv, who)


@router.post("/product/publish", responses=_WRITES)
async def catalog_product_publish(
    body: PublishIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Publish a product — human-only, its owner only."""
    who = _who(principal, settings, body.reviewer)
    argv = _argv(lambda: catalog_write.product_publish_argv(body.name, who))
    return await _write(settings, ws, argv, who)


async def _label(
    action: catalog_write.LabelDecision,
    body: LabelIn,
    ws: models.Workspace,
    settings: Settings,
    principal: Principal,
) -> dict:
    who = _who(principal, settings, body.reviewer)
    argv = _argv(
        lambda: catalog_write.label_argv(action, body.column, body.label, who, body.reason)
    )
    return await _write(settings, ws, argv, who)


@router.post("/label/confirm", responses=_WRITES)
async def catalog_label_confirm(
    body: LabelIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Confirm a label on a column — human-only."""
    return await _label("confirm", body, ws, settings, principal)


@router.post("/label/downgrade", responses=_WRITES)
async def catalog_label_downgrade(
    body: LabelIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Take a label off a column with the reason — human-only; propagation stops there."""
    return await _label("downgrade", body, ws, settings, principal)


@router.post("/domain", responses=_WRITES)
async def catalog_domain_add(
    body: DomainIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_ADMIN),
) -> dict:
    """Create a domain, or add owners and membership rules to one — `ekos govern domain add`."""
    who = _who(principal, settings, body.reviewer)
    argv = _argv(
        lambda: catalog_write.domain_add_argv(body.name, who, owners=body.owners, rules=body.rules)
    )
    return await _write(settings, ws, argv, who)
