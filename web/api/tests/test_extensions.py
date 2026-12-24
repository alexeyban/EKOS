"""RFC 0198: extension pages in the console — a panel runs only a read command of the catalogue,
with its own flags, in the workspace; a page cannot make the console run anything else."""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from app import catalogue, extensions, models, readproc
from app.main import create_app

OWNER = {"Authorization": "Bearer w-tok"}
READER = {"Authorization": "Bearer r-tok"}


def _flag(name: str) -> dict:
    return {
        "id": name,
        "long": name,
        "index": None,
        "kind": "flag",
        "multiple": False,
        "required": False,
        "possible": [],
        "default": [],
        "value_name": None,
        "help": "",
    }


CATALOGUE = {
    "version": "test",
    "commands": [
        {
            "path": ["lake", "status"],
            "about": "",
            "class": "read",
            "metered": False,
            "args": [_flag("json")],
        },
        {
            "path": ["lake", "sync"],
            "about": "",
            "class": "external",
            "metered": False,
            "args": [_flag("json")],
        },
    ],
}


def _page(command: list[str]) -> dict:
    return {
        "schema_version": 1,
        "extensions": [
            {
                "name": "lake",
                "pages": [
                    {
                        "id": "lake",
                        "title": "Lake",
                        "description": "",
                        "panels": [
                            {
                                "id": "health",
                                "title": "Health",
                                "command": command,
                                "view": {"kind": "table", "rows": "/rows", "columns": []},
                                "empty": "none",
                            }
                        ],
                        "actions": [{"label": "Sync", "command": ["lake", "sync"]}],
                    }
                ],
            }
        ],
    }


@pytest.fixture
def setup(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, reset_settings: None
) -> Iterator[tuple[TestClient, str, list]]:
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_TOKEN", "r-tok")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_WRITE_TOKEN", "w-tok")
    monkeypatch.setenv("EKOS_CONSOLE_CONSOLE_DB", str(tmp_path / "c.db"))
    monkeypatch.setenv("EKOS_CONSOLE_SESSION_SECRET", "s")
    monkeypatch.setattr(catalogue, "_cached", CATALOGUE)
    monkeypatch.setattr(extensions, "_cached", _page(["lake", "status", "--json"]))
    ran: list = []

    async def fake_read(ekos_bin, path, argv, **_):
        ran.append(argv)
        return {"rows": [{"table": "public.orders", "bronze": "healthy"}]}

    monkeypatch.setattr(readproc, "read_checked_json", fake_read)
    ws = tmp_path / "ws"
    ws.mkdir()
    (ws / "ekos.toml").write_text("")
    with TestClient(create_app()) as c:
        models.add_workspace(models.Workspace(id="w", name="w", path=str(ws)))
        yield c, "w", ran


def test_the_pages_are_listed_with_their_extension(setup) -> None:
    c, _, _ = setup
    r = c.get("/api/extensions", headers=READER)
    assert r.status_code == 200
    page = r.json()["pages"][0]
    assert (page["extension"], page["id"], page["actions"][0]["command"]) == (
        "lake",
        "lake",
        ["lake", "sync"],
    )


def test_a_reader_gets_a_panels_data_from_its_read_command(setup) -> None:
    c, wid, ran = setup
    r = c.get(f"/api/workspaces/{wid}/extensions/lake/lake/health", headers=READER)
    assert r.status_code == 200, r.text
    assert r.json()["rows"][0]["bronze"] == "healthy"
    assert ran == [["lake", "status", "--json"]]


@pytest.mark.parametrize(
    "command",
    [
        ["lake", "sync", "--json"],  # not a read command
        ["lake", "status", "--output=/x"],  # not one of its flags
        ["lake", "status", "/etc/passwd"],  # not a flag at all
        ["nothing"],  # not in the catalogue
    ],
)
def test_a_panel_that_is_not_a_plain_read_is_refused_and_nothing_runs(
    setup, monkeypatch: pytest.MonkeyPatch, command: list[str]
) -> None:
    c, wid, ran = setup
    monkeypatch.setattr(extensions, "_cached", _page(command))
    r = c.get(f"/api/workspaces/{wid}/extensions/lake/lake/health", headers=OWNER)
    assert r.status_code == 404
    assert ran == []


