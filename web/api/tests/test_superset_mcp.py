"""EKOS RFC 0319 §4.6 (P7.12): Superset's MCP service behind the gateway. Superset is a recorder
here: what is checked is which of its tools the gateway offers and to whom, that a write tool is
refused until the project's owner turns writes on, that each call carries the person, and that
query tools spend a daily allowance."""

# ruff: noqa: F811 — the fixtures imported from test_tenants are requested by name below.
from __future__ import annotations

import base64
import hashlib
import hmac
import json
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

import app.settings as settings_mod
from app import mcp_policy, superset_mcp
from tests.test_mcp_gateway import Backend, names, rpc, token
from tests.test_tenants import As, client, env, world  # noqa: F401

URL = "/mcp/acme/api"
SECRET = "test-superset-mcp-secret"
UPSTREAM = [
    "list_charts",
    "get_chart_data",
    "health_check",
    "generate_chart",
    "execute_sql",
    "a_tool_superset_adds_later",
]


class Superset:
    """Stands in for Superset's MCP service: records each request and who it came as."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, dict, str]] = []

    def install(self, monkeypatch: pytest.MonkeyPatch) -> None:
        recorder = self

        async def request(self, method, params):
            recorder.calls.append((method, params, self.bearer))
            if method == "tools/list":
                return {"tools": [{"name": n, "inputSchema": {}} for n in UPSTREAM]}
            return {"content": [{"type": "text", "text": json.dumps(params)}], "isError": False}

        monkeypatch.setattr(superset_mcp.SupersetMcp, "request", request)


@pytest.fixture
def backend(client: TestClient) -> Backend:
    b = Backend()

    async def acquire(_ws):
        return b

    client.app.state.supervisor.acquire = acquire
    return b


@pytest.fixture
def superset(monkeypatch: pytest.MonkeyPatch, client: TestClient) -> Superset:
    monkeypatch.setenv("EKOS_CONSOLE_SUPERSET_MCP_URL", "http://superset.test/mcp")
    monkeypatch.setenv("EKOS_CONSOLE_SUPERSET_MCP_SECRET", SECRET)
    monkeypatch.setenv("EKOS_CONSOLE_SUPERSET_MCP_QUERIES_PER_DAY", "2")
    settings_mod._settings = None
    s = Superset()
    s.install(monkeypatch)
    return s


def call(who: As, name: str, arguments: dict | None = None):
    r = rpc(who, "tools/call", {"name": name, "arguments": arguments or {}})
    assert r.status_code == 200, r.text
    return r.json()["result"]


def claims(bearer: str) -> dict:
    head, body, sig = bearer.split(".")
    want = hmac.new(SECRET.encode(), f"{head}.{body}".encode(), hashlib.sha256).digest()
    assert base64.urlsafe_b64decode(sig + "=" * (-len(sig) % 4)) == want, "signed with the secret"
    return json.loads(base64.urlsafe_b64decode(body + "=" * (-len(body) % 4)))


def test_every_superset_tool_is_classed_and_an_unlisted_one_needs_admin() -> None:
    assert not superset_mcp.READ_TOOLS & superset_mcp.WRITE_TOOLS
    assert superset_mcp.QUERY_TOOLS <= superset_mcp.READ_TOOLS | superset_mcp.WRITE_TOOLS
    assert len(superset_mcp.READ_TOOLS | superset_mcp.WRITE_TOOLS) == 24, "Superset 6.1.0's tools"
    assert mcp_policy.action_for("superset_list_charts") == "read"
    assert mcp_policy.action_for("superset_execute_sql") == "operate"
    assert mcp_policy.action_for("superset_a_tool_superset_adds_later") == "admin"
    assert "superset_list_charts" not in mcp_policy.SCOPED_TOOLS


def test_not_configured_offers_nothing_of_superset(world, client, backend) -> None:
    olga = world["olga"]
    assert not any(n.startswith("superset_") for n in names(rpc(olga, "tools/list")))
    r = call(olga, "superset_list_charts")
    assert r["isError"] and "not configured" in r["content"][0]["text"]


def test_a_read_tool_answers_as_the_person(world, client, backend, superset) -> None:
    vic = world["vic"]  # a viewer
    listed = names(rpc(vic, "tools/list"))
    assert {"superset_list_charts", "superset_get_chart_data", "superset_health_check"} <= set(
        listed
    )
    assert "superset_generate_chart" not in listed, "writes are off"
    assert "superset_a_tool_superset_adds_later" not in listed, "an unlisted tool is never offered"
    r = call(vic, "superset_list_charts", {"page": 1})
    assert not r["isError"], r
    method, params, bearer = superset.calls[-1]
    assert (method, params) == ("tools/call", {"name": "list_charts", "arguments": {"page": 1}})
    c = claims(bearer)
    assert c["sub"] == "sub-vic@acme.io" and c["aud"] == "superset-mcp"
    assert c["exp"] - c["iat"] == 60


def test_a_write_tool_is_refused_until_the_owner_turns_writes_on(
    world, client, backend, superset
) -> None:
    olga, vic, ann = world["olga"], world["vic"], world["ann"]
    r = call(olga, "superset_generate_chart")
    assert r["isError"] and "off for this project" in r["content"][0]["text"]
    assert not any(c[1].get("name") == "generate_chart" for c in superset.calls)
    # Only the owner (admin) turns them on.
    assert olga.put("/api/workspaces/acme.api/superset-mcp", {"writes": True}).status_code == 403
    on = ann.put("/api/workspaces/acme.api/superset-mcp", {"writes": True})
    assert on.status_code == 200 and on.json()["writes"] is True
    assert "superset_generate_chart" in names(rpc(olga, "tools/list"))
    assert not call(olga, "superset_generate_chart")["isError"]
    # A viewer still lacks the right to operate.
    r = call(vic, "superset_generate_chart")
    assert r["isError"] and "operate" in r["content"][0]["text"]
    ann.put("/api/workspaces/acme.api/superset-mcp", {"writes": False})
    assert call(olga, "superset_generate_chart")["isError"]


def test_query_tools_spend_a_daily_allowance(world, client, backend, superset) -> None:
    vic = world["vic"]
    assert not call(vic, "superset_get_chart_data")["isError"]
    assert not call(vic, "superset_get_chart_data")["isError"]
    r = call(vic, "superset_get_chart_data")
    assert r["isError"] and "daily limit of 2" in r["content"][0]["text"]
    assert not call(vic, "superset_list_charts")["isError"], "a listing is not a query"


def test_an_api_token_gets_no_superset_tool_without_a_superset_user(
    world, client, backend, superset, monkeypatch
) -> None:
    bot, _ = token(world, client, role="operator")
    assert not any(n.startswith("superset_") for n in names(rpc(bot, "tools/list")))
    r = call(bot, "superset_list_charts")
    assert r["isError"] and "no Superset identity" in r["content"][0]["text"]
    monkeypatch.setenv("EKOS_CONSOLE_SUPERSET_MCP_TOKEN_USER", "svc_agent")
    settings_mod._settings = None
    assert not call(bot, "superset_list_charts")["isError"]
    assert claims(superset.calls[-1][2])["sub"] == "svc_agent"


def test_the_chat_never_reaches_superset() -> None:
    """RFC 0319 §4.6: the chat offers no Superset tool — it lists the project's own server only."""
    chat = Path(__file__).resolve().parents[1] / "app" / "chat"
    for f in chat.rglob("*.py"):
        text = f.read_text(encoding="utf-8")
        assert "superset_mcp" not in text and "superset_" not in text, f


def test_an_answer_is_read_as_json_or_as_an_event_stream() -> None:
    import httpx

    sse = httpx.Response(
        200,
        headers={"content-type": "text/event-stream"},
        text='event: message\ndata: {"jsonrpc":"2.0","id":1,"result":{"ok":true}}\n\n',
    )
    assert superset_mcp._messages(sse) == [{"jsonrpc": "2.0", "id": 1, "result": {"ok": True}}]
    plain = httpx.Response(200, json={"jsonrpc": "2.0", "id": 1, "result": {}})
    assert superset_mcp._messages(plain)[0]["id"] == 1
    assert superset_mcp._messages(httpx.Response(202)) == []
