"""Quality, products and estate health in the console (RFC 0318 §3, §4, §7; console P6.14).

A fake `ekos` records its argv: reads are `ekos govern quality|health|product … --json` with
checked filters; writes put every value on its flag and the names after `--`, under the signed-in
identity; publishing and label decisions need `review`, a domain's owners `admin`.
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app import catalog_write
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
if args[:2] in (["govern", "quality"], ["govern", "health"]):
    print(json.dumps({"domains": [], "assets": []}))
elif args[:3] == ["govern", "product", "list"]:
    print(json.dumps({"total": 0, "products": []}))
elif args[:3] == ["govern", "product", "show"]:
    print(json.dumps({"product": {"name": args[-1]}, "status": "proposal"}))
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


def test_only_these_reads_are_allowed() -> None:
    ok = [
        ["govern", "quality", "--json", "--band", "failing", "--limit", "50"],
        ["govern", "health", "--json", "--list", "unowned", "--domain", "Sales"],
        ["govern", "product", "list", "--json"],
        ["govern", "product", "show", "--json", "--", "Sales by month"],
    ]
    for argv in ok:
        _check_allowed(argv)
    bad = [
        ["govern", "quality", "--json", "--output", "x"],
        ["govern", "health", "--json", "--list"],
        ["govern", "product", "show", "--json", "x"],
        ["govern", "product", "add", "x"],
        ["govern", "label", "confirm", "a.b", "email"],
    ]
    for argv in bad:
        with pytest.raises(ReadProcError):
            _check_allowed(argv)


def test_writes_put_every_value_on_its_flag_and_the_names_last() -> None:
    assert catalog_write.product_add_argv(
        "--sales", "sam", purpose="--x", terms=["Sales/Revenue"]
    ) == [
        "govern",
        "product",
        "add",
        "--as=sam",
        "--purpose=--x",
        "--term=Sales/Revenue",
        "--",
        "--sales",
    ]
    assert catalog_write.product_publish_argv("sales", "ann") == [
        "govern",
        "product",
        "publish",
        "--as=ann",
        "--",
        "sales",
    ]
    assert catalog_write.label_argv("confirm", "db/s.t.email", "email", "ann", None) == [
        "govern",
        "label",
        "confirm",
        "--as=ann",
        "--",
        "db/s.t.email",
        "email",
    ]
    assert catalog_write.domain_add_argv(
        "Sales", "ann", owners=["ann"], rules=["qualified:db/s.t*"]
    ) == [
        "govern",
        "domain",
        "add",
        "--as=ann",
        "--owner=ann",
        "--rule=qualified:db/s.t*",
        "--",
        "Sales",
    ]
    for bad in (
        lambda: catalog_write.label_argv("downgrade", "db/s.t.email", "email", "ann", " "),
        lambda: catalog_write.label_argv("confirm", "nodot", "email", "ann", None),
        lambda: catalog_write.label_argv("confirm", "a.b", "E-Mail!", "ann", None),
        lambda: catalog_write.domain_add_argv("Sales", "ann"),
        lambda: catalog_write.domain_add_argv("Sales", "ann", rules=["owner:me"]),
        lambda: catalog_write.domain_add_argv("a/b", "ann", owners=["ann"]),
        lambda: catalog_write.product_add_argv("x", "ann", terms=["noslash"]),
    ):
        with pytest.raises(ReviewError):
            bad()


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_reads_and_each_write_needs_its_role(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    base = "/api/workspaces/w/catalog"
    assert c.get(f"{base}/quality", headers=R, params={"band": "failing"}).status_code == 200
    r = c.get(f"{base}/health", headers=R, params={"list": "unowned", "domain": "unassigned"})
    assert r.status_code == 200, r.text
    assert c.get(f"{base}/products", headers=R).status_code == 200
    assert c.get(f"{base}/product", headers=R, params={"name": "-p"}).json()["status"] == "proposal"
    writes = [
        ("/product", {"name": "p", "owner": "ann", "reviewer": "sam"}),
        ("/product/publish", {"name": "p", "reviewer": "sam"}),
        ("/label/confirm", {"column": "db/s.t.email", "label": "email", "reviewer": "sam"}),
        (
            "/label/downgrade",
            {"column": "db/s.t.email", "label": "email", "reason": "hashed", "reviewer": "sam"},
        ),
    ]
    for path, body in writes:
        assert c.post(f"{base}{path}", headers=R, json=body).status_code == 403
        r = c.post(f"{base}{path}", headers=W, json=body)
        assert r.status_code == 200, (path, r.text)
        assert r.json()["by"] == "token:sam"
    assert _calls(log) == [
        ["govern", "quality", "--json", "--band", "failing", "--limit", "200"],
        [
            "govern",
            "health",
            "--json",
            "--list",
            "unowned",
            "--domain",
            "unassigned",
            "--limit",
            "200",
        ],
        ["govern", "product", "list", "--json"],
        ["govern", "product", "show", "--json", "--", "-p"],
        ["govern", "product", "add", "--as=token:sam", "--owner=ann", "--", "p"],
        ["govern", "product", "publish", "--as=token:sam", "--", "p"],
        ["govern", "label", "confirm", "--as=token:sam", "--", "db/s.t.email", "email"],
        [
            "govern",
            "label",
            "downgrade",
            "--as=token:sam",
            "--reason=hashed",
            "--",
            "db/s.t.email",
            "email",
        ],
    ]


@_not_on_windows("the fake ekos is a #! script")
def test_a_domain_needs_admin_and_bad_input_runs_nothing(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    base = "/api/workspaces/w/catalog"
    body = {"name": "Sales", "owners": ["ann"], "reviewer": "sam"}
    assert c.post(f"{base}/domain", headers=R, json=body).status_code == 403
    assert c.get(f"{base}/health", headers=R, params={"list": "secrets"}).status_code == 400
    assert c.get(f"{base}/quality", headers=R, params={"layer": "source"}).status_code == 400
    assert c.get(f"{base}/quality", headers=R, params={"domain": "a;b"}).status_code == 400
    r = c.post(f"{base}/label/downgrade", headers=W, json={"column": "a.b", "label": "email"})
    assert r.status_code == 400
    assert _calls(log) == []
