"""Access policies, requests and the audit view in the console (RFC 0318 §5-6; console P6.15).

A fake `ekos` records its argv: reads are `ekos govern policy|request … --json` and `govern audit`
with checked filters; writes put every value on its flag and names and ids after `--`, under the
signed-in identity; approving, withdrawing and deciding need `review`.
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app import access_write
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
if "--json" in args:
    print(json.dumps({"total": 0, "argv": args}))
else:
    print("written")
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


ID = "0d3c2f8e-1b7a-5c4d-9e6f-a1b2c3d4e5f6"


def test_only_these_reads_are_allowed() -> None:
    for argv in (
        ["govern", "policy", "list", "--json"],
        ["govern", "policy", "show", "--json", "--", "p"],
        ["govern", "request", "list", "--json", "--state", "requested", "--requester", "sam"],
        ["govern", "request", "show", "--json", "--", ID],
        ["govern", "audit", "--json", "--subject", "policy p", "--limit", "10"],
    ):
        _check_allowed(argv)
    for argv in (
        ["govern", "policy", "add", "p"],
        ["govern", "policy", "approve", "p"],
        ["govern", "request", "list", "--json", "--days", "3"],
        ["govern", "audit", "--json", "--output", "x"],
        ["govern", "request", "show", "--json", ID],
    ):
        with pytest.raises(ReadProcError):
            _check_allowed(argv)


def test_writes_put_every_value_on_its_flag_and_the_names_last() -> None:
    assert access_write.policy_argv(
        "p",
        "ann",
        on="asset:db/s.t",
        to="group:analysts",
        row_filter="--org_id = 1",
        masks=["email=hash"],
        min_group_size=10,
        expires="2027-06-30",
    ) == [
        "govern",
        "policy",
        "add",
        "--as=ann",
        "--on=asset:db/s.t",
        "--to=group:analysts",
        "--row-filter=--org_id = 1",
        "--mask=email=hash",
        "--min-group-size=10",
        "--expires=2027-06-30",
        "--",
        "p",
    ]
    assert access_write.raise_argv("product:sales", "study", 14, "sam") == [
        "govern",
        "request",
        "raise",
        "--as=sam",
        "--on=product:sales",
        "--purpose=study",
        "--days=14",
    ]
    assert access_write.request_decision_argv("refuse", ID, "ann", "no") == [
        "govern",
        "request",
        "refuse",
        "--as=ann",
        "--reason=no",
        "--",
        ID,
    ]
    for bad in (
        lambda: access_write.policy_argv("Bad Name", "ann"),
        lambda: access_write.policy_argv("p", "ann", on="table:x"),
        lambda: access_write.policy_argv("p", "ann", to="team:x"),
        lambda: access_write.policy_argv("p", "ann", masks=["email=scramble"]),
        lambda: access_write.policy_argv("p", "ann", min_group_size=1),
        lambda: access_write.policy_argv("p", "ann", expires="30/06/2027"),
        lambda: access_write.policy_decision_argv("withdraw", "p", "ann", " "),
        lambda: access_write.raise_argv("label:email", "x", 3, "sam"),
        lambda: access_write.raise_argv("product:sales", " ", 3, "sam"),
        lambda: access_write.raise_argv("product:sales", "x", 400, "sam"),
        lambda: access_write.request_decision_argv("approve", "not-a-uuid", "ann"),
        lambda: access_write.request_decision_argv("refuse", ID, "ann"),
    ):
        with pytest.raises(ReviewError):
            bad()


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_reads_and_each_write_needs_its_role(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    base = "/api/workspaces/w/catalog"
    for path, params in (
        ("/policies", {}),
        ("/policy", {"name": "p"}),
        ("/requests", {"state": "requested"}),
        ("/request", {"id": ID}),
        ("/audit", {"subject": "policy p"}),
    ):
        r = c.get(f"{base}{path}", headers=R, params=params)
        assert r.status_code == 200, (path, r.text)
    writes = [
        ("/policy", {"name": "p", "on": "product:sales", "to": "role:viewer", "reviewer": "ann"}),
        ("/policy/approve", {"name": "p", "reviewer": "lee"}),
        ("/policy/withdraw", {"name": "p", "reason": "replaced", "reviewer": "ann"}),
        ("/request", {"on": "product:sales", "purpose": "study", "days": 7, "reviewer": "sam"}),
        ("/request/approve", {"id": ID, "reviewer": "ann"}),
        ("/request/refuse", {"id": ID, "reason": "no", "reviewer": "ann"}),
    ]
    for path, body in writes:
        assert c.post(f"{base}{path}", headers=R, json=body).status_code == 403, path
        r = c.post(f"{base}{path}", headers=W, json=body)
        assert r.status_code == 200, (path, r.text)
    assert _calls(log) == [
        ["govern", "policy", "list", "--json"],
        ["govern", "policy", "show", "--json", "--", "p"],
        ["govern", "request", "list", "--json", "--state", "requested"],
        ["govern", "request", "show", "--json", "--", ID],
        ["govern", "audit", "--json", "--subject", "policy p", "--limit", "500"],
        [
            "govern",
            "policy",
            "add",
            "--as=token:ann",
            "--on=product:sales",
            "--to=role:viewer",
            "--",
            "p",
        ],
        ["govern", "policy", "approve", "--as=token:lee", "--", "p"],
        ["govern", "policy", "withdraw", "--as=token:ann", "--reason=replaced", "--", "p"],
        [
            "govern",
            "request",
            "raise",
            "--as=token:sam",
            "--on=product:sales",
            "--purpose=study",
            "--days=7",
        ],
        ["govern", "request", "approve", "--as=token:ann", "--", ID],
        ["govern", "request", "refuse", "--as=token:ann", "--reason=no", "--", ID],
    ]


@_not_on_windows("the fake ekos is a #! script")
def test_bad_input_runs_nothing(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    base = "/api/workspaces/w/catalog"
    assert c.get(f"{base}/requests", headers=R, params={"state": "secret"}).status_code == 400
    assert c.get(f"{base}/request", headers=R, params={"id": "x"}).status_code == 400
    assert c.get(f"{base}/audit", headers=R, params={"subject": "who; rm"}).status_code == 400
    assert c.get(f"{base}/policy", headers=R, params={"name": "Bad Name"}).status_code == 400
    body = {"id": ID, "reviewer": "ann"}
    assert c.post(f"{base}/request/refuse", headers=W, json=body).status_code == 400
    assert _calls(log) == []
