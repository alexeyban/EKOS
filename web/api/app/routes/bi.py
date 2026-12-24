"""EKOS RFC 0320 §4.2, §4.3 (P7.14): Superset under the console's origin at `/bi/`, signed in once.

The console reverse-proxies Superset, which runs with `SUPERSET_APP_ROOT = "/bi"` at an address only
the console reaches (`bi_url`). For each request of a signed-in person the proxy:

* strips every `X-EKOS-*` header the client sent, then sets `X-EKOS-User` (the console subject),
  `X-EKOS-Groups` (their role-claim values) and `X-EKOS-Proxy` (`bi_proxy_secret`, which Superset's
  `ekos_superset.remote_user.EkosProxyUser` checks before it trusts the other two);
* forwards no `Authorization` header and no console cookie: only Superset's own `ekos_bi_*`
  cookies;
* passes on only `ekos_bi_*` cookies Superset sets, so it can never overwrite the console's
  `session`;
* binds Superset's session to the person (`ekos_bi_owner`, an HMAC of the subject): when someone
  else signs in to the console in the same browser, the previous Superset session is not forwarded
  and is expired, so Superset signs the new person in.

An API token never gets a Superset session: agents reach Superset through the MCP gateway (RFC 0319
§4.6). Signing out of the console ends access to `/bi/`, since every request comes through here.
"""

from __future__ import annotations

import hashlib
import hmac
import posixpath
import re
from collections.abc import AsyncIterator
from http.cookies import SimpleCookie
from urllib.parse import quote, urlsplit

import httpx
from fastapi import APIRouter, Depends, HTTPException, Request
from fastapi.responses import Response, StreamingResponse
from starlette.background import BackgroundTask

from .. import authz
from ..auth import Principal
from ..settings import Settings, get_settings

router = APIRouter(tags=["bi"])

PREFIX = "/bi"
COOKIE_PREFIX = "ekos_bi_"
SESSION_COOKIE = "ekos_bi_session"
OWNER_COOKIE = "ekos_bi_owner"
METHODS = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]
# RFC 9110 §7.6.1 hop-by-hop headers, and what the proxy sets itself.
_HOP = {
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
}
_REQUEST_DROP = _HOP | {"host", "authorization", "cookie", "content-length", "forwarded"}


def _client() -> httpx.AsyncClient:
    """The client to Superset (tests replace it with a mock transport)."""
    return httpx.AsyncClient(timeout=httpx.Timeout(120.0, connect=10.0), follow_redirects=False)


# One path segment as a browser sends it, already decoded: no `%` is left (a `%2e%2e` that was
# encoded twice must not become `..` at Superset), no backslash, no control character.
_SEGMENT = re.compile(r"^[A-Za-z0-9._~!$&'()*+,;=:@-]*$")


def upstream_path(path: str) -> str:
    """`/bi/<path>`, quoted, when every segment is a plain one: never `.` or `..`, so a request can
    reach nothing of Superset's outside `/bi/`. A 400 otherwise."""
    segments = path.split("/")
    if any(seg in (".", "..") or not _SEGMENT.match(seg) for seg in segments):
        raise HTTPException(status_code=400, detail="not a path under /bi/")
    joined = f"{PREFIX}/{path}"
    if posixpath.normpath(joined) != joined.rstrip("/") and joined != f"{PREFIX}/":
        raise HTTPException(status_code=400, detail="not a path under /bi/")
    return quote(joined, safe="/:@!$&'()*+,;=~-._")


def superset_user(principal: Principal) -> str | None:
    """Whom Superset signs in: a person's console subject; for an API or static token, nobody."""
    if principal.kind not in ("user", "local"):
        return None
    return principal.subject or principal.email or None


OWNER_GROUP = "ekos:owner"


def groups_of(principal: Principal) -> list[str]:
    """What Superset maps to roles (`AUTH_ROLES_MAPPING`): the person's role-claim values, and
    `ekos:owner` for a platform owner (local mode's one person is one)."""
    return [*principal.claims, *([OWNER_GROUP] if principal.owner else [])]


def owner_mark(subject: str, secret: str) -> str:
    return hmac.new(secret.encode(), f"ekos-bi:{subject}".encode(), hashlib.sha256).hexdigest()[:32]


def request_headers(request: Request, user: str, groups: list[str], secret: str) -> dict[str, str]:
    """What Superset receives: the client's headers less the hop-by-hop ones, its credentials and
    any `X-EKOS-*` it sent, plus the proxy's identity."""
    out = {
        k: v
        for k, v in request.headers.items()
        if k.lower() not in _REQUEST_DROP and not k.lower().startswith("x-ekos-")
    }
    out["X-EKOS-User"] = user
    out["X-EKOS-Groups"] = ",".join(g for g in groups if "," not in g)
    out["X-EKOS-Proxy"] = secret
    out["X-Forwarded-Host"] = request.headers.get("host", "")
    out["X-Forwarded-Proto"] = request.url.scheme
    if request.client is not None:
        out["X-Forwarded-For"] = request.client.host
    return out


