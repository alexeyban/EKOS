"""The SPARQL endpoint (RFC 0270 R2).

A fake `ekos` records its argv: the console runs only `ekos sparql` with checked flags and the
caller's query as the one argument after `--`, so nothing a caller writes is read as an option.
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app.main import create_app
from app.readproc import ReadProcError, _check_allowed

R = {"Authorization": "Bearer r"}
W = {"Authorization": "Bearer w"}
ASK = "ASK { ?t a ekos:Table }"

FAKE = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(args) + "\n")
if args[:1] == ["mcp"]:
    sys.exit(0)
if args[:2] == ["export", "rdf"]:
    print("<urn:a> <urn:b> <urn:c> <urn:ekos:graph/facts> .")
    sys.exit(0)
if args[:1] != ["sparql"]:
    sys.exit(3)
query = args[-1]
fmt = args[args.index("--format") + 1]
if query.startswith("DELETE"):
    sys.stderr.write("Error: not a SPARQL query: expected a query\n")
    sys.exit(1)
if query.startswith("BOOM"):
    sys.stderr.write("Error: the ledger could not be opened\n")
    sys.exit(1)
if query.startswith("CONSTRUCT") and fmt == "json":
    sys.stderr.write("Error: a CONSTRUCT or DESCRIBE answer is a graph: write it as turtle\n")
    sys.exit(1)
if "many" in query:
    sys.stderr.write("note: the answer was cut at --max-rows 5\n")
if fmt == "json":
    print(json.dumps({"head": {}, "boolean": True}))
elif fmt == "turtle":
    print("<urn:a> <urn:b> <urn:c> .")
else:
    print("name\r\ndate_dim\r")
"""


def _not_on_windows(reason: str) -> pytest.MarkDecorator:
    return pytest.mark.skipif(sys.platform == "win32", reason=reason)


@pytest.fixture
def setup(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, reset_settings: None
) -> Iterator[tuple[TestClient, Path]]:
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
        yield c, log


def _sparql_calls(log: Path) -> list[list[str]]:
    calls = [json.loads(line) for line in log.read_text().splitlines()]
    return [c[c.index("sparql") :] for c in calls if "sparql" in c]


