"""Editing and deciding glossary terms (RFC 0316 §2, console P6.12).

`ekos govern term add` writes a draft, or a new version of a term; `approve` and `deprecate` are
human-only (`review_guard::HUMAN_ONLY`) and the CLI lets only the term's owner or an owner of its
domain make them. The console runs exactly those commands as argv lists, with who acts on `--as`
by the identity rule every console decision uses (`semantics_write.reviewer_for`). Every value
rides on its flag with `=`, and the term's name goes after `--`, so no text becomes an option.
"""

from __future__ import annotations

import re
from typing import Literal

from .semantics_write import _UUID, ReviewError, _clean

Decision = Literal["approve", "deprecate"]

# `<domain>/<name>`: the domain up to the first `/`, no control characters anywhere.
_KEY = re.compile(r"^[^\x00-\x1f\x7f/]{1,120}/[^\x00-\x1f\x7f]{1,200}$")
# An asset's qualified name (RFC 0315 §3.1) or a person's identity.
_NAME = re.compile(r"^[^\x00-\x1f\x7f]{1,400}$")
_MAX_LIST = 50


def check_key(key: str) -> str:
    key = key.strip()
    if not _KEY.match(key) or not key.split("/", 1)[1].strip():
        raise ReviewError("a term is named <domain>/<name>")
    return key


def _names(field: str, values: list[str]) -> list[str]:
    out = [v.strip() for v in values if v.strip()]
    if len(out) > _MAX_LIST:
        raise ReviewError(f"at most {_MAX_LIST} {field}")
    bad = [v for v in out if not _NAME.match(v)]
    if bad:
        raise ReviewError(f"{field}: no control characters")
    return out


def add_argv(
    key: str,
    by: str,
    *,
    definition: str | None = None,
    synonyms: list[str] | None = None,
    parent: str | None = None,
    owner: str | None = None,
    links: list[str] | None = None,
    from_concept: str | None = None,
) -> list[str]:
    """`ekos govern term add --as=<by> [--definition=…] [--synonym=…]… [--parent=…] [--owner=…]
    [--link=…]… [--from-concept=<uuid>] -- <domain>/<name>`."""
    key = check_key(key)
    definition = _clean("definition", definition)
    argv = ["govern", "term", "add", f"--as={by}"]
    if definition is not None:
        argv.append(f"--definition={definition}")
    argv += [f"--synonym={s}" for s in _names("synonyms", synonyms or [])]
    for flag, value in (("--parent", parent), ("--owner", owner)):
        value = _clean(flag[2:], value)
        if value is not None:
            if not _NAME.match(value):
                raise ReviewError(f"{flag[2:]}: no control characters")
            argv.append(f"{flag}={value}")
    argv += [f"--link={a}" for a in _names("links", links or [])]
    if from_concept:
        if not _UUID.match(from_concept):
            raise ReviewError("from_concept is a business meaning's id (a UUID)")
        argv.append(f"--from-concept={from_concept}")
    if len(argv) == 4:
        raise ReviewError(
            "nothing to change: give a definition, synonyms, a parent, an owner or links"
        )
    return [*argv, "--", key]


def decide_argv(action: Decision, key: str, by: str) -> list[str]:
    """`ekos govern term approve|deprecate --as=<by> -- <domain>/<name>`."""
    if action not in ("approve", "deprecate"):
        raise ReviewError(f"unknown decision {action!r}")
    return ["govern", "term", action, f"--as={by}", "--", check_key(key)]
