"""EKOS RFC 0319 §4.6 (P7.12): Superset's own MCP service behind the console gateway.

The gateway offers Superset's tools beside EKOS's, each named `superset_<tool>`. What a tool
needs is decided here, by a fixed list per tool, never by what the upstream says of itself: a
tool Superset adds in a later release is not offered until it is listed.

* Read tools (Superset marks them `readOnlyHint=True`) need the right to `read` the workspace.
* Write tools need `operate` **and** the workspace's switch (`Workspace.superset_writes`, S7),
  off by default. `execute_sql` is a write: Superset's own annotation says so, and a statement
  may change data.
* Tools that start a query count against `superset_mcp_queries_per_day` per caller.

Each call reaches Superset as the person: a short-lived HS256 token signed with the secret
Superset's MCP service checks (`MCP_JWT_SECRET`), whose `sub` is the console subject — the
Superset username under RFC 0320's proxy sign-in. An API token acts as
`superset_mcp_token_user`, and gets no Superset tool when that is empty.
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import time
from typing import Any

import httpx

from .auth import Principal

PREFIX = "superset_"
ISSUER = "ekos-console"
AUDIENCE = "superset-mcp"
TOKEN_SECONDS = 60
PROTOCOL = "2025-06-18"

# Superset 6.1.0's tools, as its source annotates them (`superset/mcp_service/*/tool/*.py`).
READ_TOOLS = frozenset(
    {
        "get_chart_data",
        "get_chart_info",
        "get_chart_preview",
        "get_chart_type_schema",
        "list_charts",
        "get_dashboard_info",
        "list_dashboards",
        "get_database_info",
        "list_databases",
        "get_dataset_info",
        "list_datasets",
        "open_sql_lab_with_context",
        "get_instance_info",
        "get_schema",
        "health_check",
    }
)
WRITE_TOOLS = frozenset(
    {
        "generate_chart",
        "update_chart",
        "update_chart_preview",
        "add_chart_to_existing_dashboard",
        "generate_dashboard",
        "create_virtual_dataset",
        "generate_explore_link",
        "execute_sql",
        "save_sql_query",
    }
)
# Tools that run a query on a database: each call spends one of the caller's daily allowance.
QUERY_TOOLS = frozenset(
    {"get_chart_data", "get_chart_preview", "update_chart_preview", "execute_sql"}
)


def upstream_name(name: str) -> str | None:
    """`superset_list_charts` → `list_charts`; `None` for a name that is not a Superset tool."""
    return name[len(PREFIX) :] if name.startswith(PREFIX) else None


def is_superset(name: str) -> bool:
    return upstream_name(name) is not None


def action_for(name: str) -> str | None:
    """The right a Superset tool needs: `read`, `operate`, or `None` for one this module does
    not list (never offered, always refused)."""
    tool = upstream_name(name)
    if tool in READ_TOOLS:
        return "read"
    if tool in WRITE_TOOLS:
        return "operate"
    return None


def is_write(name: str) -> bool:
    return upstream_name(name) in WRITE_TOOLS


def starts_query(name: str) -> bool:
    return upstream_name(name) in QUERY_TOOLS


def superset_user(principal: Principal, token_user: str) -> str | None:
    """Whom Superset sees: the person's console subject, an API token's configured user, or
    nobody."""
    if principal.kind == "token":
        return token_user or None
    if principal.kind in ("user", "local"):
        return principal.subject or principal.email or None
    return None


def _b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def token(user: str, secret: str, now: float | None = None) -> str:
    """An HS256 JWT for one call: `sub` the Superset username, valid for a minute."""
    t = int(now if now is not None else time.time())
    header = {"alg": "HS256", "typ": "JWT"}
    payload = {"sub": user, "iss": ISSUER, "aud": AUDIENCE, "iat": t, "exp": t + TOKEN_SECONDS}
    signing = (
        f"{_b64(json.dumps(header, separators=(',', ':')).encode())}."
        f"{_b64(json.dumps(payload, separators=(',', ':')).encode())}"
    )
    sig = hmac.new(secret.encode(), signing.encode(), hashlib.sha256).digest()
    return f"{signing}.{_b64(sig)}"


class SupersetMcpError(Exception):
    """Superset's MCP service could not be reached or answered with an error."""


def _messages(resp: httpx.Response) -> list[dict[str, Any]]:
    """A streamable-HTTP answer: one JSON message, or an event stream of them."""
    kind = resp.headers.get("content-type", "")
    if "text/event-stream" in kind:
        out = []
        for line in resp.text.splitlines():
            if line.startswith("data:"):
                try:
                    out.append(json.loads(line[5:].strip()))
                except ValueError:
                    continue
        return out
    if not resp.content:
        return []
    body = resp.json()
    return body if isinstance(body, list) else [body]


class SupersetMcp:
    """One person's session with Superset's MCP service: initialize, then requests on its
    session id."""

    def __init__(self, url: str, bearer: str, timeout: float = 60.0):
        self.url = url
        self.bearer = bearer
        self.timeout = timeout

    async def _post(
        self, client: httpx.AsyncClient, body: dict[str, Any], session: str | None
    ) -> httpx.Response:
        headers = {
            "Authorization": f"Bearer {self.bearer}",
            "Accept": "application/json, text/event-stream",
            "Content-Type": "application/json",
            "MCP-Protocol-Version": PROTOCOL,
        }
        if session:
            headers["Mcp-Session-Id"] = session
        resp = await client.post(self.url, json=body, headers=headers)
        if resp.status_code >= 400:
            raise SupersetMcpError(
                f"Superset's MCP service answered {resp.status_code}: {resp.text[:300]}"
            )
        return resp

    async def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        """The `result` of one request after the handshake; an MCP error becomes
        `SupersetMcpError`."""
        try:
            async with httpx.AsyncClient(timeout=self.timeout) as client:
                init = await self._post(
                    client,
                    {
                        "jsonrpc": "2.0",
                        "id": 0,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": PROTOCOL,
                            "capabilities": {},
                            "clientInfo": {"name": "ekos-gateway", "version": "1"},
                        },
                    },
                    None,
                )
                session = init.headers.get("mcp-session-id")
                await self._post(
                    client, {"jsonrpc": "2.0", "method": "notifications/initialized"}, session
                )
                resp = await self._post(
                    client, {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}, session
                )
        except httpx.HTTPError as exc:
            raise SupersetMcpError(f"Superset's MCP service is not reachable: {exc}") from exc
        for m in _messages(resp):
            if m.get("id") == 1:
                if "error" in m:
                    raise SupersetMcpError(str(m["error"].get("message", m["error"])))
                return m.get("result") or {}
        raise SupersetMcpError("Superset's MCP service gave no answer to the request")

    async def list_tools(self) -> list[dict[str, Any]]:
        return list((await self.request("tools/list", {})).get("tools", []))

    async def call_tool(self, tool: str, arguments: dict[str, Any]) -> dict[str, Any]:
        return await self.request("tools/call", {"name": tool, "arguments": arguments})


def offered(tools: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Superset's tools as the gateway names them, only those this module lists."""
    out = []
    for t in tools:
        name = str(t.get("name", ""))
        if name in READ_TOOLS or name in WRITE_TOOLS:
            out.append({**t, "name": f"{PREFIX}{name}"})
    return out
