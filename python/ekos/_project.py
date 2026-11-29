"""``ekos.Project``: make a project, compile it, read it — the ``ekos`` command's usual path.

A project is either a project in the EKOS home (``ekos --project <name>``: its config and
compiled data live in the home and nothing is written into the sources) or a directory
workspace (``ekos init`` in a directory, state in its ``.ekos/``). Every method here runs the
``ekos`` binary through :class:`ekos.Cli`; :meth:`Project.run` reaches any other command.
"""

from __future__ import annotations

import json
import os
import subprocess
import tempfile
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any

from . import _embedded, _native
from ._cli import Cli, CommandError, PathLike, Result, failure_text
from ._types import JsonDict, _Record

# `ekos build && ekos recover && ekos resolve && ekos compile && ekos commit`, in this order.
STAGES = ("build", "recover", "resolve", "compile", "commit")


@dataclass(frozen=True)
class Stage(_Record):
    """One pipeline stage as it ran. ``events`` is its run log (RFC 0220), one dict per line."""

    name: str
    returncode: int
    seconds: float
    stdout: str
    stderr: str
    events: list[JsonDict] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        """Whether the stage exited with 0."""
        return self.returncode == 0

    def _last(self, stage: str, msg: str) -> JsonDict:
        for event in reversed(self.events):
            if event.get("stage") == stage and event.get("msg") == msg:
                return event
        return {}

    @property
    def warnings(self) -> int:
        """How many warnings the stage reported."""
        return int(self._last("run", "finished").get("warnings", 0))

    @property
    def model_calls(self) -> int:
        """How many times the stage called a model (0 for a deterministic compile)."""
        return int(self._last("llm", "calls").get("count", 0))


@dataclass(frozen=True)
class CompileRun(_Record):
    """A run of the pipeline: the stages that ran, in order. It stops at the first failure."""

    stages: list[Stage]

    @property
    def ok(self) -> bool:
        """Whether every stage ran and succeeded."""
        return len(self.stages) > 0 and all(stage.ok for stage in self.stages)

    @property
    def failed(self) -> Stage | None:
        """The stage that failed, or ``None``."""
        return next((stage for stage in self.stages if not stage.ok), None)

    @property
    def seconds(self) -> float:
        """The time the stages took, added up."""
        return round(sum(stage.seconds for stage in self.stages), 3)

    @property
    def warnings(self) -> int:
        """The warnings of every stage, added up."""
        return sum(stage.warnings for stage in self.stages)

    @property
    def model_calls(self) -> int:
        """The model calls of every stage, added up."""
        return sum(stage.model_calls for stage in self.stages)


def _events(log: str) -> list[JsonDict]:
    events: list[JsonDict] = []
    try:
        with open(log, encoding="utf-8") as lines:
            for line in lines:
                try:
                    event = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if isinstance(event, dict):
                    events.append(event)
    except OSError:
        pass
    return events