@_not_on_windows("the fake ekos is a `#!` script")
def test_a_query_is_run_as_one_argument_after_the_flags(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    r = c.get("/api/workspaces/w/sparql", headers=R, params={"query": ASK})
    assert r.status_code == 200, r.text
    assert r.headers["content-type"] == "application/sparql-results+json"
    assert r.headers["x-ekos-truncated"] == "false"
    assert r.json() == {"head": {}, "boolean": True}
    assert _sparql_calls(log) == [
        ["sparql", "--format", "json", "--max-rows", "10000", "--timeout", "30", "--", ASK]
    ]


@_not_on_windows("the fake ekos is a `#!` script")
def test_a_query_that_looks_like_an_option_stays_a_query(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    sly = "--read-scope /etc/passwd"
    r = c.post("/api/workspaces/w/sparql", headers=R, content=sly)
    assert r.status_code == 200
    call = _sparql_calls(log)[-1]
    assert call[-2:] == ["--", sly]
    assert call.count("--") == 1


@_not_on_windows("the fake ekos is a `#!` script")
def test_options_and_the_answer_format(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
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
        content="SELECT ?name WHERE { ?many a ekos:Table }",
    )
    assert r.status_code == 200, r.text
    assert r.headers["content-type"].startswith("text/csv")
    assert r.headers["x-ekos-truncated"] == "true"
    assert r.text.startswith("name\r\n")
    call = _sparql_calls(log)[-1]
    assert call[:11] == [
        "sparql", "--format", "csv", "--max-rows", "5", "--timeout", "7",
        "--include", "claims,provenance", "--as-of", "2026-01-01T00:00:00Z",
    ]  # fmt: skip

    turtle = c.get(
        "/api/workspaces/w/sparql",
        headers={**R, "Accept": "text/turtle"},
        params={"query": "CONSTRUCT { ?s ?p ?o } WHERE { ?s ?p ?o }"},
    )
    assert turtle.status_code == 200
    assert turtle.headers["content-type"].startswith("text/turtle")


@_not_on_windows("the fake ekos is a `#!` script")
def test_the_callers_mistakes_are_400_and_the_servers_502(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    update = c.post("/api/workspaces/w/sparql", headers=R, content="DELETE WHERE { ?s ?p ?o }")
    assert update.status_code == 400
    assert "not a SPARQL query" in update.json()["detail"]
    # The query itself is not echoed into the error.
    assert "DELETE WHERE" not in update.json()["detail"]

    graph_as_json = c.get(
        "/api/workspaces/w/sparql", headers=R, params={"query": "CONSTRUCT {} WHERE {}"}
    )
    assert graph_as_json.status_code == 400

    assert c.post("/api/workspaces/w/sparql", headers=R, content="BOOM").status_code == 502

    before = len(_sparql_calls(log))
    for params in (
        {"query": ASK, "include": "everything"},
        {"query": ASK, "as_of": "yesterday"},
        {"query": ASK, "as_of": "2026-01-01T00:00:00Z --out /tmp/x"},
        {"query": " "},
    ):
        assert c.get("/api/workspaces/w/sparql", headers=R, params=params).status_code == 400
    for params in ({"query": ASK, "max_rows": 0}, {"query": ASK, "timeout": 9999}, {}):
        assert c.get("/api/workspaces/w/sparql", headers=R, params=params).status_code == 422
    assert c.post("/api/workspaces/w/sparql", headers=R, content=b"\xff\xfe").status_code == 400
    assert c.post("/api/workspaces/w/sparql", headers=R, content="x" * 90_000).status_code == 400
    assert c.post("/api/workspaces/w/sparql", headers=R, content="x" * 30_000).status_code == 400
    assert len(_sparql_calls(log)) == before, "a refused request reached the CLI"


@_not_on_windows("the fake ekos is a `#!` script")
def test_the_export_is_a_file_to_save(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    r = c.get("/api/workspaces/w/rdf", headers=R)
    assert r.status_code == 200, r.text
    assert r.headers["content-type"] == "application/n-quads"
    assert r.headers["content-disposition"] == 'attachment; filename="w.nq"'
    assert r.text.startswith("<urn:a>")
    r = c.get("/api/workspaces/w/rdf", headers=R, params={"format": "jsonld", "include": "claims"})
    assert r.headers["content-disposition"] == 'attachment; filename="w.jsonld"'
    assert r.headers["content-type"] == "application/ld+json"
    calls = [json.loads(line) for line in log.read_text().splitlines()]
    exports = [c[c.index("export") :] for c in calls if "export" in c]
    assert exports == [
        ["export", "rdf", "--format", "nquads", "--include", "provenance"],
        ["export", "rdf", "--format", "jsonld", "--include", "claims"],
    ]
    for params in ({"format": "rdfxml"}, {"include": "everything"}, {"format": "trig --out x"}):
        assert c.get("/api/workspaces/w/rdf", headers=R, params=params).status_code == 422
    assert c.get("/api/workspaces/w/rdf").status_code == 401
    with pytest.raises(ReadProcError):
        _check_allowed(["export", "rdf", "--out", "/tmp/x"])


def test_the_endpoint_needs_a_reader(setup: tuple[TestClient, Path]) -> None:
    c, _ = setup
    assert c.get("/api/workspaces/w/sparql", params={"query": ASK}).status_code == 401
    assert c.get("/api/workspaces/nope/sparql", headers=R, params={"query": ASK}).status_code == 404


def test_only_the_checked_shape_is_on_the_allowlist() -> None:
    base = ["sparql", "--format", "json", "--max-rows", "10", "--timeout", "30"]
    _check_allowed([*base, "--", ASK])
    _check_allowed([*base, "--include", "none", "--as-of", "2026-01-01T00:00:00+02:00", "--", ASK])
    for bad in (
        ["sparql", ASK],
        [*base, ASK],
        [*base, "--", ""],
        [*base, "--", "a\x00b"],
        [*base, "--", "x" * 20_001],
        [*base, "--out", "/tmp/x", "--", ASK],
        [*base, "--file", "/etc/passwd", "--", ASK],
        [*base, "--read-scope", "s.json", "--", ASK],
        [*base, "--include", "none", "--include", "claims", "--", ASK],
        [*base, "--include", "--", ASK],
        ["sparql", "--format", "table", "--max-rows", "10", "--timeout", "30", "--", ASK],
        ["sparql", "--format", "json", "--max-rows", "x", "--timeout", "30", "--", ASK],
        ["sparql", "--format", "json", "--max-rows", "10", "--timeout", "0", "--", ASK],
        ["sparql", "--max-rows", "10", "--format", "json", "--timeout", "30", "--", ASK],
        ["sparql", "--format", "json", "--", "--", ASK],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(bad)
