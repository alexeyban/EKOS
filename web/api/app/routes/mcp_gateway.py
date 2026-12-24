"""MCP gateway (RFC 0182): `POST /mcp/{tenant}/{project}`.

MCP Streamable HTTP for agents, in front of the project's own `ekos mcp serve`: the caller is
authenticated (an API token, RFC 0180), each tool call is checked against their role, given
their read scope (RFC 0181), forwarded, and recorded in the audit log.

The forwarded call is built from the tool name and arguments alone. Nothing else the client
sent reaches the server, so a caller cannot supply or widen a scope.
"""

from __future__ import annotations

import json
from datetime import UTC, datetime
from importlib.metadata import PackageNotFoundError, version
from typing import Any

from fastapi import APIRouter, Depends, HTTPException, Request
from fastapi.responses import JSONResponse, Response

from .. import authz, mcp_policy, models, superset_mcp
from ..auth import Principal
from ..deps import get_supervisor
from ..mcp_client import McpError, McpToolError, ScopedMcp
from ..settings import get_settings
from ..supervisor import McpSupervisor, _NotReady
from ._responses import NOT_FOUND
from .workspaces import workspace_id_for

router = APIRouter(prefix="/mcp", tags=["mcp"])

DEFAULT_PROTOCOL = "2025-06-18"
# A tool call is a name and a few arguments; an EKL query is the longest of them.
MAX_BODY = 1 << 20
MAX_BATCH = 50

PARSE_ERROR = -32700
INVALID_REQUEST = -32600
METHOD_NOT_FOUND = -32601
INVALID_PARAMS = -32602
INTERNAL_ERROR = -32603


def _gateway_version() -> str:
    try:
        return version("ekos-console-api")
    except PackageNotFoundError:
        return "0.0.0+dev"


def _error(msg_id: Any, code: int, message: str) -> dict[str, Any]:
    return {"jsonrpc": "2.0", "id": msg_id, "error": {"code": code, "message": message}}


def _result(msg_id: Any, result: Any) -> dict[str, Any]:
    return {"jsonrpc": "2.0", "id": msg_id, "result": result}


def _refusal(text: str) -> dict[str, Any]:
    """A tool result that says no, in the shape `ekos mcp serve` uses for a failed tool."""
    return {"content": [{"type": "text", "text": text}], "isError": True}


class _Caller:
    """One request's caller, their project, and what they may do there."""

    def __init__(self, principal: Principal, ws: models.Workspace, supervisor: McpSupervisor):
        self.principal = principal
        self.ws = ws
        self.supervisor = supervisor
        self.scope = authz.scope_for(principal, ws)

    @property
    def restricted(self) -> bool:
        return self.scope is not None

    def may(self, tool: str) -> bool:
        if self.restricted and tool not in mcp_policy.SCOPED_TOOLS:
            return False
        if superset_mcp.is_superset(tool) and self.superset_refusal(tool) is not None:
            return False
        return authz.authorize(
            self.principal, mcp_policy.action_for(tool), self.ws.tenant_id, self.ws.id
        )

    def superset_refusal(self, tool: str) -> str | None:
        """RFC 0319 §4.6: why a Superset tool is not offered to this caller here, or `None`."""
        settings = get_settings()
        if not settings.superset_mcp_url or not settings.superset_mcp_secret:
            return "Superset's MCP service is not configured for this console"
        if superset_mcp.action_for(tool) is None:
            return f"{tool} is not a Superset tool the gateway offers"
        if superset_mcp.is_write(tool) and not self.ws.superset_writes:
            return (
                f"{tool} writes to Superset, and Superset's write tools are off for this project; "
                "its owner turns them on"
            )
        if superset_mcp.superset_user(self.principal, settings.superset_mcp_token_user) is None:
            return (
                "this caller has no Superset identity (an API token needs superset_mcp_token_user)"
            )
        return None

    def superset(self) -> superset_mcp.SupersetMcp:
        settings = get_settings()
        user = superset_mcp.superset_user(self.principal, settings.superset_mcp_token_user) or ""
        return superset_mcp.SupersetMcp(
            settings.superset_mcp_url, superset_mcp.token(user, settings.superset_mcp_secret)
        )

    def spend_superset_query(self, tool: str) -> str | None:
        """One of today's Superset query calls for this caller, or why not."""
        cap = get_settings().superset_mcp_queries_per_day
        day = datetime.now(UTC).strftime("%Y-%m-%d")
        who = f"superset:{self.principal.kind}:{self.principal.id}"
        with models.session() as s:
            row = s.get(models.McpMeteredUsage, f"{who}|{day}") or models.McpMeteredUsage(
                key=f"{who}|{day}", caller=who, day=day
            )
            if row.calls >= cap:
                return (
                    f"the daily limit of {cap} Superset queries is reached ({tool}); "
                    "it resets at 00:00 UTC"
                )
            row.calls += 1
            s.add(row)
            s.commit()
        return None

    async def backend(self) -> ScopedMcp:
        return ScopedMcp(await self.supervisor.acquire(self.ws), self.scope)

    def spend_metered(self, tool: str) -> str | None:
        """RFC 0250: why a call to a model-calling tool may not go ahead, or `None` once one call
        of today's allowance is spent. The tenant must allow metered calls; a person gets
        `mcp_metered_per_person_per_day`, an API token (a service) the token allowance."""
        tenant = models.get_tenant(self.ws.tenant_id)
        if tenant is None or not tenant.allow_metered:
            return (
                f"{tool} calls a model that is paid per call, and metered calls are off for "
                f"tenant {self.ws.tenant_id}; a platform owner turns them on in Admin"
            )
        settings = get_settings()
        cap = (
            settings.mcp_metered_per_token_per_day
            if self.principal.kind == "token"
            else settings.mcp_metered_per_person_per_day
        )
        day = datetime.now(UTC).strftime("%Y-%m-%d")
        who = f"{self.principal.kind}:{self.principal.id}"
        with models.session() as s:
            row = s.get(models.McpMeteredUsage, f"{who}|{day}") or models.McpMeteredUsage(
                key=f"{who}|{day}", caller=who, day=day
            )
            if row.calls >= cap:
                return (
                    f"the daily limit of {cap} calls to tools that call a model is reached; "
                    "it resets at 00:00 UTC"
                )
            row.calls += 1
            s.add(row)
            s.commit()
        return None


