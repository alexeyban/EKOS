"""The Python client against a real `ekos mcp serve --tcp` process (RFC 0128 §2, RFC 0127 §13).

Skipped unless $EKOS_BIN points at a built `ekos` binary.
"""

from __future__ import annotations

import asyncio

import pytest

from app.mcp_client import EkosMcpClient, McpError, McpToolError


async def test_lists_and_calls_graph_export_over_a_real_socket(mcp_server):
    host, port, token = mcp_server
    async with EkosMcpClient(host, port, token=token) as client:
        names = {t["name"] for t in await client.list_tools()}
        assert "ekos_graph_export" in names
        assert "ekos_status" in names

        graph = await client.call_tool("ekos_graph_export", {"level": "aggregate"})
        assert graph["schema_version"] == 1
        assert graph["level"] == "aggregate"
        assert "counts" in graph and "nodes" in graph


async def test_wrong_token_is_rejected_by_the_real_server(mcp_server):
    host, port, _token = mcp_server
    with pytest.raises((McpError, ConnectionError, asyncio.IncompleteReadError, OSError)):
        await EkosMcpClient(host, port, token="not-the-token").connect()


async def test_sparql_is_answered_on_an_engine_the_server_keeps(mcp_server):
    """RFC 0270: `ekos_sparql` over a real socket — the tool the console's SPARQL route calls.
    The workspace is new, so the export holds only its own description."""
    host, port, token = mcp_server
    count = "SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }"
    async with EkosMcpClient(host, port, token=token) as client:
        assert "ekos_sparql" in {t["name"] for t in await client.list_tools()}
        first = await client.call_tool("ekos_sparql", {"query": count})
        assert first["format"] == "json" and first["truncated"] is False
        assert first["engine_reused"] is False
        described = int(first["results"]["results"]["bindings"][0]["n"]["value"])
        assert described == first["quads_loaded"] > 0

        again = await client.call_tool("ekos_sparql", {"query": "ASK { ?e a ekos:Export }"})
        assert again["engine_reused"] is True
        assert again["results"]["boolean"] is True

        csv = await client.call_tool("ekos_sparql", {"query": count, "format": "csv"})
        assert csv["text"] == f"n\r\n{described}\r\n"

        with pytest.raises(McpToolError, match="not a SPARQL query"):
            await client.call_tool("ekos_sparql", {"query": "CLEAR ALL"})
        still = await client.call_tool("ekos_sparql", {"query": count})
        assert int(still["results"]["results"]["bindings"][0]["n"]["value"]) == described