def forwarded_cookies(request: Request, mark: str) -> str:
    """Superset's own cookies, and only while they belong to this person."""
    if request.cookies.get(OWNER_COOKIE) != mark:
        return ""
    return "; ".join(
        f"{k}={v}"
        for k, v in request.cookies.items()
        if k.startswith(COOKIE_PREFIX) and k != OWNER_COOKIE
    )


def _cookie_name(set_cookie: str) -> str:
    jar: SimpleCookie = SimpleCookie()
    try:
        jar.load(set_cookie)
    except Exception:  # an unreadable cookie is not passed on
        return ""
    return next(iter(jar.keys()), "")


def response_headers(upstream: httpx.Response, base: str) -> list[tuple[str, str]]:
    """Superset's response headers less hop-by-hop ones and any cookie that is not its own; a
    redirect to its internal address becomes a path on the console's origin."""
    out: list[tuple[str, str]] = []
    for k, v in upstream.headers.multi_items():
        name = k.lower()
        if name in _HOP:
            continue
        if name == "set-cookie" and not _cookie_name(v).startswith(COOKIE_PREFIX):
            continue
        out.append((k, _on_origin(v, base) if name == "location" else v))
    return out


def _on_origin(location: str, base: str) -> str:
    """A redirect to Superset's internal address, as a path on the console's origin."""
    loc, origin = urlsplit(location), urlsplit(base)
    if loc.scheme and (loc.scheme, loc.netloc) == (origin.scheme, origin.netloc):
        return loc.path + (f"?{loc.query}" if loc.query else "")
    return location


@router.get("/api/bi/status")
async def bi_status(
    principal: Principal = Depends(authz.authenticated),
    settings: Settings = Depends(get_settings),
) -> dict:
    """RFC 0320 §4.2 (P7.16): whether there is a BI module this caller may open (the menu)."""
    enabled = bool(settings.bi_url and settings.bi_proxy_secret)
    return {"enabled": enabled and superset_user(principal) is not None, "base": f"{PREFIX}/"}


@router.api_route(PREFIX, methods=METHODS, include_in_schema=False)
@router.api_route(PREFIX + "/{path:path}", methods=METHODS, include_in_schema=False)
async def bi(
    request: Request,
    path: str = "",
    principal: Principal = Depends(authz.authenticated),
    settings: Settings = Depends(get_settings),
) -> Response:
    if not settings.bi_url or not settings.bi_proxy_secret:
        raise HTTPException(status_code=404, detail="no BI module in this install")
    user = superset_user(principal)
    if user is None:
        raise HTTPException(
            status_code=403,
            detail="Superset is for people signed in to the console; agents use the MCP gateway",
        )
    base = settings.bi_url.rstrip("/")
    target = base + upstream_path(path)
    if request.url.query:
        target += f"?{request.url.query}"
    mark = owner_mark(user, settings.session_secret)
    headers = request_headers(request, user, groups_of(principal), settings.bi_proxy_secret)
    cookies = forwarded_cookies(request, mark)
    if cookies:
        headers["Cookie"] = cookies

    client = _client()
    body: AsyncIterator[bytes] | None = (
        request.stream() if request.method not in ("GET", "HEAD") else None
    )
    try:
        upstream = await client.send(
            client.build_request(request.method, target, headers=headers, content=body),
            stream=True,
        )
    except httpx.HTTPError as exc:
        await client.aclose()
        raise HTTPException(status_code=502, detail=f"Superset is not reachable: {exc}") from exc

    async def close() -> None:
        await upstream.aclose()
        await client.aclose()

    async def relay() -> AsyncIterator[bytes]:
        if upstream.is_stream_consumed:  # already read (a test transport): pass it on as is
            yield upstream.content
            return
        async for chunk in upstream.aiter_raw():
            yield chunk

    resp = StreamingResponse(
        relay(), status_code=upstream.status_code, background=BackgroundTask(close)
    )
    for k, v in response_headers(upstream, base):
        resp.headers.append(k, v)
    if request.cookies.get(OWNER_COOKIE) != mark:
        # A new person in this browser (or the first visit): bind Superset's session to them, and
        # end the previous person's unless Superset has just set a new one.
        secure = request.url.scheme == "https"
        # Secure over HTTPS; local mode serves the console on a plain-HTTP loopback address, where a
        # Secure cookie would never be sent back.
        resp.set_cookie(  # NOSONAR(python:S2092)
            OWNER_COOKIE, mark, path=PREFIX, httponly=True, samesite="lax", secure=secure
        )
        set_now = upstream.headers.get_list("set-cookie")
        if not any(_cookie_name(v) == SESSION_COOKIE for v in set_now):
            resp.delete_cookie(SESSION_COOKIE, path=PREFIX)
    return resp
