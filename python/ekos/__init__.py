"""EKOS — an embedded knowledge engine for Python (RFC 0269, provisional API).

``ekos.open(path)`` opens a compiled, evidence-backed EKOS knowledge ledger read-only, in this
process: no server and no Rust toolchain. Knowledge enters a ledger by compiling sources:
``ekos.Project`` and ``ekos.Cli`` run the ``ekos`` command for that (the ``ekos-bin`` wheel is
the binary); the reader itself cannot change a ledger.
"""

from __future__ import annotations

from . import _native
from ._cli import Argument, BinaryNotFound, Cli, Command, CommandError, Result
from ._embedded import Knowledge, KnowledgeAt, open  # noqa: A004 - `ekos.open` is the API
from ._native import EkosError, LedgerError, NotFound, NotSupported, QueryError
from ._project import CompileRun, Project, Stage
from ._types import (
    Answer,
    Change,
    Claim,
    ClaimEvidence,
    Diff,
    Evidence,
    Fact,
    Graph,
    Hit,
    ImpactHop,
    Neighbor,
    Object,
    ObjectState,
    RdfExport,
    Relationship,
    Status,
)

__all__ = [
    "Answer",
    "Argument",
    "BinaryNotFound",
    "Change",
    "Claim",
    "ClaimEvidence",
    "Cli",
    "Command",
    "CommandError",
    "CompileRun",
    "Diff",
    "EkosError",
    "Evidence",
    "Fact",
    "Graph",
    "Hit",
    "ImpactHop",
    "Knowledge",
    "KnowledgeAt",
    "LedgerError",
    "Neighbor",
    "NotFound",
    "NotSupported",
    "Object",
    "ObjectState",
    "Project",
    "QueryError",
    "RdfExport",
    "Relationship",
    "Result",
    "Stage",
    "Status",
    "open",
]

__version__: str = _native.engine_version()
