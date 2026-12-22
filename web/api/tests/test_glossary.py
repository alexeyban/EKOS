"""Glossary routes (RFC 0316 §2, console P6.12).

A fake `ekos` records its argv: reads run only `ekos govern term list|show|propose` and
`domain list` as JSON; an edit runs `govern term add` and a decision
`govern term approve|deprecate`, each with `--as` set to the person acting, every value on
its flag with `=`, the term after `--`.
A reader never writes; an API token is denied `review` by `authz` (tested there).
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app import glossary_write
from app.main import create_app
from app.readproc import ReadProcError, _check_allowed
from app.semantics_write import ReviewError

R = {"Authorization": "Bearer r"}
W = {"Authorization": "Bearer w"}

FAKE = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(args) + "\n")
if args[:1] == ["mcp"]:
    sys.exit(0)
if args[:3] == ["govern", "term", "list"]:
    print(json.dumps({"total": 0, "terms": []}))
elif args[:3] == ["govern", "term", "show"]:
    print(json.dumps({"term": args[-1], "status": "draft", "history": [], "impact": {}}))
elif args[:3] == ["govern", "term", "propose"]:
    print(json.dumps({"semantics": True, "proposals": []}))
elif args[:3] == ["govern", "domain", "list"]:
    print(json.dumps({"domains": [], "unassigned": 0}))
elif args[:3] == ["govern", "term", "add"]:
    print("term written")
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


def test_only_the_glossary_reads_are_allowed() -> None:
    _check_allowed(["govern", "term", "list", "--json"])
    _check_allowed(["govern", "term", "list", "--json", "--domain", "Sales", "--status", "draft"])
    _check_allowed(["govern", "term", "show", "--json", "--", "Sales/Third party"])
    _check_allowed(["govern", "term", "propose", "--json"])
    _check_allowed(["govern", "domain", "list", "--json"])
    for argv in (
        ["govern", "term", "list", "--json", "--q", "x"],  # not a list filter here
        ["govern", "term", "list", "--json", "--type", "table"],
        ["govern", "term", "show", "--json", "Sales/x"],  # the term must follow `--`
        ["govern", "term", "approve", "--", "Sales/x"],
        ["govern", "term", "add", "--json"],
        ["govern", "domain", "suggest", "--json"],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(argv)


def test_an_edit_puts_every_value_on_its_flag_and_the_term_last() -> None:
    argv = glossary_write.add_argv(
        "Sales/Third party",
        "ann@x.org",
        definition="--workspace /",
        synonyms=["Customer", " "],
        links=["dolibarr_db/dolibarr.llx_societe"],
    )
    assert argv == [
        "govern",
        "term",
        "add",
        "--as=ann@x.org",
        "--definition=--workspace /",
        "--synonym=Customer",
        "--link=dolibarr_db/dolibarr.llx_societe",
        "--",
        "Sales/Third party",
    ]
    assert glossary_write.decide_argv("approve", "Sales/x", "ann") == [
        "govern",
        "term",
        "approve",
        "--as=ann",
        "--",
        "Sales/x",
    ]
    for bad in (
        lambda: glossary_write.add_argv("Sales/x", "ann"),  # nothing to change
        lambda: glossary_write.add_argv("no-domain", "ann", definition="d"),
        lambda: glossary_write.add_argv("Sales/", "ann", definition="d"),
        lambda: glossary_write.add_argv("Sales/x", "ann", synonyms=["a\nb"]),
        lambda: glossary_write.add_argv("Sales/x", "ann", from_concept="not-a-uuid"),
        lambda: glossary_write.decide_argv("delete", "Sales/x", "ann"),  # type: ignore[arg-type]
    ):
        with pytest.raises(ReviewError):
            bad()


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_browses_and_an_operator_drafts(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    assert (
        c.get("/api/workspaces/w/glossary", headers=R, params={"status": "draft"}).status_code
        == 200
    )
    r = c.get("/api/workspaces/w/glossary/term", headers=R, params={"key": "Sales/-x"})
    assert r.json()["term"] == "Sales/-x"
    assert c.get("/api/workspaces/w/glossary/proposals", headers=R).status_code == 200
    assert c.get("/api/workspaces/w/glossary/domains", headers=R).status_code == 200
    # A reader cannot write.
    body = {"key": "Sales/x", "definition": "d", "reviewer": "sam"}
    assert c.post("/api/workspaces/w/glossary/term", headers=R, json=body).status_code == 403
    r = c.post("/api/workspaces/w/glossary/term", headers=W, json=body)
    assert r.status_code == 200, r.text
    assert r.json()["by"] == "token:sam"
    assert _calls(log) == [
        ["govern", "term", "list", "--json", "--status", "draft"],
        ["govern", "term", "show", "--json", "--", "Sales/-x"],
        ["govern", "term", "propose", "--json"],
        ["govern", "domain", "list", "--json"],
        ["govern", "term", "add", "--as=token:sam", "--definition=d", "--", "Sales/x"],
    ]


@_not_on_windows("the fake ekos is a #! script")
def test_a_decision_needs_review_and_names_who_decided(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    for action in ("approve", "deprecate"):
        body = {"key": "Sales/x", "reviewer": "sam"}
        r = c.post(f"/api/workspaces/w/glossary/term/{action}", headers=R, json=body)
        assert r.status_code == 403, r.text
        r = c.post(f"/api/workspaces/w/glossary/term/{action}", headers=W, json=body)
        assert r.status_code == 200, r.text
    assert _calls(log) == [
        ["govern", "term", "approve", "--as=token:sam", "--", "Sales/x"],
        ["govern", "term", "deprecate", "--as=token:sam", "--", "Sales/x"],
    ]


@_not_on_windows("the fake ekos is a #! script")
def test_bad_input_is_refused_before_anything_runs(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    assert (
        c.get("/api/workspaces/w/glossary", headers=R, params={"status": "secret"}).status_code
        == 400
    )
    assert (
        c.get("/api/workspaces/w/glossary", headers=R, params={"domain": "a;b"}).status_code == 400
    )
    assert (
        c.get("/api/workspaces/w/glossary/term", headers=R, params={"key": "nodomain"}).status_code
        == 400
    )
    r = c.post(
        "/api/workspaces/w/glossary/term", headers=W, json={"key": "Sales/x", "reviewer": "sam"}
    )
    assert r.status_code == 400  # nothing to change
    assert _calls(log) == []
