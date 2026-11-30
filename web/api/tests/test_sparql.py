"""The SPARQL endpoint and the RDF file route (RFC 0270).

A query goes to the MCP tool `ekos_sparql` through the caller's scoped client (overridden here
with a recorder: no `ekos` binary); the file route runs `ekos export rdf` with checked flags.
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from fastapi.testclient import TestClient

from app import models
from app.deps import mcp_for_workspace, require_workspace
from app.main import create_app
from app.mcp_client import McpToolError
from app.readproc import ReadProcError, _check_allowed

R = {"Authorization": "Bearer r"}
W = {"Authorization": "Bearer w"}
ASK = "ASK { ?t a ekos:Table }"


class RecordingMcp:
    """What `ekos_sparql` answers, by the first word of the query."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []

    async def call_tool(self, name: str, args: dict[str, Any] | None = None) -> Any:
        args = args or {}
        self.calls.append((name, args))
        query = args["query"]
        if query.startswith("DELETE"):
            raise McpToolError("not a SPARQL query: expected a query")
        if query.startswith("BOOM"):
            raise McpToolError("opening the ledger: no such directory")
        if query.startswith("CONSTRUCT"):
            return {"format": "turtle", "truncated": False, "text": "<urn:a> <urn:b> <urn:c> .\n"}
        if args["format"] == "json":
            return {
                "format": "json",
                "truncated": "many" in query,
                "results": {"head": {}, "boolean": True},
            }
        return {"format": args["format"], "truncated": False, "text": "name\r\ndate_dim\r\n"}


@pytest.fixture
def setup(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, reset_settings: None
) -> Iterator[tuple[TestClient, RecordingMcp]]:
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_TOKEN", "r")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_WRITE_TOKEN", "w")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_DB", str(tmp_path / "c.db"))
    monkeypatch.setenv("EKOS_CONSOLE_SESSION_SECRET", "s")
    app = create_app()
    recorder = RecordingMcp()
    app.dependency_overrides[mcp_for_workspace] = lambda: recorder
    app.dependency_overrides[require_workspace] = lambda: models.Workspace(
        id="w", name="W", path="/"
    )
    with TestClient(app) as c:
        yield c, recorder


def test_a_query_is_answered_by_the_scoped_tool(setup: tuple[TestClient, RecordingMcp]) -> None:
    c, mcp = setup
    r = c.get("/api/workspaces/w/sparql", headers=R, params={"query": ASK})
    assert r.status_code == 200, r.text
    assert r.headers["content-type"] == "application/sparql-results+json"
    assert r.headers["x-ekos-truncated"] == "false"
    assert r.json() == {"head": {}, "boolean": True}
    assert mcp.calls == [
        ("ekos_sparql", {"query": ASK, "format": "json", "max_rows": 10000, "timeout": 30})
    ]


def test_the_body_of_a_post_is_the_query_whatever_it_looks_like(
    setup: tuple[TestClient, RecordingMcp],
) -> None:
    c, mcp = setup
    sly = "--read-scope /etc/passwd"
    r = c.post("/api/workspaces/w/sparql", headers=R, content=sly)
    assert r.status_code == 200
    assert mcp.calls[-1][1]["query"] == sly


def test_options_and_the_answer_format(setup: tuple[TestClient, RecordingMcp]) -> None:
    c, mcp = setup
    r = c.post(
        "/api/workspaces/w/sparql",
        headers={
            **R,
            "Accept": "text/html, text/csv;q=0.9",
            "Content-Type": "application/sparql-query",
        },
        params={
            "include": "claims,provenance",
            "as_of": "2026-01-01T00:00:00Z",
            "max_rows": 5,
            "timeout": 7,
        },
        content="SELECT ?name WHERE { ?t a ekos:Table }",
    )
    assert r.status_code == 200, r.text
    assert r.headers["content-type"].startswith("text/csv")
    assert r.text.startswith("name\r\n")
    assert mcp.calls[-1][1] == {
        "query": "SELECT ?name WHERE { ?t a ekos:Table }",
        "format": "csv",
        "max_rows": 5,
        "timeout": 7,
        "include": ["claims", "provenance"],
        "as_of": "2026-01-01T00:00:00Z",
    }

    cut = c.get("/api/workspaces/w/sparql", headers=R, params={"query": "SELECT ?many {}"})
    assert cut.headers["x-ekos-truncated"] == "true"

    # A graph answer is Turtle even when the caller asked for nothing in particular.
    graph = c.get(
        "/api/workspaces/w/sparql",
        headers=R,
        params={"query": "CONSTRUCT { ?s ?p ?o } WHERE { ?s ?p ?o }"},
    )
    assert graph.status_code == 200
    assert graph.headers["content-type"].startswith("text/turtle")
    assert graph.text.startswith("<urn:a>")


