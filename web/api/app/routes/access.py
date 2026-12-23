"""Access policies, access requests and their audit trail (RFC 0318 §5-6, console P6.15).

Reads, `read` role:

* `GET /workspaces/{id}/catalog/policies` and `/catalog/policy?name=` — every policy with its
  status, and one policy with its owners, who may still approve it, its problems and audit trail;
* `GET /workspaces/{id}/catalog/requests` (`state`, `requester`) and `/catalog/request?id=`;
* `GET /workspaces/{id}/catalog/audit` (`subject`) — every policy and request event, newest first.

Writes run the CLI under the signed-in person's identity (`access_write`):

* `POST …/catalog/policy` (`operate`) — a draft or a new version; the CLI lets only an owner of the
  target write one;
* `POST …/catalog/policy/approve|withdraw` (`review`) — human-only;
* `POST …/catalog/request` (`operate`) — ask for access with a purpose and a duration;
* `POST …/catalog/request/approve|refuse` (`review`) — human-only, the target's owner only.

Nothing here is enforced yet: P6.17 compiles approved policies for the SQL endpoint, and every read
says so. None of it is marked `scoped`, like the rest of the catalog.
"""

from __future__ import annotations

import re

from fastapi import APIRouter, Depends, HTTPException, Query
from pydantic import BaseModel, Field

from .. import access_write, models, readproc, semantics_write
from ..auth import Principal
from ..authz import allow
from ..deps import require_workspace
from ..settings import Settings, get_settings
from ._responses import BAD_GATEWAY, BAD_REQUEST, CONFLICT

router = APIRouter(prefix="/workspaces/{workspace_id}/catalog", tags=["access"])

_OPERATOR = allow("operate")
_REVIEWER = allow("review")
REQUEST_STATES = ("requested", "approved", "refused", "expired")
_NAME = re.compile(r"^[A-Za-z0-9_.@:/ -]{1,120}$")
_SUBJECT = re.compile(r"^(policy|request) [A-Za-z0-9_.-]{1,80}$")
_BIG = 16 << 20
_READS = {400: BAD_REQUEST, 502: BAD_GATEWAY}
_WRITES = {400: BAD_REQUEST, 409: CONFLICT, 502: BAD_GATEWAY}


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


def _bad(exc: Exception) -> HTTPException:
    return HTTPException(status_code=400, detail=str(exc))


@router.get("/policies", dependencies=[Depends(allow("read"))], responses=_READS)
async def access_policies(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
) -> dict:
    """`{total, policies: [{name, on, to, status, author, approved_by, expires, owners}],
    enforced, note}`."""
    return await _read(settings, ws, ["govern", "policy", "list", "--json"])


@router.get("/policy", dependencies=[Depends(allow("read"))], responses=_READS)
async def access_policy(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    name: str = Query(max_length=80),
) -> dict:
    """`{policy, status, owners, not_approver, problems, digest, history, events, enforced}`."""
    try:
        name = access_write.check_policy(name)
    except semantics_write.ReviewError as exc:
        raise _bad(exc) from exc
    return await _read(settings, ws, ["govern", "policy", "show", "--json", "--", name])


@router.get("/requests", dependencies=[Depends(allow("read"))], responses=_READS)
async def access_requests(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    state: str | None = Query(default=None, max_length=20),
    requester: str | None = Query(default=None, max_length=120),
) -> dict:
    """`{total, requests: [{id, requester, on, purpose, days, raised_at, state, policy, expires,
    decided_by, reason, deciders}]}`."""
    argv = ["govern", "request", "list", "--json"]
    if state:
        if state not in REQUEST_STATES:
            raise HTTPException(
                status_code=400, detail=f"state: one of {', '.join(REQUEST_STATES)}"
            )
        argv += ["--state", state]
    if requester:
        if not _NAME.match(requester):
            raise HTTPException(status_code=400, detail="requester: an identity")
        argv += ["--requester", requester]
    return await _read(settings, ws, argv)


@router.get("/request", dependencies=[Depends(allow("read"))], responses=_READS)
async def access_request(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    request_id: str = Query(alias="id", max_length=36),
) -> dict:
    """One request with who may decide it and its events."""
    if not semantics_write._UUID.match(request_id):
        raise HTTPException(status_code=400, detail="id: a request's id (a UUID)")
    return await _read(settings, ws, ["govern", "request", "show", "--json", "--", request_id])


