"""Access policies and requests (RFC 0318 §5-6, console P6.15): the CLI commands the console runs.

* `ekos govern policy add` writes a draft or a new version (`operate`; the CLI lets only an owner of
  the policy's target write it);
* `ekos govern policy approve|withdraw` are human-only (`review`): a second person approves, an
  owner withdraws with the reason;
* `ekos govern request raise` asks for access (`operate`: an API token may raise one);
* `ekos govern request approve|refuse` are human-only (`review`), the target's owner only, never
  the requester.

Every value rides on its flag with `=`, and names and ids go after `--`, so no text becomes an
option. Nothing here is enforced until P6.17 compiles approved policies for the SQL endpoint.
"""

from __future__ import annotations

import re
from typing import Literal

from .semantics_write import _UUID, ReviewError, _clean

PolicyDecision = Literal["approve", "withdraw"]
RequestDecision = Literal["approve", "refuse"]

_POLICY = re.compile(r"^[a-z0-9][a-z0-9._-]{0,79}$")
_TARGET = re.compile(r"^(product|asset|label|domain):[^\x00-\x1f\x7f]{1,400}$")
_GRANTEE = re.compile(r"^(group|role|person):[^\x00-\x1f\x7f]{1,200}$")
_MASK = re.compile(r"^[A-Za-z0-9_.-]{1,120}=(null|hash|partial|none)$")
_DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
_MAX_MASKS = 50


def check_policy(name: str) -> str:
    name = name.strip()
    if not _POLICY.match(name):
        raise ReviewError("a policy's name: lower case letters, digits, `-`, `_` and `.`")
    return name


def _target_flags(on: str | None, to: str | None) -> list[str]:
    out = []
    for flag, value, pattern, words in (
        ("on", on, _TARGET, "product:, asset:, label: or domain: and a name"),
        ("to", to, _GRANTEE, "group:, role: or person: and a name"),
    ):
        value = _clean(flag, value)
        if value is None:
            continue
        if not pattern.match(value):
            raise ReviewError(f"{flag}: {words}")
        out.append(f"--{flag}={value}")
    return out


def _limit_flags(
    masks: list[str] | None, min_group_size: int | None, expires: str | None
) -> list[str]:
    masks = [m.strip() for m in masks or [] if m.strip()]
    if len(masks) > _MAX_MASKS or any(not _MASK.match(m) for m in masks):
        raise ReviewError("masks: <label or column>=<null|hash|partial|none>, at most 50")
    out = [f"--mask={m}" for m in masks]
    if min_group_size is not None:
        if not 2 <= min_group_size <= 1_000_000:
            raise ReviewError("min_group_size: 2 or more")
        out.append(f"--min-group-size={min_group_size}")
    expires = _clean("expires", expires)
    if expires is not None:
        if not _DATE.match(expires):
            raise ReviewError("expires: YYYY-MM-DD")
        out.append(f"--expires={expires}")
    return out


def policy_argv(
    name: str,
    by: str,
    *,
    on: str | None = None,
    to: str | None = None,
    row_filter: str | None = None,
    masks: list[str] | None = None,
    min_group_size: int | None = None,
    expires: str | None = None,
) -> list[str]:
    """`ekos govern policy add --as=<by> [--on=…] [--to=…] [--row-filter=…] [--mask=k=v]…
    [--min-group-size=n] [--expires=YYYY-MM-DD] -- <name>`."""
    name = check_policy(name)
    argv = ["govern", "policy", "add", f"--as={by}", *_target_flags(on, to)]
    row_filter = _clean("row_filter", row_filter)
    if row_filter is not None:
        argv.append(f"--row-filter={row_filter}")
    argv += _limit_flags(masks, min_group_size, expires)
    return [*argv, "--", name]


def policy_decision_argv(
    action: PolicyDecision, name: str, by: str, reason: str | None = None
) -> list[str]:
    """`ekos govern policy approve|withdraw --as=<by> [--reason=…] -- <name>`."""
    if action not in ("approve", "withdraw"):
        raise ReviewError(f"unknown decision {action!r}")
    argv = ["govern", "policy", action, f"--as={by}"]
    reason = _clean("reason", reason)
    if action == "withdraw":
        if reason is None:
            raise ReviewError("a withdrawal needs the reason")
        argv.append(f"--reason={reason}")
    return [*argv, "--", check_policy(name)]


def raise_argv(on: str, purpose: str, days: int, by: str) -> list[str]:
    """`ekos govern request raise --as=<by> --on=<target> --purpose=<why> --days=<n>`."""
    on = on.strip()
    if not _TARGET.match(on) or on.startswith("label:"):
        raise ReviewError("on: product:, asset: or domain: and a name")
    purpose = _clean("purpose", purpose)
    if purpose is None:
        raise ReviewError("a request says its purpose")
    if not 1 <= days <= 365:
        raise ReviewError("days: 1 to 365")
    return [
        "govern",
        "request",
        "raise",
        f"--as={by}",
        f"--on={on}",
        f"--purpose={purpose}",
        f"--days={days}",
    ]


def request_decision_argv(
    action: RequestDecision, request_id: str, by: str, reason: str | None = None
) -> list[str]:
    """`ekos govern request approve|refuse --as=<by> [--reason=…] -- <id>`."""
    if action not in ("approve", "refuse"):
        raise ReviewError(f"unknown decision {action!r}")
    if not _UUID.match(request_id):
        raise ReviewError("a request's id is a UUID")
    argv = ["govern", "request", action, f"--as={by}"]
    reason = _clean("reason", reason)
    if action == "refuse":
        if reason is None:
            raise ReviewError("a refusal needs the reason")
        argv.append(f"--reason={reason}")
    return [*argv, "--", request_id]
