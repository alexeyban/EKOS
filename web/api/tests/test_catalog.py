"""Catalog routes (RFC 0315 to 0318, console P6.11).

A fake `ekos` records its argv: the console runs only `ekos govern home|search|asset --json` with
checked filters, and the search text or asset name always after `--`, so nothing a person types is
read as a flag.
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

FAKE = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(args) + "\n")
if args[:1] == ["mcp"]:
    sys.exit(0)
if args[:2] == ["govern", "home"]:
    print(json.dumps({"assets": {"total": 3, "by_type": {"table": 1}, "by_layer": {}},
                      "domains": {"domains": [], "unassigned": 1}, "quality": {"rules": 0},
                      "products": [], "terms": {"total": 0, "by_status": {}},
                      "labels": {"per_label": []}, "current_compile": True}))
elif args[:2] == ["govern", "search"]:
    item = {"type": "table", "qualified_name": "db/s.t", "name": "t"}
    print(json.dumps({"total": 1, "items": [item]}))
elif args[:2] == ["govern", "lineage"]:
    print(json.dumps({"root": args[-1], "nodes": [], "edges": []}))
elif args[:2] == ["govern", "asset"]:
    print(json.dumps({"asset": {"qualified_name": args[-1]}, "not_yet": []}))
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


def _calls(log: Path) -> list[list[str]]:
    calls = [json.loads(line) for line in log.read_text().splitlines() if line]
    return [c for c in calls if c[:1] != ["mcp"]]


def test_only_the_catalog_reads_are_allowed() -> None:
    _check_allowed(["govern", "home", "--json"])
    _check_allowed(
        ["govern", "search", "--json", "--type", "table", "--limit", "5", "--", "llx societe"]
    )
    _check_allowed(["govern", "search", "--json", "--", "--workspace"])  # text after `--` is text
    _check_allowed(["govern", "asset", "--json", "--", "dolibarr_db/dolibarr.llx_societe"])
    for argv in (
        ["govern", "home"],  # not the --json shape
        ["govern", "domain", "confirm", "--json"],  # a write
        ["govern", "label", "downgrade", "x", "email"],
        ["govern", "search", "--json", "--workspace", "/"],
        ["govern", "search", "--json", "--", "a", "b"],  # one value, last
        ["govern", "search", "--json", "--type", "table;rm"],
        ["govern", "asset", "--json", "x"],  # the name must follow `--`
        ["govern", "asset", "--json", "--", "a\nb"],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(argv)


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_opens_the_home_searches_and_opens_an_asset(
    setup: tuple[TestClient, Path],
) -> None:
    c, log = setup
    assert c.get("/api/workspaces/w/catalog", headers=R).json()["assets"]["total"] == 3
    r = c.get(
        "/api/workspaces/w/catalog/search",
        params={
            "q": "-x societe",
            "type": "table",
            "label": "email",
            "quality": "warning",
            "limit": 7,
        },
        headers=R,
    )
    assert r.status_code == 200, r.text
    r = c.get(
        "/api/workspaces/w/catalog/asset", params={"name": "lakehouse/silver/a__b"}, headers=R
    )
    assert r.json()["asset"]["qualified_name"] == "lakehouse/silver/a__b"
    assert _calls(log) == [
        ["govern", "home", "--json"],
        [
            "govern",
            "search",
            "--json",
            "--type",
            "table",
            "--quality",
            "warning",
            "--label",
            "email",
            "--limit",
            "7",
            "--",
            "-x societe",
        ],
        ["govern", "asset", "--json", "--", "lakehouse/silver/a__b"],
    ]


@_not_on_windows("the fake ekos is a #! script")
def test_bi_dashboards_and_charts_are_searchable_by_type_and_layer(
    setup: tuple[TestClient, Path],
) -> None:
    """RFC 0319 P7.10: BI dashboards and charts are catalog assets in the `bi` layer."""
    c, log = setup
    for t in ("dashboard", "chart"):
        r = c.get(
            "/api/workspaces/w/catalog/search", params={"type": t, "layer": "bi"}, headers=R
        )
        assert r.status_code == 200, r.text
    assert _calls(log)[-1][:7] == ["govern", "search", "--json", "--type", "chart", "--layer", "bi"]


@_not_on_windows("the fake ekos is a #! script")
def test_bad_filters_are_refused_before_anything_runs(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    for params in (
        {"type": "tabel"},
        {"layer": "attic"},
        {"quality": "great"},
        {"state": "secret"},
        {"domain": "a;b"},
        {"q": "a\x00b"},
    ):
        r = c.get("/api/workspaces/w/catalog/search", params=params, headers=R)
        assert r.status_code == 400, (params, r.text)
    assert (
        c.get("/api/workspaces/w/catalog/asset", params={"name": "a\tb"}, headers=R).status_code
        == 400
    )
    assert _calls(log) == []


@_not_on_windows("the fake ekos is a #! script")
def test_a_stranger_sees_nothing(setup: tuple[TestClient, Path]) -> None:
    c, _ = setup
    assert c.get("/api/workspaces/w/catalog").status_code == 401


def test_only_the_lineage_read_is_allowed() -> None:
    _check_allowed(
        ["govern", "lineage", "--json", "--direction", "up", "--depth", "3", "--", "db/s.t"]
    )
    for argv in (
        ["govern", "lineage", "--json", "db/s.t"],  # the name must follow `--`
        ["govern", "lineage", "--json", "--type", "table", "--", "x"],
        ["govern", "lineage", "--json", "--direction", "up;x", "--", "x"],
        ["govern", "lineage", "--json"],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(argv)


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_opens_an_assets_lineage(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    r = c.get(
        "/api/workspaces/w/catalog/lineage",
        params={"name": "-x", "direction": "down", "depth": 2, "level": "column"},
        headers=R,
    )
    assert r.status_code == 200, r.text
    assert r.json()["root"] == "-x"
    for params in (
        {"name": "x", "direction": "sideways"},
        {"name": "x", "depth": 9},
        {"name": "x", "level": "row"},
    ):
        bad = c.get("/api/workspaces/w/catalog/lineage", params=params, headers=R)
        assert bad.status_code in (400, 422), params
    assert _calls(log) == [
        [
            "govern",
            "lineage",
            "--json",
            "--direction",
            "down",
            "--depth",
            "2",
            "--level",
            "column",
            "--",
            "-x",
        ]
    ]
