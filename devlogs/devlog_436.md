# Devlog 436 — EKOS Studio P7.12: Superset's MCP tools behind the console gateway

**Date:** 2026-12-24
**PRs:** none (pushed to main); the image change is ekos-superset 00b2c96
**Branch:** main

---

## Summary

The console gateway now offers Superset's own MCP tools beside a project's, as `superset_<tool>`. Read tools follow
the read right. Write tools are refused until the project's owner turns them on, and query tools spend a daily
allowance per caller. On the Dolibarr estate a read tool returned chart data through the gateway, and a write tool
was refused until writes were turned on, which is RFC 0319's exit for P7.12. One part of the RFC is not met on
Superset 6.1.0: it checks the person's token but runs every tool as one configured user. The next Superset release
fixes that upstream.

---

## P7.12

### What was built
| Part | Does |
| --- | --- |
| `web/api/app/superset_mcp.py` | the fixed tool lists (15 read, 9 write, 4 query), `action_for`, the Superset identity of a principal, a one-minute HS256 token (`sub`, `iss` `ekos-console`, `aud` `superset-mcp`), a streamable-HTTP client (JSON or event stream, session id when given) |
| `mcp_policy.action_for` | `superset_*` decided there; an unlisted one needs `admin`, which no gateway call has |
| `routes/mcp_gateway.py` | Superset's tools listed after the project's (none when not configured or unreachable), `superset_refusal` with the reason, calls forwarded as the person, query allowance (`McpMeteredUsage`, key `superset:…`) |
| `routes/superset_mcp.py` | `GET/PUT /api/workspaces/<id>/superset-mcp`: state, tool classes, the owner's write switch (admin, audited) |
| `models.Workspace.superset_writes` + migration 6 | the switch, off |
| settings | `superset_mcp_url`, `superset_mcp_secret` (keychain), `superset_mcp_token_user`, `superset_mcp_queries_per_day` |
| `tests/test_superset_mcp.py` | classes, not configured, read as the person (signature and claims checked), write refused until on and only the admin switches, the allowance, tokens without a Superset user, the chat never reaching Superset, event-stream parsing |
| ekos-superset image | `fastmcp==3.4.17`; CI checks that the MCP service imports |

### Implementation details worth remembering
- Superset 6.1.0's MCP service runs with `MCP_TOOL_SEARCH_CONFIG` on by default: `tools/list` shows 4 tools
  (`search_tools`, `call_tool` and two pinned ones). The gateway needs the real list, so set it off.
- Superset 6.1.0 checks the JWT in its HTTP layer, so a wrong secret gets 401. Its tools then resolve the user only
  from `g.user`, which they clear first, and `MCP_DEV_USERNAME`. Upstream `master` reads the JWT context first.
- Superset's service runs stateless (`streamable-http (stateless)`), so no `Mcp-Session-Id` comes back. The client
  sends one only when it gets one.

### Decisions
- No runtime replacement of Superset's user lookup: RFC 0319 §4.2 forbids patches, and one installed at run time
  is a patch. The gap is written down (RFC §9.7, TODO) rather than worked around.
- The tool lists are code, not configuration. A new Superset tool is a reviewed change.

---

## Knowledge Captured

- In the `ekos-superset-studio` worktree, `origin` is upstream `apache/superset`. Push to `fork`. `studio` now
  tracks `fork/studio`. A push to `origin` was refused (403) and reached nothing.
- `superset fab create-user` plus `security_manager.add_permission_role(role, all_datasource_access)` makes a read
  service user for the MCP service. A Gamma user still lists no dashboards without dashboard ownership or roles.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `web/api/app/superset_mcp.py`, `routes/superset_mcp.py` | new |
| `web/api/app/{mcp_policy,settings,console_file,models,main}.py`, `routes/mcp_gateway.py` | gateway and settings |
| `web/api/tests/test_superset_mcp.py` | new |
| `docs/deployment.md`, `docs/REFERENCE.md`, self-documentation | setup and behaviour |
| `ekos/docs/rfcs/0319-studio-superset-integration.md`, `TODO.md`, `CLAUDE.md` | §9.7; the identity gap |