class Project:
    """One EKOS project.

        shop = ekos.Project.add("shop", source="~/src/shop", detect=True)   # in the EKOS home
        shop = ekos.Project.init("~/work/shop", detect=True)                # a directory
        shop = ekos.Project("shop")                 # one that exists
        shop = ekos.Project(path="~/work/shop")

        shop.compile()                              # build, recover, resolve, compile, commit
        kb = shop.open()                            # read what was compiled

    ``cli`` is the :class:`ekos.Cli` to run through; without one, ``bin``, ``home``, ``tenant``,
    ``env`` and ``review`` make it.
    """

    def __init__(
        self,
        name: str | None = None,
        *,
        path: PathLike | None = None,
        cli: Cli | None = None,
        **cli_options: Any,
    ) -> None:
        if (name is None) == (path is None):
            raise _native.QueryError("give a project name or path=, one of the two")
        if cli is not None and cli_options:
            raise _native.QueryError("give cli= or the options that make one, not both")
        self.cli = cli if cli is not None else Cli(**cli_options)
        self.name = name
        self.path = None if path is None else os.path.abspath(os.path.expanduser(os.fspath(path)))

    def __repr__(self) -> str:
        return f"Project({self.name!r})" if self.name else f"Project(path={self.path!r})"

    # -- making, listing, removing -----------------------------------------------------------

    @classmethod
    def add(
        cls,
        name: str,
        *,
        source: PathLike | Sequence[PathLike] | Mapping[str, PathLike],
        detect: bool = False,
        cli: Cli | None = None,
        **cli_options: Any,
    ) -> Project:
        """Create a project in the EKOS home (``ekos project add``).

        ``source`` is the directory holding the sources — or, for a project of several inputs,
        a mapping of source name to directory. Nothing is written into a source.
        """
        project = cls(name, cli=cli, **cli_options)
        if isinstance(source, Mapping):
            sources = [f"{key}={_absolute(value)}" for key, value in source.items()]
        elif isinstance(source, (str, os.PathLike)):
            sources = [_absolute(source)]
        else:
            sources = [_absolute(one) for one in source]
        project.cli.run("project", "add", name=name, source=sources, detect=detect)
        return project

    @classmethod
    def init(
        cls,
        path: PathLike,
        *,
        detect: bool = False,
        force: bool = False,
        cli: Cli | None = None,
        **cli_options: Any,
    ) -> Project:
        """Make a directory a workspace (``ekos init``): ``ekos.toml`` and ``.ekos/`` in it."""
        project = cls(path=path, cli=cli, **cli_options)
        project.run("init", detect=detect, force=force)
        return project

    def show(self) -> JsonDict:
        """Where a home project's sources, config and state are (``ekos project show``)."""
        shown: JsonDict = self.cli.run("project", "show", name=self._home_name(), json=True).data
        return shown

    def remove(self, *, purge: bool = False) -> None:
        """Remove a home project. Its data goes to the home's trash unless ``purge``."""
        self.cli.run("project", "remove", name=self._home_name(), purge=purge, yes=purge)

    def _home_name(self) -> str:
        if self.name is None:
            raise _native.NotSupported(
                f"{self.path} is a directory workspace, not a project in the EKOS home"
            )
        return self.name

    # -- any command -------------------------------------------------------------------------

    def run(self, *path: str, **options: Any) -> Result:
        """Run any ``ekos`` command against this project (see :meth:`ekos.Cli.run`).

        shop.run("export", "ossie", status="all", out="model.yaml")
        shop.run("semantics", "list", json=True).data
        """
        if self.path is not None:
            options.setdefault("cwd", self.path)
        return self.cli.run(*path, _project=self.name, **options)

    def start(self, *path: str, **options: Any) -> subprocess.Popen[str]:
        """Start a command that keeps running against this project (see :meth:`ekos.Cli.start`).

        server = shop.start("mcp", "serve", arguments={"tcp": "127.0.0.1:7331"})
        """
        if self.path is not None:
            options.setdefault("cwd", self.path)
        return self.cli.start(*path, _project=self.name, **options)

    def _json(self, *path: str, **arguments: Any) -> JsonDict:
        data: JsonDict = self.run(*path, json=True, **arguments).data
        return data

    # -- the pipeline ------------------------------------------------------------------------

    def _stage(self, name: str, *, check: bool, echo: bool, **arguments: Any) -> Stage:
        handle, log = tempfile.mkstemp(prefix=f"ekos-{name}-", suffix=".jsonl")
        os.close(handle)
        try:
            result = self.run(
                name, check=False, echo=echo, env={"EKOS_RUN_LOG": log}, arguments=arguments
            )
            stage = Stage(
                name=name,
                returncode=result.returncode,
                seconds=result.seconds,
                stdout=result.stdout,
                stderr=result.stderr,
                events=_events(log),
            )
        finally:
            try:
                os.remove(log)
            except OSError:
                pass
        if check and not stage.ok:
            said = failure_text(stage.stderr, stage.stdout)
            raise CommandError(
                f"`ekos {name}` failed ({stage.returncode}): {said}",
                argv=result.argv,
                returncode=stage.returncode,
                stderr=stage.stderr,
            )
        return stage

    def build(
        self,
        *,
        source: str | Sequence[str] | None = None,
        check: bool = True,
        echo: bool = False,
    ) -> Stage:
        """Observe the sources (``ekos build``); ``source`` limits it to the named ones."""
        return self._stage("build", check=check, echo=echo, source=source)

    def recover(self, *, parallel: bool = False, check: bool = True, echo: bool = False) -> Stage:
        """Run the knowledge-recovery passes (``ekos recover``)."""
        return self._stage("recover", check=check, echo=echo, parallel=parallel)

    def resolve(self, *, force: bool = False, check: bool = True, echo: bool = False) -> Stage:
        """Resolve identities across sources (``ekos resolve``)."""
        return self._stage("resolve", check=check, echo=echo, force=force)

    def compile_stage(self, *, check: bool = True, echo: bool = False) -> Stage:
        """The semantic compiler alone (``ekos compile``); :meth:`compile` is the whole run."""
        return self._stage("compile", check=check, echo=echo)

    def commit(self, *, yes: bool = False, check: bool = True, echo: bool = False) -> Stage:
        """Write the compiled model to the ledger (``ekos commit``)."""
        return self._stage("commit", check=check, echo=echo, yes=yes)

    def compile(self, *, check: bool = True, echo: bool = False) -> CompileRun:
        """The whole pipeline in order: build, recover, resolve, compile, commit.

        It stops at the first stage that fails and raises :class:`ekos.CommandError`; with
        ``check=False`` the :class:`CompileRun` is returned instead, its ``failed`` naming the
        stage. No stage calls a model unless the project's ``ekos.toml`` configures one.
        """
        stages: list[Stage] = []
        for name in STAGES:
            stage = self._stage(name, check=check, echo=echo)
            stages.append(stage)
            if not stage.ok:
                break
        return CompileRun(stages=stages)

    # -- looking at it -----------------------------------------------------------------------

    def status(self) -> JsonDict:
        """Counts, the store, and whether the sources changed (``ekos status --json``)."""
        return self._json("status")

    def doctor(self) -> JsonDict:
        """The environment and configuration checks (``ekos doctor --json``)."""
        data: JsonDict = self.run("doctor", json=True, check=False).data or {}
        return data

    def coverage(self) -> JsonDict:
        """Which input kinds compiled into objects, and which produced nothing."""
        return self._json("coverage")

    def freshness(self) -> JsonDict:
        """Which source files changed since the ledger was committed."""
        return self._json("freshness")

    def sources(self) -> list[JsonDict]:
        """The project's named inputs (``ekos source list --json``)."""
        found: list[JsonDict] = self.run("source", "list", json=True).data or []
        return found

    def add_source(self, name: str, path: PathLike, *, kind: str | None = None) -> None:
        """Add a directory to the project under a name (``ekos source add``)."""
        self.run("source", "add", name=name, path=_absolute(path), kind=kind)

    def remove_source(self, name: str) -> None:
        """Take a named input out of the project (``ekos source remove``)."""
        self.run("source", "remove", name=name)

    def open(self, *, read_scope: JsonDict | None = None) -> _embedded.Knowledge:
        """The compiled ledger, read in this process (:func:`ekos.open`)."""
        if self.name is not None:
            return _embedded.open(
                project=self.name,
                tenant=self.cli.tenant,
                home=self.cli.home,
                read_scope=read_scope,
            )
        return _embedded.open(self.path, read_scope=read_scope)

    # Last in the class: after it, `list[...]` in a signature would name this method.
    @classmethod
    def list(cls, *, cli: Cli | None = None, **cli_options: Any) -> list[JsonDict]:
        """The projects in the EKOS home (``ekos project list --json``)."""
        runner = cli if cli is not None else Cli(**cli_options)
        found: list[JsonDict] = runner.run("project", "list", json=True).data or []
        return found


def _absolute(path: PathLike) -> str:
    return os.path.abspath(os.path.expanduser(os.fspath(path)))
