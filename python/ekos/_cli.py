"""Every ``ekos`` command from Python, through the binary's own catalogue (RFC 0269 phase 2).

``ekos commands --json`` lists each command with its arguments and a class. :class:`Cli` reads
it from the binary it found and builds every command line from it, so a command or a flag the
binary has is available here with no change to this package. It is never a shell: an argument
list goes to :mod:`subprocess`.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import sysconfig
import time
import warnings
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any

from . import _native
from ._types import JsonDict, _Record

PathLike = str | os.PathLike[str]

INSTALL_LINE = "pip install ekos-bin"
# A human decision (confirm, reject, resolve, approve): refused unless asked for on purpose.
REVIEW = "review"
STDERR_TAIL = 2000


class CommandError(_native.EkosError):
    """A command that could not be built, or that ran and failed.

    ``argv`` is the command line (empty when it was never built), ``returncode`` the exit status
    (``None`` when nothing ran) and ``stderr`` what the command wrote there.
    """

    def __init__(
        self,
        message: str,
        *,
        argv: Sequence[str] = (),
        returncode: int | None = None,
        stderr: str = "",
    ) -> None:
        super().__init__(message)
        self.argv = list(argv)
        self.returncode = returncode
        self.stderr = stderr


class BinaryNotFound(_native.EkosError):
    """No ``ekos`` binary: the message says how to install one."""


@dataclass(frozen=True)
class Argument(_Record):
    """One argument of a command, as the binary describes it."""

    id: str
    long: str | None
    index: int | None
    kind: str
    multiple: bool
    required: bool
    possible: tuple[str, ...]
    default: tuple[str, ...]
    value_name: str | None
    help: str

    @classmethod
    def from_json(cls, raw: JsonDict) -> Argument:
        return cls(
            id=raw["id"],
            long=raw.get("long"),
            index=raw.get("index"),
            kind=raw["kind"],
            multiple=bool(raw.get("multiple")),
            required=bool(raw.get("required")),
            possible=tuple(raw.get("possible") or ()),
            default=tuple(raw.get("default") or ()),
            value_name=raw.get("value_name"),
            help=raw.get("help", ""),
        )


@dataclass(frozen=True)
class Command(_Record):
    """One command: its path (``("project", "add")``), what running it means, its arguments.

    ``access`` is the catalogue class: ``read``, ``write``, ``review``, ``admin``, ``external``
    or ``local``. ``metered`` says the command may call the configured model.
    """

    path: tuple[str, ...]
    about: str
    access: str
    metered: bool
    arguments: tuple[Argument, ...]

    @classmethod
    def from_json(cls, raw: JsonDict) -> Command:
        return cls(
            path=tuple(raw["path"]),
            about=raw.get("about", ""),
            access=raw["class"],
            metered=bool(raw.get("metered")),
            arguments=tuple(Argument.from_json(a) for a in raw.get("args", [])),
        )

    @property
    def name(self) -> str:
        """The path as one text: ``"project add"``."""
        return " ".join(self.path)


@dataclass(frozen=True)
class Result(_Record):
    """What a command did. ``data`` is its output parsed, when it was run with ``json=True``."""

    argv: list[str]
    returncode: int
    stdout: str
    stderr: str
    seconds: float
    data: Any = None

    @property
    def ok(self) -> bool:
        """Whether the command exited with 0."""
        return self.returncode == 0


def find_binary(explicit: PathLike | None = None) -> str:
    """The ``ekos`` binary: ``explicit``, then ``EKOS_BIN``, then the one installed beside this
    interpreter (where ``ekos-bin`` puts it), then ``PATH``."""
    if explicit is not None:
        return _existing(os.fspath(explicit), "bin=")
    named = os.environ.get("EKOS_BIN")
    if named:
        return _existing(named, "EKOS_BIN")
    scripts = sysconfig.get_path("scripts")
    for directory in (scripts, os.path.dirname(sys.executable)):
        found = shutil.which("ekos", path=directory) if directory else None
        if found:
            return found
    found = shutil.which("ekos")
    if found:
        return found
    raise BinaryNotFound(
        f"no `ekos` binary: install it with `{INSTALL_LINE}`, or set EKOS_BIN to one"
    )


def _existing(candidate: str, source: str) -> str:
    resolved = shutil.which(os.path.expanduser(candidate))
    if resolved is None:
        raise BinaryNotFound(f"{source} names {candidate!r}, which is not a program that runs")
    return resolved


def _text(spec: Argument, item: Any) -> str:
    """One value of a valued argument as text, checked."""
    if isinstance(item, bool) or not isinstance(item, (str, int, float, os.PathLike)):
        raise CommandError(f"{spec.id}: a value is text, a number or a path")
    text = os.fspath(item) if isinstance(item, os.PathLike) else str(item)
    if spec.kind == "path":
        # No shell reads this, so `~` is expanded here. It is made absolute against this
        # process's directory: with `--project` the command works in the project's source
        # directory, and a relative `out=` would otherwise be written among the sources.
        text = os.path.abspath(os.path.expanduser(text))
    if "\x00" in text:
        raise CommandError(f"{spec.id}: a value cannot hold a NUL byte")
    if spec.possible and text not in spec.possible:
        raise CommandError(f"{spec.id} is one of {', '.join(spec.possible)}")
    return text


def _values(spec: Argument, value: Any) -> list[str]:
    """Every value given for a valued argument, as text."""
    items = list(value) if isinstance(value, (list, tuple)) else [value]
    if len(items) > 1 and not spec.multiple:
        raise CommandError(f"{spec.id} takes one value")
    return [_text(spec, item) for item in items]


def _absent(value: Any) -> bool:
    return value is None or value == "" or value == [] or value == ()


def _flag(spec: Argument, value: Any) -> list[str]:
    """``--long`` for a set flag, nothing for an unset one."""
    if not isinstance(value, bool):
        raise CommandError(f"{spec.id} is a flag: True or False")
    return [f"--{spec.long}"] if value else []


def _named(command: Command, arguments: Mapping[str, Any]) -> dict[str, Any]:
    """``arguments`` keyed by catalogue id. ``from_`` names ``from``: an id may be a keyword."""
    known = {a.id for a in command.arguments}
    out: dict[str, Any] = {}
    unknown = []
    for key, value in arguments.items():
        name = key if key in known else key.rstrip("_").replace("-", "_")
        if name not in known:
            unknown.append(key)
        out[name] = value
    if unknown:
        raise CommandError(
            f"{', '.join(sorted(unknown))}: not an argument of `ekos {command.name}` "
            f"(it takes: {', '.join(sorted(known)) or 'none'})"
        )
    return out


def build_argv(command: Command, arguments: Mapping[str, Any]) -> list[str]:
    """The words after ``ekos`` for ``command`` with ``arguments``.

    Options are written ``--long=value`` and positionals after ``--``, so no value can pose as
    an option. Raises :class:`CommandError` naming what is wrong.
    """
    values = _named(command, arguments)
    options: list[str] = []
    positionals: list[tuple[int, list[str]]] = []
    for spec in command.arguments:
        value = values.get(spec.id)
        if _absent(value):
            if spec.required:
                raise CommandError(f"`ekos {command.name}` needs {spec.id}")
        elif spec.kind == "flag":
            options.extend(_flag(spec, value))
        elif spec.long:
            options.extend(f"--{spec.long}={text}" for text in _values(spec, value))
        else:
            positionals.append((spec.index or 0, _values(spec, value)))
    argv = [*command.path, *options]
    if positionals:
        argv.append("--")
        for _, texts in sorted(positionals, key=lambda item: item[0]):
            argv.extend(texts)
    return argv


class Cli:
    """The ``ekos`` command, called from Python.

        cli = ekos.Cli()
        cli.run("project", "add", name="shop", source="~/src/shop", detect=True)
        cli.run("project", "list", json=True).data

    ``bin`` is the binary (see :func:`find_binary`), ``home`` and ``tenant`` are ``--home`` and
    ``--tenant`` for every command, ``env`` is added to this process's environment. Commands
    that record a human decision (class ``review``) are refused unless ``review=True``: set it
    when a person runs the script and means to decide.
    """

    def __init__(
        self,
        *,
        bin: PathLike | None = None,  # noqa: A002 - the binary, as EKOS_BIN names it
        home: PathLike | None = None,
        tenant: str | None = None,
        env: Mapping[str, str] | None = None,
        review: bool = False,
    ) -> None:
        self.bin = find_binary(bin)
        self.home = None if home is None else os.path.abspath(os.path.expanduser(os.fspath(home)))
        self.tenant = tenant
        self.env = dict(env or {})
        self.review = review
        self._catalogue: dict[tuple[str, ...], Command] | None = None
        self._version: str | None = None

    # -- the catalogue -----------------------------------------------------------------------

    def _load(self) -> dict[tuple[str, ...], Command]:
        if self._catalogue is None:
            argv = [self.bin, "commands", "--json"]
            done = subprocess.run(
                argv, capture_output=True, text=True, env=self._environment(None), check=False
            )
            if done.returncode != 0:
                raise CommandError(
                    f"`ekos commands --json` failed ({done.returncode}): "
                    f"{done.stderr[-STDERR_TAIL:]}",
                    argv=argv,
                    returncode=done.returncode,
                    stderr=done.stderr,
                )
            raw = json.loads(done.stdout)
            self._version = str(raw.get("version", ""))
            if self._version != _native.engine_version():
                warnings.warn(
                    f"the ekos binary is {self._version} and this package "
                    f"{_native.engine_version()}: {self.bin}",
                    UserWarning,
                    stacklevel=3,
                )
            commands = [Command.from_json(entry) for entry in raw["commands"]]
            self._catalogue = {command.path: command for command in commands}
        return self._catalogue

    @property
    def version(self) -> str:
        """The binary's version."""
        self._load()
        assert self._version is not None
        return self._version

    def commands(self) -> list[Command]:
        """Every command the binary has."""
        return list(self._load().values())

    def command(self, *path: str) -> Command:
        """One command by its path: ``cli.command("project", "add")``."""
        words = tuple(word for part in path for word in part.split())
        found = self._load().get(words)
        if found is None:
            near = sorted(c.name for c in self._load().values() if c.path[:1] == words[:1])
            hint = f" ({', '.join(near)})" if near else ""
            raise CommandError(f"`ekos {' '.join(words)}` is not a command{hint}")
        return found

    # -- running -----------------------------------------------------------------------------

    def _environment(self, extra: Mapping[str, str] | None) -> dict[str, str]:
        return {**os.environ, **self.env, **(extra or {})}

    def _global_options(self, project: str | None) -> list[str]:
        options = []
        if self.home is not None:
            options.append(f"--home={self.home}")
        if self.tenant is not None:
            options.append(f"--tenant={self.tenant}")
        if project is not None:
            options.append(f"--project={project}")
        return options

    def argv(
        self,
        *path: str,
        arguments: Mapping[str, Any] | None = None,
        _project: str | None = None,
        **named: Any,
    ) -> list[str]:
        """The full command line :meth:`run` would start, without starting it."""
        command = self.command(*path)
        if command.access == REVIEW and not self.review:
            raise _native.NotSupported(
                f"`ekos {command.name}` records a person's decision. Make the Cli or Project "
                "with review=True when a person runs this and means to decide"
            )
        words = build_argv(command, {**(arguments or {}), **named})
        return [self.bin, *self._global_options(_project), *words]

    def run(
        self,
        *path: str,
        arguments: Mapping[str, Any] | None = None,
        check: bool = True,
        timeout: float | None = None,
        cwd: PathLike | None = None,
        echo: bool = False,
        env: Mapping[str, str] | None = None,
        _project: str | None = None,
        **named: Any,
    ) -> Result:
        """Run one command and wait for it.

        The words are the command's path; its arguments are keywords named by their catalogue
        id (``arguments=`` takes the same as a dict, for an id that collides with an option
        here). A flag takes a bool, a repeatable argument a list. A non-zero exit raises
        :class:`CommandError` unless ``check=False``. ``echo=True`` lets the command write to
        this process's terminal instead of capturing its output.
        """
        merged = {**(arguments or {}), **named}
        argv = self.argv(*path, arguments=merged, _project=_project)
        started = time.monotonic()
        try:
            done = subprocess.run(
                argv,
                capture_output=not echo,
                text=True,
                env=self._environment(env),
                cwd=None if cwd is None else os.fspath(cwd),
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired as late:
            raise CommandError(
                f"`{' '.join(argv[1:])}` was stopped after {timeout} s", argv=argv
            ) from late
        result = Result(
            argv=argv,
            returncode=done.returncode,
            stdout=done.stdout or "",
            stderr=done.stderr or "",
            seconds=round(time.monotonic() - started, 3),
        )
        if check and not result.ok:
            said = failure_text(result.stderr, result.stdout)
            raise CommandError(
                f"`ekos {' '.join(argv[1:])}` failed ({result.returncode}): {said}",
                argv=argv,
                returncode=result.returncode,
                stderr=result.stderr,
            )
        if merged.get("json") is True and result.ok and result.stdout.strip():
            return Result(**{**result.__dict__, "data": _parsed(result)})
        return result

    def start(
        self,
        *path: str,
        arguments: Mapping[str, Any] | None = None,
        cwd: PathLike | None = None,
        env: Mapping[str, str] | None = None,
        _project: str | None = None,
        **popen: Any,
    ) -> subprocess.Popen[str]:
        """Start a command that keeps running (``mcp serve``, ``console run``) and return it.

        The command's own arguments go in ``arguments=``; other keywords go to
        :class:`subprocess.Popen` (``stdin=``, ``stdout=`` …). Stopping it is the caller's job.
        """
        argv = self.argv(*path, arguments=arguments, _project=_project)
        return subprocess.Popen(
            argv,
            text=True,
            env=self._environment(env),
            cwd=None if cwd is None else os.fspath(cwd),
            **popen,
        )


def failure_text(stderr: str, stdout: str = "") -> str:
    """What a failed command said, for an exception's message: the end of its stderr.

    With ``RUST_BACKTRACE`` set the error is followed by a stack trace many times its length;
    the trace is left out here (``CommandError.stderr`` keeps all of it), or the message would
    be the trace's last lines and not the error.
    """
    text = stderr.split("\nStack backtrace:")[0].strip() or stdout.strip()
    return text[-STDERR_TAIL:]


def _parsed(result: Result) -> Any:
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as bad:
        raise CommandError(
            f"`ekos {' '.join(result.argv[1:])}` did not print JSON: {bad}",
            argv=result.argv,
            returncode=result.returncode,
            stderr=result.stderr,
        ) from bad
