"""The catalog's writes (RFC 0318 §4 and §7, console P6.14): data products, label decisions and
domain owners, each the CLI command an estate-health action names.

* `ekos govern product add` writes a product's draft or a new version (`operate`);
* `ekos govern product publish` is human-only and the CLI lets only the product's owner do it;
* `ekos govern label confirm|downgrade` are human-only (a downgrade needs its reason);
* `ekos govern domain add` creates a domain or adds owners and rules to one (`admin`).

Every value rides on its flag with `=`, and the names go after `--`, so no text becomes an option.
Who acts goes on `--as` by the identity rule every console decision uses
(`semantics_write.reviewer_for`).
"""

from __future__ import annotations

import re
from typing import Literal

from .glossary_write import check_key
from .semantics_write import ReviewError, _clean

LabelDecision = Literal["confirm", "downgrade"]

# A product's or a domain's name: what the CLI accepts as a name, without control characters or `/`.
_PLAIN = re.compile(r"^[^\x00-\x1f\x7f/]{1,120}$")
# A column node `<table's qualified name>.<column>`, a label, an identity, a membership rule.
_TEXT = re.compile(r"^[^\x00-\x1f\x7f]{1,400}$")
_LABEL = re.compile(r"^[a-z][a-z0-9_-]{0,40}$")
_RULE = re.compile(r"^(name|qualified|system|layer):[^\x00-\x1f\x7f]{1,400}$")
_MAX_LIST = 50


def _plain(field: str, value: str) -> str:
    value = value.strip()
    if not _PLAIN.match(value):
        raise ReviewError(f"{field}: up to 120 characters, no control characters or `/`")
    return value


def _text(field: str, value: str | None) -> str | None:
    value = _clean(field, value)
    if value is not None and not _TEXT.match(value):
        raise ReviewError(f"{field}: no control characters")
    return value


def _list(
    field: str,
    values: list[str],
    pattern: re.Pattern[str] = _TEXT,
    shape: str = "no control characters",
) -> list[str]:
    out = [v.strip() for v in values if v.strip()]
    if len(out) > _MAX_LIST:
        raise ReviewError(f"at most {_MAX_LIST} {field}")
    if any(not pattern.match(v) for v in out):
        raise ReviewError(f"{field}: {shape}")
    return out


def product_add_argv(
    name: str,
    by: str,
    *,
    purpose: str | None = None,
    owner: str | None = None,
    domain: str | None = None,
    access: str | None = None,
    terms: list[str] | None = None,
) -> list[str]:
    """`ekos govern product add --as=<by> [--purpose=…] [--owner=…] [--domain=…] [--access=…]
    [--term=<domain>/<name>]… -- <name>`."""
    name = _plain("name", name)
    argv = ["govern", "product", "add", f"--as={by}"]
    for flag, value in (
        ("purpose", _clean("purpose", purpose)),
        ("owner", _text("owner", owner)),
        ("domain", _text("domain", domain)),
        ("access", _clean("access", access)),
    ):
        if value is not None:
            argv.append(f"--{flag}={value}")
    argv += [f"--term={check_key(t)}" for t in _list("terms", terms or [])]
    return [*argv, "--", name]


def product_publish_argv(name: str, by: str) -> list[str]:
    """`ekos govern product publish --as=<by> -- <name>`."""
    return ["govern", "product", "publish", f"--as={by}", "--", _plain("name", name)]


def label_argv(
    action: LabelDecision, column: str, label: str, by: str, reason: str | None
) -> list[str]:
    """`ekos govern label confirm|downgrade --as=<by> [--reason=…] -- <column> <label>`."""
    if action not in ("confirm", "downgrade"):
        raise ReviewError(f"unknown decision {action!r}")
    column = column.strip()
    if not _TEXT.match(column) or "." not in column:
        raise ReviewError("column: <table's qualified name>.<column>")
    label = label.strip()
    if not _LABEL.match(label):
        raise ReviewError("label: a label of the taxonomy (`ekos govern label taxonomy`)")
    reason = _clean("reason", reason)
    if action == "downgrade" and reason is None:
        raise ReviewError(
            "a downgrade needs the reason: what removes the reason for the label here"
        )
    argv = ["govern", "label", action, f"--as={by}"]
    if reason is not None:
        argv.append(f"--reason={reason}")
    return [*argv, "--", column, label]


def domain_add_argv(
    name: str, by: str, *, owners: list[str] | None = None, rules: list[str] | None = None
) -> list[str]:
    """`ekos govern domain add --as=<by> [--owner=…]… [--rule=<field>:<value>]… -- <name>`."""
    name = _plain("name", name)
    owners = _list("owners", owners or [])
    rules = _list("rules", rules or [], _RULE, "name:, qualified:, system: or layer: and a value")
    if not owners and not rules:
        raise ReviewError("nothing to change: name an owner or a membership rule")
    argv = ["govern", "domain", "add", f"--as={by}"]
    argv += [f"--owner={o}" for o in owners]
    argv += [f"--rule={r}" for r in rules]
    return [*argv, "--", name]