def test_an_unknown_panel_is_404(setup) -> None:
    c, wid, ran = setup
    r = c.get(f"/api/workspaces/{wid}/extensions/lake/lake/nope", headers=READER)
    assert r.status_code == 404
    assert ran == []


def test_a_binary_without_the_command_has_no_pages(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    import asyncio

    monkeypatch.setattr(extensions, "_cached", None)
    fake = tmp_path / "old-ekos"

    class Proc:
        returncode = 2

        async def communicate(self):
            return b"", b"error: unrecognized subcommand 'extensions'"

    async def spawn(argv, **_):
        assert argv[1:] == ["extensions", "--json"]
        return Proc()

    monkeypatch.setattr(extensions._proc, "spawn", spawn)
    spec = asyncio.run(extensions.load(str(fake)))
    assert extensions.pages(spec) == []


def _value(name: str, required: bool = False) -> dict:
    return {**_flag(name), "kind": "value", "required": required}


V3_CATALOGUE = {
    "version": "test",
    "commands": [
        *CATALOGUE["commands"],
        {
            "path": ["lake", "report"],
            "about": "",
            "class": "read",
            "metered": False,
            "args": [_flag("json"), _value("package"), _value("step")],
        },
        {
            "path": ["lake", "translate"],
            "about": "",
            "class": "external",
            "metered": True,
            "args": [_value("package", required=True), _flag("allow-metered")],
        },
    ],
}


def _v3_page() -> dict:
    spec = _page(["lake", "status", "--json"])
    page = spec["extensions"][0]["pages"][0]
    page["panels"].append(
        {
            "id": "step",
            "title": "Step",
            "command": ["lake", "report", "--json"],
            "view": {
                "kind": "code",
                "left": "/o",
                "right": "/s",
                "left_label": "",
                "right_label": "",
            },
            "empty": "",
            "params": ["package", "step"],
        }
    )
    page["params"] = [
        {
            "name": "package",
            "label": "Package",
            "source": "health",
            "rows": "/rows",
            "key": "/table",
        }
    ]
    return spec


def test_rfc0207_a_panel_gets_its_selections_as_value_options(
    setup, monkeypatch: pytest.MonkeyPatch
) -> None:
    c, wid, ran = setup
    monkeypatch.setattr(catalogue, "_cached", V3_CATALOGUE)
    monkeypatch.setattr(extensions, "_cached", _v3_page())
    url = f"/api/workspaces/{wid}/extensions/lake/lake/step"
    r = c.get(url, params={"package": "etl", "step": "calc amount", "other": "x"}, headers=READER)
    assert r.status_code == 200, r.text
    assert ran == [["lake", "report", "--json", "--package=etl", "--step=calc amount"]]


@pytest.mark.parametrize(
    "params",
    [
        {"package": "etl"},
        {"package": "etl", "step": ""},
        {"package": "a\x00b", "step": "s"},
        {"package": "x" * 513, "step": "s"},
    ],
)
def test_rfc0207_a_missing_or_bad_selection_is_422_and_nothing_runs(
    setup, monkeypatch: pytest.MonkeyPatch, params: dict
) -> None:
    c, wid, ran = setup
    monkeypatch.setattr(catalogue, "_cached", V3_CATALOGUE)
    monkeypatch.setattr(extensions, "_cached", _v3_page())
    r = c.get(f"/api/workspaces/{wid}/extensions/lake/lake/step", params=params, headers=READER)
    assert r.status_code == 422, r.text
    assert ran == []


def test_rfc0207_a_selection_must_be_a_value_option_of_the_read_command(
    setup, monkeypatch: pytest.MonkeyPatch
) -> None:
    c, wid, ran = setup
    monkeypatch.setattr(catalogue, "_cached", V3_CATALOGUE)
    spec = _v3_page()
    spec["extensions"][0]["pages"][0]["panels"][1]["command"] = ["lake", "status", "--json"]
    monkeypatch.setattr(extensions, "_cached", spec)
    r = c.get(
        f"/api/workspaces/{wid}/extensions/lake/lake/step",
        params={"package": "a", "step": "b"},
        headers=READER,
    )
    assert r.status_code == 404
    assert ran == []


def test_rfc0207_allow_metered_needs_the_tenants_permission(
    setup, monkeypatch: pytest.MonkeyPatch
) -> None:
    c, wid, _ = setup
    monkeypatch.setattr(catalogue, "_cached", V3_CATALOGUE)
    body = {
        "command": ["lake", "translate"],
        "args": {"package": "etl", "allow-metered": True},
        "confirm": "lake translate",
    }
    r = c.post(f"/api/workspaces/{wid}/cli", json=body, headers=OWNER)
    assert r.status_code == 409, r.text
    assert "metered" in r.json()["detail"]


def _modules_spec(health: list[str]) -> dict:
    spec = _page(["lake", "status", "--json"])
    lake = spec["extensions"][0]["pages"][0]
    lake["module"] = "lakehouse"
    capture = {**lake, "id": "capture", "title": "Capture", "module": "capture", "health": health}
    spec["extensions"][0]["pages"].append(capture)
    return spec


def test_a_module_page_is_shown_only_when_its_health_check_says_ok(
    setup, monkeypatch: pytest.MonkeyPatch
) -> None:
    """RFC 0320 §4.1 (P7.13): a set without ekos-cdc shows no Capture."""
    from app.routes import extensions as routes

    c, wid, ran = setup
    monkeypatch.setattr(extensions, "_cached", _modules_spec(["lake", "status", "--json"]))
    answer = {"ok": False, "reason": "ekos-cdc is not configured"}

    async def fake_read(ekos_bin, path, argv, **_):
        ran.append(argv)
        return answer

    monkeypatch.setattr(readproc, "read_checked_json", fake_read)
    routes._health.clear()
    r = c.get(f"/api/workspaces/{wid}/modules", headers=READER)
    assert r.status_code == 200, r.text
    body = r.json()
    assert [m["id"] for m in body["modules"]][:3] == ["sources", "capture", "lakehouse"]
    pages = {p["id"]: p for p in body["pages"]}
    assert pages["lake"]["shown"] and pages["lake"]["module"] == "lakehouse"
    assert not pages["capture"]["shown"]
    assert pages["capture"]["reason"] == "ekos-cdc is not configured"
    # Cached for a minute; once cleared, a healthy answer shows it.
    answer = {"ok": True, "reason": ""}
    c.get(f"/api/workspaces/{wid}/modules", headers=READER)
    assert ran.count(["lake", "status", "--json"]) == 1
    routes._health.clear()
    pages = {
        p["id"]: p for p in c.get(f"/api/workspaces/{wid}/modules", headers=READER).json()["pages"]
    }
    assert pages["capture"]["shown"]


def test_a_health_check_that_is_not_a_plain_read_hides_the_page_and_runs_nothing(
    setup, monkeypatch: pytest.MonkeyPatch
) -> None:
    from app.routes import extensions as routes

    c, wid, ran = setup
    monkeypatch.setattr(extensions, "_cached", _modules_spec(["lake", "sync", "--json"]))
    routes._health.clear()
    pages = {
        p["id"]: p for p in c.get(f"/api/workspaces/{wid}/modules", headers=READER).json()["pages"]
    }
    assert not pages["capture"]["shown"] and "not a read command" in pages["capture"]["reason"]
    assert ran == []
