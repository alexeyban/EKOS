"""OpenLineage in (RFC 0317 §5; P6.16): `POST /api/openlineage/<tenant>/<project>`.

A fake `ekos` records its argv and the temp file it was given: the events reach
`ekos import openlineage --json -- <file>` one per line, the file is deleted afterwards, and the
post needs `operate`, a JSON body of at most 1 MiB, and is rate limited per caller.
"""

from __future__ import annotations

import json
import stat
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app import openlineage_ingest
from app.main import create_app
from app.readproc import _check_allowed

R = {"Authorization": "Bearer r"}
W = {"Authorization": "Bearer w"}

FAKE = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(args) + "\n")
if args[:1] == ["mcp"]:
    sys.exit(0)
if args[:2] == ["import", "openlineage"]:
    with open(args[-1]) as f:
        lines = [l for l in f.read().splitlines() if l]
    with open(os.environ["FAKE_LOG"] + ".events", "w") as f:
        f.write("\n".join(lines))
    print(json.dumps({"events": len(lines), "runs_written": 1}))
elif "--json" in args:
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


URL = "/api/openlineage/default/w"
EVENT = {
    "eventType": "COMPLETE",
    "eventTime": "2026-12-23T09:00:00Z",
    "producer": "https://example.org/airflow",
    "run": {"runId": "r1"},
    "job": {"namespace": "airflow", "name": "j"},
}


def test_the_runs_read_is_allowed() -> None:
    _check_allowed(["govern", "openlineage", "--json"])


@_not_on_windows("the fake ekos is a #! script")
def test_a_writer_posts_events_and_the_file_is_gone_afterwards(
    setup: tuple[TestClient, Path],
) -> None:
    c, log = setup
    r = c.post(URL, headers=W, json=[EVENT, {**EVENT, "eventType": "START"}])
    assert r.status_code == 200, r.text
    assert r.json() == {"events": 2, "runs_written": 1}
    (call,) = _calls(log)
    assert call[:4] == ["import", "openlineage", "--json", "--"]
    assert not Path(call[4]).exists(), "the temp file is deleted"
    sent = Path(str(log) + ".events").read_text().splitlines()
    assert [json.loads(line)["eventType"] for line in sent] == ["COMPLETE", "START"]
    assert c.get("/api/workspaces/w/catalog/openlineage", headers=R).status_code == 200


@_not_on_windows("the fake ekos is a #! script")
def test_a_reader_a_stranger_and_bad_bodies_are_refused(setup: tuple[TestClient, Path]) -> None:
    c, log = setup
    assert c.post(URL, headers=R, json=EVENT).status_code == 403
    assert c.post("/api/openlineage/default/nowhere", headers=W, json=EVENT).status_code == 404
    assert c.post("/api/openlineage/acme/w", headers=W, json=EVENT).status_code == 404
    assert c.post(URL, headers=W, content=b"not json").status_code == 400
    assert c.post(URL, headers=W, json=[]).status_code == 400
    assert c.post(URL, headers=W, json=[1, 2]).status_code == 400
    big = b'{"x": "' + b"a" * (1 << 20) + b'"}'
    assert c.post(URL, headers=W, content=big).status_code == 413
    assert _calls(log) == []


def test_the_limiter_counts_per_caller_within_its_window() -> None:
    lim = openlineage_ingest.Limiter(limit=2, window=60.0)
    assert lim.allow("a", now=0.0) and lim.allow("a", now=1.0)
    assert not lim.allow("a", now=2.0)
    assert lim.allow("b", now=2.0), "another caller has its own allowance"
    assert lim.allow("a", now=61.0), "the window moves on"


@_not_on_windows("the fake ekos is a #! script")
def test_too_many_posts_are_refused(
    setup: tuple[TestClient, Path], monkeypatch: pytest.MonkeyPatch
) -> None:
    c, _ = setup
    monkeypatch.setattr(openlineage_ingest, "LIMITER", openlineage_ingest.Limiter(limit=1))
    assert c.post(URL, headers=W, json=EVENT).status_code == 200
    assert c.post(URL, headers=W, json=EVENT).status_code == 429
