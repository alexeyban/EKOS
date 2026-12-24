"""EKOS RFC 0320 §4.2, §4.3 (P7.14): Superset at /bi/ behind the console. Superset is a recorder
here: what is checked is who gets through, what reaches Superset (the proxy's identity, never the
client's, never the console's credentials), and which cookies come back."""

# ruff: noqa: F811 — the fixtures imported from test_tenants are requested by name below.
from __future__ import annotations

import httpx
import pytest
from fastapi.testclient import TestClient

import app.settings as settings_mod
from app.routes import bi
from tests.test_mcp_gateway import token
from tests.test_tenants import SECRET, As, _cookie, client, env, world  # noqa: F401

BI = "http://superset.internal:8088"
PROXY_SECRET = "bi-proxy-secret"


class Superset:
    def __init__(self) -> None:
        self.seen: list[httpx.Request] = []
        self.set_cookies: list[str] = []
        self.location: str | None = None

    def handler(self, request: httpx.Request) -> httpx.Response:
        self.seen.append(request)
        headers = [("content-type", "text/html")]
        headers += [("set-cookie", c) for c in self.set_cookies]
        if self.location:
            return httpx.Response(302, headers=[*headers, ("location", self.location)])
        return httpx.Response(200, headers=headers, content=b"<html>superset</html>")


@pytest.fixture
def superset(monkeypatch: pytest.MonkeyPatch, client: TestClient) -> Superset:
    monkeypatch.setenv("EKOS_CONSOLE_BI_URL", BI)
    monkeypatch.setenv("EKOS_CONSOLE_BI_PROXY_SECRET", PROXY_SECRET)
    settings_mod._settings = None
    s = Superset()
    monkeypatch.setattr(
        bi, "_client", lambda: httpx.AsyncClient(transport=httpx.MockTransport(s.handler))
    )
    return s


def as_person(who: As, cookies: dict[str, str] | None = None, **headers):
    """`who`'s console session plus extra cookies and headers, as a browser would send them."""
    jar = "; ".join([who._headers["Cookie"], *(f"{k}={v}" for k, v in (cookies or {}).items())])
    return {**headers, "Cookie": jar}


def test_without_a_console_session_there_is_no_superset(world, client, superset) -> None:
    client.cookies.clear()
    assert client.get("/bi/superset/welcome/").status_code == 401
    assert superset.seen == []


def test_an_api_token_never_gets_a_superset_session(world, client, superset) -> None:
    bot, _ = token(world, client, role="operator")
    r = bot.get("/bi/superset/welcome/")
    assert r.status_code == 403 and "MCP gateway" in r.json()["detail"]
    assert superset.seen == []


def test_superset_gets_the_proxys_identity_and_never_the_clients(world, client, superset) -> None:
    vic = world["vic"]
    client.cookies.clear()
    r = client.get(
        "/bi/superset/dashboard/2/?standalone=1",
        headers=as_person(
            vic,
            {"ekos_bi_session": "theirs"},
            **{
                "X-EKOS-User": "admin",
                "X-EKOS-Proxy": "guess",
                "X-EKOS-Groups": "bi-admins",
                "Authorization": "Bearer stolen",
            },
        ),
    )
    assert r.status_code == 200 and r.text == "<html>superset</html>"
    sent = superset.seen[-1]
    assert str(sent.url) == f"{BI}/bi/superset/dashboard/2/?standalone=1"
    assert sent.headers["x-ekos-user"] == "sub-vic@acme.io", "the console's subject, not forged"
    assert sent.headers["x-ekos-proxy"] == PROXY_SECRET
    assert sent.headers["x-ekos-groups"] == ""
    assert "authorization" not in sent.headers
    cookie = sent.headers.get("cookie", "")
    assert "session=" not in cookie.replace("ekos_bi_session", ""), "no console cookie"
    assert "ekos_bi_session" not in cookie, "not this person's yet: no owner mark"