async def _superset_tools(caller: _Caller) -> list[dict[str, Any]]:
    """Superset's tools this caller may use here; none when it is not configured or not
    reachable (EKOS's own tools are listed either way)."""
    if caller.restricted or caller.superset_refusal(f"{superset_mcp.PREFIX}health_check"):
        return []
    try:
        tools = superset_mcp.offered(await caller.superset().list_tools())
    except superset_mcp.SupersetMcpError:
        return []
    return [t for t in tools if caller.may(str(t.get("name", "")))]


async def _tools_list(caller: _Caller) -> dict[str, Any]:
    tools = await (await caller.backend()).list_tools()
    mine = [t for t in tools if caller.may(str(t.get("name", "")))]
    return {"tools": mine + await _superset_tools(caller)}


async def _superset_call(caller: _Caller, name: str, arguments: dict[str, Any]) -> dict[str, Any]:
    """A Superset tool, as the person (RFC 0319 §4.6); a query tool spends one of the caller's
    daily allowance."""
    if superset_mcp.starts_query(name):
        why = caller.spend_superset_query(name)
        if why is not None:
            return _refusal(why)
    tool = superset_mcp.upstream_name(name) or ""
    try:
        return await caller.superset().call_tool(tool, arguments)
    except superset_mcp.SupersetMcpError as exc:
        return _refusal(str(exc))


def _metered_refusal(caller: _Caller, name: str) -> str | None:
    """RFC 0250: for a tool that calls a model, spend one of today's calls (audited), or say why
    not. `None` for every other tool."""
    if name not in mcp_policy.METERED_TOOLS:
        return None
    why = caller.spend_metered(name)
    authz.audit(
        caller.principal,
        f"mcp: {name} (metered)",
        "allowed" if why is None else "denied",
        tenant_id=caller.ws.tenant_id,
        workspace_id=caller.ws.id,
    )
    return why


def _denial(caller: _Caller, name: str) -> str:
    """Why `caller` may not call `name`, in words."""
    if caller.restricted and name not in mcp_policy.SCOPED_TOOLS:
        return f"{name} is not available to a reader with restricted access to this project"
    if superset_mcp.is_superset(name) and (why := caller.superset_refusal(name)):
        return why
    return f"{name} needs the right to {mcp_policy.action_for(name)} this project"


async def _tools_call(caller: _Caller, params: Any) -> dict[str, Any]:
    name = params.get("name") if isinstance(params, dict) else None
    arguments = params.get("arguments") if isinstance(params, dict) else None
    if not isinstance(name, str) or not name:
        raise ValueError("`name` is the tool to call")
    if arguments is not None and not isinstance(arguments, dict):
        raise ValueError("`arguments` is an object")

    allowed = caller.may(name)
    # Every call is recorded, reads too. Not the arguments: a query holds what the caller is
    # looking for.
    authz.audit(
        caller.principal,
        f"mcp: {name}",
        "allowed" if allowed else "denied",
        tenant_id=caller.ws.tenant_id,
        workspace_id=caller.ws.id,
    )
    if not allowed:
        return _refusal(_denial(caller, name))
    if superset_mcp.is_superset(name):
        return await _superset_call(caller, name, arguments or {})
    why = _metered_refusal(caller, name)
    if why is not None:
        return _refusal(why)
    try:
        # Built from the name and arguments only: whatever else the client sent, `_meta`
        # included, stops here. The scope is the one computed from the caller's bindings.
        return await (await caller.backend()).call_tool_raw(name, arguments or {})
    except McpToolError as exc:
        return _refusal(str(exc))


