"""OpenLineage in (RFC 0317 §5, P6.16): run events another tool posts become
`ekos import openlineage` on a private temp file (0600 via mkstemp, outside the workspace, deleted
afterwards). The CLI redacts every event and keeps only names and counts; this module only bounds
what reaches it.

The rate limit is per caller (the principal's subject): a fixed number of posts per minute, held in
memory. It protects the ledger from a tool that posts in a loop; it is not an accounting record.
"""

from __future__ import annotations

import asyncio
import contextlib
import json
import tempfile
import time
from collections import deque
from pathlib import Path
from typing import Any

from .semantics_write import CliFailed, _raise_for, _run, _write_fd

MAX_BODY = 1 << 20
MAX_EVENTS = 1000
PER_MINUTE = 60


class Limiter:
    """At most `limit` calls per `window` seconds per key."""

    def __init__(self, limit: int = PER_MINUTE, window: float = 60.0) -> None:
        self.limit = limit
        self.window = window
        self._calls: dict[str, deque[float]] = {}

    def allow(self, key: str, now: float | None = None) -> bool:
        now = time.monotonic() if now is None else now
        calls = self._calls.setdefault(key, deque())
        while calls and now - calls[0] >= self.window:
            calls.popleft()
        if len(calls) >= self.limit:
            return False
        calls.append(now)
        return True


LIMITER = Limiter()


def events_of(payload: Any) -> list[dict[str, Any]]:
    """The events in a posted body: one object or a list of objects, at most `MAX_EVENTS`."""
    events = payload if isinstance(payload, list) else [payload]
    if not events or len(events) > MAX_EVENTS:
        raise ValueError(f"post 1 to {MAX_EVENTS} OpenLineage events")
    if any(not isinstance(e, dict) for e in events):
        raise ValueError("each OpenLineage event is a JSON object")
    return events


def _remove(path: str) -> None:
    """Delete the temp file. Blocking: called off the event loop."""
    with contextlib.suppress(FileNotFoundError):
        Path(path).unlink()


async def ingest(
    ekos_bin: str, workspace_path: str, events: list[dict[str, Any]], *, dry_run: bool = False
) -> dict[str, Any]:
    """`ekos import openlineage --json [--dry-run] -- <tmp>` on the events, one per line."""
    text = "\n".join(json.dumps(e, separators=(",", ":")) for e in events) + "\n"
    fd, tmp = tempfile.mkstemp(prefix="ekos-openlineage-", suffix=".jsonl")
    try:
        await asyncio.to_thread(_write_fd, fd, text)
        argv = ["import", "openlineage", "--json"]
        if dry_run:
            argv.append("--dry-run")
        code, out, err = await _run(ekos_bin, workspace_path, [*argv, "--", tmp])
        _raise_for(code, err)
        try:
            return json.loads(out)
        except json.JSONDecodeError:
            raise CliFailed("the import printed no report") from None
    finally:
        await asyncio.to_thread(_remove, tmp)