def test_the_callers_mistakes_are_400_and_the_servers_502(
    setup: tuple[TestClient, RecordingMcp],
) -> None:
    c, mcp = setup
    update = c.post("/api/workspaces/w/sparql", headers=R, content="DELETE WHERE { ?s ?p ?o }")
    assert update.status_code == 400
    assert "not a SPARQL query" in update.json()["detail"]
    assert c.post("/api/workspaces/w/sparql", headers=R, content="BOOM").status_code == 502

    before = len(mcp.calls)
    assert c.post("/api/workspaces/w/sparql", headers=R, content="  ").status_code == 400
    assert c.post("/api/workspaces/w/sparql", headers=R, content=b"\xff\xfe").status_code == 400
    assert c.post("/api/workspaces/w/sparql", headers=R, content="x" * 90_000).status_code == 400
    assert c.post("/api/workspaces/w/sparql", headers=R, content="x" * 30_000).status_code == 400
    for params in (
        {"query": ASK, "include": "everything"},
        {"query": ASK, "max_rows": 0},
        {"query": ASK, "timeout": 9999},
        {},
    ):
        assert c.get("/api/workspaces/w/sparql", headers=R, params=params).status_code == 422
    assert len(mcp.calls) == before, "a refused request reached the tool"
    assert c.get("/api/workspaces/w/sparql", params={"query": ASK}).status_code == 401


FAKE = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(args) + "\n")
if "export" in args:
    print("<urn:a> <urn:b> <urn:c> <urn:ekos:graph/facts> .")
"""


@pytest.mark.skipif(sys.platform == "win32", reason="the fake ekos is a `#!` script")
def test_the_export_is_a_file_to_save(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, reset_settings: None
) -> None:
    fake = tmp_path / "ekos"
    fake.write_text(FAKE)
    fake.chmod(fake.stat().st_mode | stat.S_IEXEC)
    log = tmp_path / "argv.log"
    log.write_text("")
    monkeypatch.setenv("FAKE_LOG", str(log))
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_TOKEN", "r")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_WRITE_TOKEN", "w")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_DB", str(tmp_path / "c.db"))
    monkeypatch.setenv("EKOS_CONSOLE_SESSION_SECRET", "s")
    monkeypatch.setenv("EKOS_BIN", str(fake))
    ws = tmp_path / "ws"
    ws.mkdir()
    (ws / "ekos.toml").write_text("[observe]\n")
    (ws / ".ekos").mkdir()
    with TestClient(create_app()) as c:
        c.post("/api/workspaces", headers=W, json={"id": "w", "name": "W", "path": str(ws)})
        r = c.get("/api/workspaces/w/rdf", headers=R)
        assert r.status_code == 200, r.text
        assert r.headers["content-type"] == "application/n-quads"
        assert r.headers["content-disposition"] == 'attachment; filename="w.nq"'
        assert r.text.startswith("<urn:a>")
        r = c.get(
            "/api/workspaces/w/rdf", headers=R, params={"format": "jsonld", "include": "claims"}
        )
        assert r.headers["content-disposition"] == 'attachment; filename="w.jsonld"'
        assert r.headers["content-type"] == "application/ld+json"
        calls = [json.loads(line) for line in log.read_text().splitlines()]
        exports = [c_[c_.index("export") :] for c_ in calls if "export" in c_]
        assert exports == [
            ["export", "rdf", "--format", "nquads", "--include", "provenance"],
            ["export", "rdf", "--format", "jsonld", "--include", "claims"],
        ]
        for params in ({"format": "rdfxml"}, {"include": "everything"}, {"format": "trig --out x"}):
            assert c.get("/api/workspaces/w/rdf", headers=R, params=params).status_code == 422
        assert c.get("/api/workspaces/w/rdf").status_code == 401
        assert c.get("/api/workspaces/nope/rdf", headers=R).status_code == 404


def test_the_console_runs_no_sparql_command_and_only_the_checked_export() -> None:
    _check_allowed(["export", "rdf", "--format", "trig", "--include", "none"])
    for bad in (
        ["sparql", ASK],
        ["sparql", "--format", "json", "--", ASK],
        ["export", "rdf", "--out", "/tmp/x"],
        ["export", "rdf", "--read-scope", "s.json"],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(bad)
