"""Make a project from a directory of sources, compile it and read it — no shell.

    python compile_project.py ~/src/shop shop

Needs the `ekos` command: `pip install "ekos[cli]"`, or any install of it on PATH (or EKOS_BIN).
The project is kept in the EKOS home (`~/.ekos`, or EKOS_HOME); nothing is written into the
sources. Running it again compiles the same project again.
"""

from __future__ import annotations

import sys

import ekos


def main(source: str, name: str) -> int:
    cli = ekos.Cli()
    print(f"ekos {cli.version} at {cli.bin}")

    if name in [entry["project"] for entry in ekos.Project.list(cli=cli)]:
        project = ekos.Project(name, cli=cli)
    else:
        project = ekos.Project.add(name, source=source, detect=True, cli=cli)

    run = project.compile(check=False)
    for stage in run.stages:
        mark = "ok" if stage.ok else f"failed ({stage.returncode})"
        print(f"  {stage.name:<8} {stage.seconds:6.2f} s  {mark}")
    if run.failed is not None:
        print(run.failed.stderr.strip(), file=sys.stderr)
        return 1
    print(f"compiled in {run.seconds} s, {run.model_calls} model calls, {run.warnings} warnings")

    status = project.status()
    print(f"{status['objects']} objects, {status['relationships']} relationships")
    for row in project.coverage()["rows"]:
        print(
            f"  {row['kind']:<12} {row['files_present']} files -> {row['objects_produced']} objects"
        )

    kb = project.open()
    tables = kb.ekl("FIND Object WHERE kind = 'Table'")
    print("tables:", ", ".join(sorted(row["name"] for row in tables)) or "none")
    return 0


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else "example"))