@router.get("/audit", dependencies=[Depends(allow("read"))], responses=_READS)
async def access_audit(
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    subject: str | None = Query(default=None, max_length=100),
    limit: int = Query(default=500, ge=1, le=5000),
) -> dict:
    """`{total, events: [{at, by, subject, what, detail}], not_yet}`."""
    argv = ["govern", "audit", "--json"]
    if subject:
        if not _SUBJECT.match(subject):
            raise HTTPException(
                status_code=400, detail="subject: `policy <name>` or `request <id>`"
            )
        argv += ["--subject", subject]
    return await _read(settings, ws, [*argv, "--limit", str(limit)])


class PolicyIn(BaseModel):
    name: str = Field(max_length=80)
    on: str | None = Field(default=None, max_length=420)
    to: str | None = Field(default=None, max_length=220)
    row_filter: str | None = Field(default=None, max_length=2000)
    masks: list[str] = Field(default_factory=list, max_length=50)
    min_group_size: int | None = None
    expires: str | None = Field(default=None, max_length=10)
    # Token or local mode only: who acts (recorded as `token:<name>` / `local:<name>`).
    reviewer: str | None = Field(default=None, max_length=80)


class PolicyDecisionIn(BaseModel):
    name: str = Field(max_length=80)
    reason: str | None = Field(default=None, max_length=2000)
    reviewer: str | None = Field(default=None, max_length=80)


class RequestIn(BaseModel):
    on: str = Field(max_length=420)
    purpose: str = Field(max_length=2000)
    days: int = 30
    reviewer: str | None = Field(default=None, max_length=80)


class RequestDecisionIn(BaseModel):
    id: str = Field(max_length=36)
    reason: str | None = Field(default=None, max_length=2000)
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
        raise _bad(exc) from exc


def _argv(build) -> list[str]:
    try:
        return build()
    except semantics_write.ReviewError as exc:
        raise _bad(exc) from exc


@router.post("/policy", responses=_WRITES)
async def access_policy_add(
    body: PolicyIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_OPERATOR),
) -> dict:
    """A draft policy or a new version — `ekos govern policy add … -- <name>`."""
    who = _who(principal, settings, body.reviewer)
    argv = _argv(
        lambda: access_write.policy_argv(
            body.name,
            who,
            on=body.on,
            to=body.to,
            row_filter=body.row_filter,
            masks=body.masks,
            min_group_size=body.min_group_size,
            expires=body.expires,
        )
    )
    return await _write(settings, ws, argv, who)


async def _policy_decision(
    action: access_write.PolicyDecision,
    body: PolicyDecisionIn,
    ws: models.Workspace,
    settings: Settings,
    principal: Principal,
) -> dict:
    who = _who(principal, settings, body.reviewer)
    argv = _argv(lambda: access_write.policy_decision_argv(action, body.name, who, body.reason))
    return await _write(settings, ws, argv, who)


@router.post("/policy/approve", responses=_WRITES)
async def access_policy_approve(
    body: PolicyDecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Approve a policy as it is now — human-only, a second person."""
    return await _policy_decision("approve", body, ws, settings, principal)


@router.post("/policy/withdraw", responses=_WRITES)
async def access_policy_withdraw(
    body: PolicyDecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Withdraw a policy with the reason — human-only, an owner of its target."""
    return await _policy_decision("withdraw", body, ws, settings, principal)


@router.post("/request", responses=_WRITES)
async def access_request_raise(
    body: RequestIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_OPERATOR),
) -> dict:
    """Ask for read access — `ekos govern request raise`."""
    who = _who(principal, settings, body.reviewer)
    argv = _argv(lambda: access_write.raise_argv(body.on, body.purpose, body.days, who))
    return await _write(settings, ws, argv, who)


async def _request_decision(
    action: access_write.RequestDecision,
    body: RequestDecisionIn,
    ws: models.Workspace,
    settings: Settings,
    principal: Principal,
) -> dict:
    who = _who(principal, settings, body.reviewer)
    argv = _argv(lambda: access_write.request_decision_argv(action, body.id, who, body.reason))
    return await _write(settings, ws, argv, who)


@router.post("/request/approve", responses=_WRITES)
async def access_request_approve(
    body: RequestDecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Approve a request — human-only, the target's owner; writes a time-bound grant."""
    return await _request_decision("approve", body, ws, settings, principal)


@router.post("/request/refuse", responses=_WRITES)
async def access_request_refuse(
    body: RequestDecisionIn,
    ws: models.Workspace = Depends(require_workspace),
    settings: Settings = Depends(get_settings),
    principal: Principal = Depends(_REVIEWER),
) -> dict:
    """Refuse a request with the reason — human-only, the target's owner."""
    return await _request_decision("refuse", body, ws, settings, principal)