def test_superset_can_set_only_its_own_cookies(world, client, superset) -> None:
    superset.set_cookies = [
        "ekos_bi_session=abc; Path=/bi; HttpOnly",
        "session=overwrite-the-console; Path=/",
    ]
    client.cookies.clear()
    r = client.get("/bi/login/", headers=as_person(world["vic"]))
    cookies = r.headers.get_list("set-cookie")
    assert any(c.startswith("ekos_bi_session=abc") for c in cookies)
    assert not any(c.startswith("session=") for c in cookies), "the console's cookie is safe"
    owner = [c for c in cookies if c.startswith("ekos_bi_owner=")]
    assert owner and "Path=/bi" in owner[0]


def test_a_superset_session_follows_its_person_and_no_one_else(world, client, superset) -> None:
    vic, olga = world["vic"], world["olga"]
    mark = bi.owner_mark("sub-vic@acme.io", SECRET)
    client.cookies.clear()
    client.get(
        "/bi/superset/welcome/",
        headers=as_person(vic, {"ekos_bi_session": "vics", "ekos_bi_owner": mark}),
    )
    assert "ekos_bi_session=vics" in superset.seen[-1].headers.get("cookie", "")
    # Olga signs in to the console in the same browser: Vic's Superset session is not hers.
    client.cookies.clear()
    r = client.get(
        "/bi/superset/welcome/",
        headers=as_person(olga, {"ekos_bi_session": "vics", "ekos_bi_owner": mark}),
    )
    assert "ekos_bi_session" not in superset.seen[-1].headers.get("cookie", "")
    assert superset.seen[-1].headers["x-ekos-user"] == "sub-olga@acme.io"
    assert any(
        c.startswith("ekos_bi_session=") and "Max-Age=0" in c
        for c in r.headers.get_list("set-cookie")
    ), "Vic's session is expired in this browser"


def test_a_redirect_to_supersets_address_stays_on_the_console(world, client, superset) -> None:
    superset.location = f"{BI}/bi/superset/welcome/?a=1"
    client.cookies.clear()
    r = client.get("/bi/login/", headers=as_person(world["vic"]), follow_redirects=False)
    assert r.status_code == 302 and r.headers["location"] == "/bi/superset/welcome/?a=1"


def test_no_bi_module_without_its_settings(world, client) -> None:
    client.cookies.clear()
    assert client.get("/bi/superset/welcome/", headers=as_person(world["vic"])).status_code == 404


def test_groups_are_the_role_claims_and_an_owner_is_marked() -> None:
    from app.auth import Principal

    person = Principal(kind="user", id="u", subject="s", claims=["bi-admins"])
    assert bi.groups_of(person) == ["bi-admins"]
    owner = Principal(kind="local", id="local", subject="local", owner=True)
    assert bi.groups_of(owner) == ["ekos:owner"]
    assert bi.superset_user(owner) == "local"
    assert bi.superset_user(Principal(kind="static", id="read", subject="token")) is None


def test_a_path_cannot_leave_bi(world, client, superset) -> None:
    """Sonar S7044: nothing reaches Superset outside /bi/ (dot segments, a doubly encoded one)."""
    assert bi.upstream_path("superset/dashboard/2/") == "/bi/superset/dashboard/2/"
    assert bi.upstream_path("") == "/bi/"
    for bad in ("../api/v1/me", "superset/../../x", "./x", "a%2e%2e", "a\\b", "a\x00"):
        with pytest.raises(Exception) as exc:
            bi.upstream_path(bad)
        assert getattr(exc.value, "status_code", None) == 400, bad
    client.cookies.clear()
    r = client.get("/bi/superset/%252e%252e/api", headers=as_person(world["vic"]))
    assert r.status_code == 400
    assert superset.seen == []


def test_the_menu_learns_whether_bi_is_there_for_the_caller(world, client, superset) -> None:
    client.cookies.clear()
    r = client.get("/api/bi/status", headers=as_person(world["vic"]))
    assert r.json() == {"enabled": True, "base": "/bi/"}
    bot, _ = token(world, client, role="operator")
    assert bot.get("/api/bi/status").json()["enabled"] is False, "a token never opens /bi/"