async def _handle(caller: _Caller, message: Any) -> dict[str, Any] | None:
    """One JSON-RPC message → its response, or `None` for a notification."""
    if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
        return _error(None, INVALID_REQUEST, "not a JSON-RPC 2.0 message")
    method = message.get("method")
    if "id" not in message:
        return None  # a notification: accepted, nothing to answer, nothing forwarded
    msg_id = message["id"]
    params = message.get("params") or {}
    try:
        if method == "initialize":
            requested = params.get("protocolVersion") if isinstance(params, dict) else None
            return _result(
                msg_id,
                {
                    "protocolVersion": requested
                    if isinstance(requested, str)
                    else DEFAULT_PROTOCOL,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ekos-gateway", "version": _gateway_version()},
                },
            )
        if method == "ping":
            return _result(msg_id, {})
        if method == "tools/list":
            return _result(msg_id, await _tools_list(caller))
        if method == "tools/call":
            return _result(msg_id, await _tools_call(caller, params))
    except ValueError as exc:
        return _error(msg_id, INVALID_PARAMS, str(exc))
    except _NotReady as exc:
        return _error(msg_id, INTERNAL_ERROR, f"the project's server is not ready: {exc}")
    except (McpError, ConnectionError, OSError, TimeoutError) as exc:
        return _error(msg_id, INTERNAL_ERROR, f"the project's server failed: {exc}")
    return _error(msg_id, METHOD_NOT_FOUND, f"method not found: {method}")


def _encode(request: Request, responses: list[dict[str, Any]], batch: bool) -> Response:
    if not responses:
        return Response(status_code=202)
    # RFC 0143: a client that lists `text/event-stream` gets the answer as one finished stream
    # (ChatGPT requires it); a bare `*/*` gets JSON.
    if "text/event-stream" in request.headers.get("accept", ""):
        body = "".join(
            f"event: message\ndata: {json.dumps(r, separators=(',', ':'))}\n\n" for r in responses
        )
        return Response(body, media_type="text/event-stream", headers={"Cache-Control": "no-cache"})
    return JSONResponse(responses if batch else responses[0])


@router.api_route("/{tenant_id}/{project}", methods=["GET", "DELETE"], include_in_schema=False)
async def no_stream(tenant_id: str, project: str) -> Response:
    """MCP: `405` on `GET` is the defined answer for "no server-initiated stream here", and on
    `DELETE` for "no session to end". Said to anyone: it tells nothing about any project."""
    return Response(status_code=405, headers={"Allow": "POST"})


@router.post(
    "/{tenant_id}/{project}",
    responses={
        400: {"description": "The body is not JSON, or a batch is empty or too long"},
        404: NOT_FOUND,
        413: {"description": "The request body is larger than the gateway accepts"},
    },
)
async def mcp(
    tenant_id: str,
    project: str,
    request: Request,
    principal: Principal = Depends(authz.authenticated),
    supervisor: McpSupervisor = Depends(get_supervisor),
) -> Response:
    # 404 for a project that does not exist or that this caller has no role in: the same.
    ws = authz.workspace_for(principal, workspace_id_for(tenant_id, project))
    if ws.tenant_id != tenant_id:
        raise HTTPException(status_code=404, detail=f"unknown workspace {project!r}")

    raw = await request.body()
    if len(raw) > MAX_BODY:
        raise HTTPException(status_code=413, detail="request body too large")
    try:
        payload = json.loads(raw)
    except (ValueError, UnicodeDecodeError):
        return JSONResponse(_error(None, PARSE_ERROR, "the body is not JSON"), status_code=400)

    batch = isinstance(payload, list)
    messages = payload if batch else [payload]
    if not messages or len(messages) > MAX_BATCH:
        return JSONResponse(
            _error(None, INVALID_REQUEST, f"a batch holds 1 to {MAX_BATCH} messages"),
            status_code=400,
        )

    caller = _Caller(principal, ws, supervisor)
    responses = []
    for message in messages:
        response = await _handle(caller, message)
        if response is not None:
            responses.append(response)
    return _encode(request, responses, batch)
