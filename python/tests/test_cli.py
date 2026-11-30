"""The ``ekos`` command from Python (RFC 0269 phase 2): ``ekos.Cli`` and ``ekos.Project``.

The tests that start the binary need ``EKOS_BIN=<the ekos binary>``
(scripts/python-package-test.sh sets it). Without it they are skipped; the tests of how a
command line is built always run.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

import ekos
import ekos.aio
from ekos import _cli

BIN = os.environ.get("EKOS_BIN")
needs_binary = pytest.mark.skipif(not BIN, reason="EKOS_BIN is not set")

SCHEMA = """\
CREATE TABLE customers (id INT PRIMARY KEY, name TEXT);
CREATE TABLE orders (
  id INT PRIMARY KEY,
  customer_id INT REFERENCES customers(id),
  status TEXT
);
"""


def arg(id_: str, **over: Any) -> dict[str, Any]:
    base: dict[str, Any] = {
        "id": id_,
        "long": id_.replace("_", "-"),
        "index": None,
        "kind": "value",
        "multiple": False,
        "required": False,
        "possible": [],
        "default": [],
        "value_name": None,
        "help": "",
    }
    return {**base, **over}


def command(path: str, *args: dict[str, Any], access: str = "write") -> ekos.Command:
    return ekos.Command.from_json(
        {"path": path.split(), "about": "", "class": access, "metered": False, "args": list(args)}
    )


ADD = command(
    "project add",
    arg("name", long=None, index=1, required=True),
    arg("source", multiple=True, required=True),
    arg("detect", kind="flag"),
    arg("kind", possible=["git", "dir"]),
    arg("from"),
    access="local",
)


def recorded(*commands: ekos.Command, review: bool = False) -> ekos.Cli:
    """A ``Cli`` over a catalogue given here: nothing is started to read one."""
    cli = ekos.Cli(bin=sys.executable, review=review)
    cli._catalogue = {c.path: c for c in commands}
    cli._version = ekos.__version__
    return cli


def tree_digest(root: Path) -> tuple[str, int]:
    digest = hashlib.sha256()
    count = 0
    for path in sorted(p for p in root.rglob("*") if p.is_file()):
        digest.update(str(path.relative_to(root)).encode())
        digest.update(path.read_bytes())
        count += 1
    return digest.hexdigest(), count


# -- building a command line (no binary) ------------------------------------------------------


def test_options_are_long_equals_value_and_positionals_follow_a_separator() -> None:
    argv = _cli.build_argv(ADD, {"name": "shop", "source": ["a", "b"], "detect": True})
    assert argv == ["project", "add", "--source=a", "--source=b", "--detect", "--", "shop"]


def test_a_value_that_looks_like_an_option_stays_a_value() -> None:
    argv = _cli.build_argv(ADD, {"name": "--purge", "source": "--detect"})
    assert argv == ["project", "add", "--source=--detect", "--", "--purge"]


def test_an_unset_flag_and_an_absent_value_add_nothing() -> None:
    argv = _cli.build_argv(ADD, {"name": "shop", "source": "a", "detect": False, "kind": None})
    assert argv == ["project", "add", "--source=a", "--", "shop"]


def test_an_argument_named_like_a_keyword_takes_a_trailing_underscore() -> None:
    argv = _cli.build_argv(ADD, {"name": "shop", "source": Path("a"), "from_": "2026-01-01"})
    assert "--from=2026-01-01" in argv


@pytest.mark.parametrize(
    ("arguments", "message"),
    [
        ({"source": "a"}, "needs name"),
        ({"name": "shop", "source": "a", "nope": 1}, "nope: not an argument"),
        ({"name": ["a", "b"], "source": "a"}, "name takes one value"),
        ({"name": "shop", "source": "a", "detect": "yes"}, "detect is a flag"),
        ({"name": "shop", "source": "a", "kind": "svn"}, "kind is one of git, dir"),
        ({"name": "shop", "source": True}, "a value is text"),
        ({"name": "sh\x00op", "source": "a"}, "NUL"),
    ],
)
def test_a_wrong_argument_is_refused_before_anything_runs(
    arguments: dict[str, Any], message: str
) -> None:
    with pytest.raises(ekos.CommandError, match=message) as refused:
        _cli.build_argv(ADD, arguments)
    assert refused.value.returncode is None
    assert refused.value.argv == []


def test_a_path_argument_is_made_absolute_and_a_plain_value_is_left_alone() -> None:
    export = command("export", arg("out", kind="path"), arg("to", kind="path"), arg("note"))
    argv = _cli.build_argv(export, {"out": "~/model.yaml", "to": "here.yaml", "note": "~/kept"})
    assert argv == [
        "export",
        # `abspath` as the package applies it: on Windows it also turns `/` into `\\`.
        f"--out={os.path.abspath(os.path.expanduser('~/model.yaml'))}",
        f"--to={os.path.abspath('here.yaml')}",
        "--note=~/kept",
    ]


def test_an_unknown_command_names_its_neighbours() -> None:
    cli = recorded(ADD)
    with pytest.raises(ekos.CommandError, match=r"not a command \(project add\)"):
        cli.command("project", "ad")
    assert cli.command("project add") is ADD


def test_a_review_command_is_refused_unless_asked_for() -> None:
    approve = command("signoff approve", arg("subject", long=None, index=1), access="review")
    with pytest.raises(ekos.NotSupported, match="review=True"):
        recorded(approve).argv("signoff", "approve", subject="scope")
    argv = recorded(approve, review=True).argv("signoff", "approve", subject="scope")
    assert argv[1:] == ["signoff", "approve", "--", "scope"]


def test_home_and_tenant_come_before_the_command(tmp_path: Path) -> None:
    cli = ekos.Cli(bin=sys.executable, home=tmp_path, tenant="acme")
    cli._catalogue = {ADD.path: ADD}
    argv = cli.argv("project", "add", name="shop", source="a")
    assert argv[:4] == [cli.bin, f"--home={tmp_path}", "--tenant=acme", "project"]


def test_the_binary_is_looked_for_in_order(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    monkeypatch.setenv("EKOS_BIN", sys.executable)
    assert _cli.find_binary() == sys.executable
    assert _cli.find_binary(sys.executable) == sys.executable
    with pytest.raises(ekos.BinaryNotFound, match="bin= names"):
        _cli.find_binary(tmp_path / "missing")
    monkeypatch.setenv("EKOS_BIN", str(tmp_path / "missing"))
    with pytest.raises(ekos.BinaryNotFound, match="EKOS_BIN names"):
        _cli.find_binary()


def test_no_binary_anywhere_says_how_to_install_one(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    monkeypatch.delenv("EKOS_BIN", raising=False)
    monkeypatch.setenv("PATH", str(tmp_path))
    monkeypatch.setattr("sysconfig.get_path", lambda _name: str(tmp_path))
    monkeypatch.setattr("sys.executable", str(tmp_path / "python"))
    with pytest.raises(ekos.BinaryNotFound, match="pip install ekos-bin"):
        _cli.find_binary()


def test_a_failure_message_is_the_error_and_not_the_stack_trace_after_it() -> None:
    trace = "\n".join(f"  {n}: core::ops::function::FnOnce::call_once" for n in range(400))
    stderr = f'warning: one\nError: no project "shop"\n\nStack backtrace:\n{trace}\n'
    assert _cli.failure_text(stderr) == 'warning: one\nError: no project "shop"'
    assert _cli.failure_text("", "printed on stdout\n") == "printed on stdout"
    assert len(_cli.failure_text("x" * 5000)) == _cli.STDERR_TAIL


def test_a_project_is_a_name_or_a_path() -> None:
    with pytest.raises(ekos.QueryError, match="one of the two"):
        ekos.Project(cli=recorded(ADD))
    with pytest.raises(ekos.QueryError, match="one of the two"):
        ekos.Project("shop", path=".", cli=recorded(ADD))
    with pytest.raises(ekos.QueryError, match="not both"):
        ekos.Project("shop", cli=recorded(ADD), review=True)
    workspace = ekos.Project(path=".", cli=recorded(ADD))
    assert repr(workspace).startswith("Project(path=")
    assert repr(ekos.Project("shop", cli=recorded(ADD))) == "Project('shop')"
    with pytest.raises(ekos.NotSupported, match="directory workspace"):
        workspace.show()


def test_a_stage_reads_its_counts_from_the_run_log() -> None:
    stage = ekos.Stage(
        name="recover",
        returncode=0,
        seconds=0.1,
        stdout="",
        stderr="",
        events=[
            {"stage": "llm", "msg": "calls", "count": 3},
            {"stage": "run", "msg": "finished", "ok": True, "warnings": 2},
        ],
    )
    run = ekos.CompileRun(stages=[stage, stage])
    assert (stage.warnings, stage.model_calls) == (2, 3)
    assert (run.ok, run.failed, run.warnings, run.model_calls) == (True, None, 4, 6)
    assert not ekos.CompileRun(stages=[]).ok
    assert run.to_dict()["stages"][0]["name"] == "recover"


# -- with the binary --------------------------------------------------------------------------


@pytest.fixture(scope="module")
def cli(tmp_path_factory: pytest.TempPathFactory) -> ekos.Cli:
    return ekos.Cli(home=tmp_path_factory.mktemp("home"))


@pytest.fixture(scope="module")
def sources(tmp_path_factory: pytest.TempPathFactory) -> Path:
    root = tmp_path_factory.mktemp("sources")
    (root / "schema.sql").write_text(SCHEMA, encoding="utf-8")
    return root


@pytest.fixture(scope="module")
def shop(cli: ekos.Cli, sources: Path) -> ekos.Project:
    project = ekos.Project.add("shop", source=sources, detect=True, cli=cli)
    project.compile()
    return project


def placeholder(spec: ekos.Argument) -> Any:
    if spec.kind == "flag":
        return True
    if spec.possible:
        return spec.possible[0]
    return spec.default[0] if spec.default else "1"


@needs_binary
def test_the_binary_and_the_package_are_one_version(cli: ekos.Cli) -> None:
    assert cli.version == ekos.__version__
    assert len(cli.commands()) > 100
    assert cli.command("project", "add").access == "local"


@needs_binary
def test_every_command_line_this_package_builds_is_one_the_binary_parses(cli: ekos.Cli) -> None:
    """Each command with every one of its options, read by the binary's own parser.

    `--help` after the options stops the command from running; an option the parser does not
    know fails before it gets there. "invalid value" is the parser knowing the option and
    disliking the made-up value, which is not what this checks.
    """
    deciding = ekos.Cli(bin=cli.bin, home=cli.home, review=True)
    refused = []
    for command in deciding.commands():
        arguments = {spec.id: placeholder(spec) for spec in command.arguments}
        argv = deciding.argv(*command.path, arguments=arguments)
        cut = argv.index("--") if "--" in argv else len(argv)
        done = subprocess.run(
            [*argv[:cut], "--help", *argv[cut:]], capture_output=True, text=True, check=False
        )
        if done.returncode != 0 and "invalid value" not in done.stderr:
            refused.append((command.name, done.stderr.strip().splitlines()[:2]))
    assert refused == []


@needs_binary
def test_a_project_is_added_compiled_and_read_with_no_shell(
    cli: ekos.Cli, shop: ekos.Project, sources: Path
) -> None:
    before = tree_digest(sources)
    run = shop.compile()
    assert run.ok and [stage.name for stage in run.stages] == list(ekos._project.STAGES)
    assert run.model_calls == 0
    assert all(stage.events for stage in run.stages)

    kb = shop.open()
    names = {hit.name for hit in kb.search("orders")}
    assert "orders" in names
    assert kb.status().objects == shop.status()["objects"]
    assert tree_digest(sources) == before, "a home project never writes into its sources"


@needs_binary
def test_what_the_project_says_about_itself(cli: ekos.Cli, shop: ekos.Project) -> None:
    listed = ekos.Project.list(cli=cli)
    assert [entry["project"] for entry in listed] == ["shop"]
    assert shop.show()["state_dir"].endswith(os.path.join("shop", "state"))
    assert shop.doctor()["checks"]
    assert shop.coverage()["total_objects"] >= 2
    assert shop.freshness()["status"] == "fresh"
    assert shop.build(check=False).ok


@needs_binary
def test_sources_are_added_and_removed(cli: ekos.Cli, tmp_path: Path) -> None:
    first = tmp_path / "first"
    second = tmp_path / "second"
    for directory in (first, second):
        directory.mkdir()
        (directory / "schema.sql").write_text(SCHEMA, encoding="utf-8")
    project = ekos.Project.add("two", source={"first": first}, cli=cli)
    project.add_source("second", second, kind="dir")
    assert sorted(source["name"] for source in project.sources()) == ["first", "second"]
    project.remove_source("second")
    assert [source["name"] for source in project.sources()] == ["first"]
    project.remove(purge=True)
    assert "two" not in [entry["project"] for entry in ekos.Project.list(cli=cli)]


@needs_binary
def test_any_other_command_runs_against_the_project(
    shop: ekos.Project, sources: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    out = tmp_path / "model.ossie.yaml"
    shop.run("export", "ossie", status="all", out=out)
    assert "customers" in out.read_text(encoding="utf-8")
    monkeypatch.chdir(tmp_path)
    before = tree_digest(sources)
    shop.run("export", "ossie", status="all", out="relative.ossie.yaml")
    assert (tmp_path / "relative.ossie.yaml").is_file(), "a relative path is the caller's"
    assert tree_digest(sources) == before
    rows = shop.run("ekl", query="FIND Object WHERE kind = 'Table'", json=True)
    assert rows.ok and "orders" in rows.stdout


@needs_binary
def test_a_directory_workspace_compiles_in_place(tmp_path: Path) -> None:
    (tmp_path / "schema.sql").write_text(SCHEMA, encoding="utf-8")
    project = ekos.Project.init(tmp_path, detect=True)
    assert (tmp_path / "ekos.toml").is_file()
    assert project.compile().ok
    assert {hit.name for hit in project.open().search("customers")} >= {"customers"}
    assert project.sources() == [] or isinstance(project.sources(), list)


@needs_binary
def test_a_failing_stage_stops_the_run_and_says_why(cli: ekos.Cli) -> None:
    missing = ekos.Project("nowhere", cli=cli)
    run = missing.compile(check=False)
    assert not run.ok and len(run.stages) == 1
    assert run.failed is not None and run.failed.name == "build"
    with pytest.raises(ekos.CommandError, match="project add nowhere") as failed:
        missing.compile()
    assert failed.value.returncode == 1 and failed.value.argv[-1] == "build"
    assert cli.run("project", "show", name="nowhere", check=False).returncode != 0


@needs_binary
def test_a_command_that_runs_too_long_is_stopped(cli: ekos.Cli, shop: ekos.Project) -> None:
    with pytest.raises(ekos.CommandError, match="was stopped after"):
        shop.run("mcp", "serve", tcp="127.0.0.1:0", timeout=1)


@needs_binary
def test_a_server_is_started_and_answers(shop: ekos.Project) -> None:
    server = shop.start("mcp", "serve", stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    try:
        assert server.stdin is not None and server.stdout is not None
        request = {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}
        server.stdin.write(json.dumps(request) + "\n")
        server.stdin.flush()
        tools = json.loads(server.stdout.readline())["result"]["tools"]
        assert "ekos_search" in {tool["name"] for tool in tools}
    finally:
        server.kill()
        server.wait()


@needs_binary
def test_a_human_decision_needs_review_true(cli: ekos.Cli, shop: ekos.Project) -> None:
    with pytest.raises(ekos.NotSupported, match="person"):
        shop.run("signoff", "approve", subject="scope")
    assert shop.run("review", "list", json=True, check=False).returncode in (0, 1)


@needs_binary
def test_the_same_from_asyncio(cli: ekos.Cli, sources: Path) -> None:
    async def scenario() -> None:
        runner = ekos.aio.AsyncCli(cli)
        assert len(await runner.commands()) > 100
        project = await ekos.aio.AsyncProject.add("aio", source=sources, cli=cli)
        assert (await project.stage("build")).ok
        with pytest.raises(ekos.CommandError, match="not a stage"):
            await project.stage("deploy")
        assert (await project.compile()).ok
        assert (await project.status())["objects"] >= 2
        assert (await project.doctor())["checks"]
        kb = await project.open()
        assert await kb.search("orders")
        listed = await runner.run("project", "list", json=True)
        assert "aio" in [entry["project"] for entry in listed.data]
        assert (await project.run("status", json=True)).data["objects"] >= 2

    asyncio.run(scenario())
    workspace = sources.parent / "aio-init"
    workspace.mkdir()
    made = asyncio.run(ekos.aio.AsyncProject.init(workspace))
    assert (Path(made.sync.path or "") / "ekos.toml").is_file()
