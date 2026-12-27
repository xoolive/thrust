from datetime import date, datetime
from pathlib import Path
from typing import Any

class Constraint:
    """A constraint on the altitude or the speed: ``condition`` is ``at``,
    ``at_or_above`` (``lower``), ``at_or_below`` (``upper``) or ``between``;
    None when the text as published (``text``) could not be read. ``unit``:
    ``FT``, ``FL``, ``M``, ``KT``, ``KMH``. ``str()`` gives ``≥ FL160``."""

    condition: str | None
    lower: float | None
    upper: float | None
    unit: str | None
    text: str

    def to_dict(self) -> dict[str, Any]: ...

class ProcedureLeg:
    sequence: int
    path_terminator: str | None
    fix: str | None
    fix_kind: str | None
    latitude: float | None
    longitude: float | None
    altitude: Constraint | None
    speed: Constraint | None
    course: float | None
    turn: str | None
    fly_over: bool
    missed: bool
    navigation: str | None
    distance: float | None
    center: str | None
    radius: float | None
    time: float | None
    remarks: str | None
    navaid: str | None
    theta: float | None
    rho: float | None
    vertical_angle: float | None

    def to_dict(self) -> dict[str, Any]: ...

class ProcedureRecord:
    kind: str
    designator: str
    database_designator: str | None
    airport: str | None
    runways: list[str]
    transition: str | None
    source: str
    legs: list[ProcedureLeg]

    def label(self) -> str: ...
    def to_dict(self) -> dict[str, Any]: ...

class _ProceduresSource:
    def resolve_procedure(
        self,
        designator: str,
        kind: None | str = None,
        airport: None | str = None,
        runway: None | str = None,
        transition: None | str = None,
    ) -> list[ProcedureRecord]: ...
    def list_procedures(
        self, kind: None | str = None
    ) -> list[ProcedureRecord]: ...

class AixmProceduresSource(_ProceduresSource):
    def __init__(
        self, path: str | Path, when: None | str | date | datetime = None
    ) -> None: ...

class DdrProceduresSource(_ProceduresSource):
    def __init__(self, path: str | Path) -> None: ...

class NasrProceduresSource(_ProceduresSource):
    def __init__(self, path: str | Path) -> None: ...

class AiploaderProceduresSource(_ProceduresSource):
    def __init__(
        self,
        root: str | Path,
        when: None | str | date | datetime = None,
        country: None | str = None,
    ) -> None: ...

class CifpProceduresSource(_ProceduresSource):
    """The SIDs and STARs of the CIFP of the FAA (``CIFP_YYMMDD.zip``,
    ``FAACIFP18``, or a folder of archives: the one in effect at
    ``when``)."""

    airac: str | None
    def __init__(
        self, path: str | Path, when: None | str | date | datetime = None
    ) -> None: ...
