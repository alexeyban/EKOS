"""SonarCloud's S8565 for the changed `pyproject.toml` files: dependencies with no lock file.

A `pyproject.toml` that declares a dependency (`project.dependencies`, an optional group or a
dependency group) needs a lock file beside it — `uv.lock`, `poetry.lock`, `pdm.lock`,
`pylock.toml` or `requirements.txt` — or SonarCloud reports a vulnerability, which fails the
gate's security rating (2026-11-29, `python/pyproject.toml`).

`pylock.py <base>` → JSON findings for changed_lines.py, one per line. The files come from git,
never from the command line. Standard library only, and no `tomllib`: the system Python here is
older than 3.11, so the file is read by table header and key.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from changed_lines import changed, git_diff, repo_root

LOCKS = ("uv.lock", "poetry.lock", "pdm.lock", "pylock.toml", "requirements.txt")


HEADER = re.compile(r"^\s*\[([^\]]+)\]\s*(?:#.*)?$")
KEY = re.compile(r"^\s*([A-Za-z0-9_.\"-]+)\s*=\s*(.*)$")
GROUP_TABLES = ("project.optional-dependencies", "dependency-groups")


def declares_dependencies(text: str) -> bool:
    """A non-empty `project.dependencies`, or any optional or dependency group."""
    table = ""
    for line in text.splitlines():
        header = HEADER.match(line)
        if header:
            table = header.group(1).strip()
            continue
        key = KEY.match(line)
        if not key:
            continue
        name, value = key.group(1), key.group(2).split("#")[0].strip()
        if table in GROUP_TABLES and value != "[]":
            return True
        if table == "project" and name == "dependencies" and value != "[]":
            return True
    return False


def main() -> int:
    root = repo_root()
    for rel in sorted(changed(git_diff(sys.argv[1]))):
        path = (root / rel).resolve()
        if (
            path.name != "pyproject.toml"
            or not path.is_relative_to(root)
            or not path.is_file()
        ):
            continue
        text = path.read_text(encoding="utf-8")
        if declares_dependencies(text) and not any(
            (path.parent / n).is_file() for n in LOCKS
        ):
            finding = {
                "file": rel,
                "line": 1,
                "rule": "S8565",
                "anyline": True,
                "message": "dependencies are declared and no lock file is beside this file",
            }
            print(json.dumps(finding))
    return 0


if __name__ == "__main__":
    sys.exit(main())
