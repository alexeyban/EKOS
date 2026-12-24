# Devlog 438 — EKOS Studio P7.14: Superset at /bi/, signed in once by the console

**Date:** 2026-12-24
**PRs:** none (pushed to main); the Superset side is ekos-superset aa07c8d
**Branch:** main

---

## Summary

The console now serves Superset on its own origin at `/bi/`, and a person signs in once, to the console. The proxy
sets who the person is; Superset trusts that only with a secret the two share; an API token never gets a Superset
session; and signing out of the console ends access to `/bi/`. On the Dolibarr estate one sign-in reached the
dashboard framed in a console page, with no Superset sign-in, which is RFC 0320's exit for P7.14.

---

## P7.14

### What was built
| Part | Does |
| --- | --- |
| `web/api/app/routes/bi.py` | the proxy (all methods, streamed through `httpx`): people only; `X-EKOS-*` stripped and set; no `Authorization`, no console cookie forwarded; only `ekos_bi_*` cookies back; redirects to the internal address rewritten; `ekos_bi_owner` binds Superset's session to its person |
| settings | `bi_url`, `bi_proxy_secret` (keychain) |
| `main.MOUNTS` | `/bi` beside the MCP gateway, outside `/api` |
| `tests/test_bi_proxy.py` | no session → 401; a token → 403; what Superset receives (the proxy's identity, not a forged one; no credentials); Superset can set only its own cookies; a session does not follow into another person's sign-in; redirects stay on the origin; no settings → 404; groups |
| `tests/test_authz_routes.py` | `/bi` routes listed: they take `authenticated` and decide the kind in the handler |
| ekos-superset `remote_user.EkosProxyUser`, `security.EkosSecurityManager` | the secret check; groups → roles; Superset's own login and registration pages left out |

### Implementation details worth remembering
- Superset 6.1 registers `SupersetAuthView` in place of Flask-AppBuilder's login view whatever `AUTH_TYPE` is
  (`register_superset_auth_view = True`). Its page never reads `REMOTE_USER`. The subclass sets that flag, and the
  registration one, to False.
- Superset 6.1's page bootstrap reads `RECAPTCHA_PUBLIC_KEY` whenever `AUTH_USER_REGISTRATION` is on: a `KeyError`
  and a 500 on every page. Set it to `""`.
- Superset answers 404, not 403, for a dashboard its user may not see. The first live run showed "Page not found"
  for a user who had only the registration role.
- `httpx.MockTransport` reads a response before the proxy streams it (`StreamConsumed`). The proxy passes an
  already-read body on as is.

### Decisions
- The shared secret is in (RFC 0320 §7, question 1). A misconfigured network should not be enough to impersonate
  anyone.
- Owners map by a group, `ekos:owner`, not by a special user: the roles stay in Superset's own `AUTH_ROLES_MAPPING`.

---

## Knowledge Captured

- Run the browser check of a proxied app in local mode: a static token is no person, and `/bi/` refuses it by
  design. `app.local_signin.issue(<home>/control)` gives a one-time code for `/api/auth/local?code=`.
- Superset under `SUPERSET_APP_ROOT` requests its logo at `/bi/bi/static/…` (cosmetic, upstream).

---

## Files Changed

| File | Change summary |
| --- | --- |
| `web/api/app/routes/bi.py`, `web/api/tests/test_bi_proxy.py` | new |
| `web/api/app/{settings,console_file,main}.py`, `web/api/tests/test_authz_routes.py` | settings, mount, the route list |
| `docs/deployment.md`, `docs/REFERENCE.md`, self-documentation | setup and behaviour |
| `ekos/docs/rfcs/0320-studio-shell-identity-install.md`, `TODO.md`, `CLAUDE.md` | §9.2; upstream issues; what is left |
