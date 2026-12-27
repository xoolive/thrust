from typing import Any, Protocol

from .procedures import ProcedureRecord

class _NavpointRecord(Protocol):
    """A ``thrust.navpoints.NavpointRecord``."""

    code: str
    kind: str
    latitude: float
    longitude: float
    name: str | None
    identifier: str | None
    point_type: str | None
    description: str | None
    frequency: float | None
    region: str | None
    source: str
    type: str | None
    channel: str | None
    declination: float | None
    magnetic_variation: float | None
    elevation: float | None
    range: float | None
    def to_dict(self) -> dict[str, Any]: ...

class _AirwayPointRecord(Protocol):
    code: str
    raw_code: str | None
    kind: str
    latitude: float
    longitude: float
    def to_dict(self) -> dict[str, Any]: ...

class _AirwayRecord(Protocol):
    """A ``thrust.airways.AirwayRecord``."""

    name: str
    points: list[_AirwayPointRecord]
    source: str
    route_class: str | None
    def to_dict(self) -> dict[str, Any]: ...

class XPlaneNavaid:
    """A navaid of ``earth_nav.dat``, with its fields as published.

    ``row_code``: 2 NDB, 3 VOR, 4 ILS, 5 LOC, 6 GS, 7, 8, 9 markers, 12 DME
    of another navaid, 13 DME alone; ``type``: ``NDB``, ``VOR``, ``ILS``,
    ``LOC``, ``GS``, ``OM``, ``MM``, ``IM``, ``DME`` or ``TACAN``;
    ``elevation`` in ft; ``frequency`` in kHz for an NDB, in MHz otherwise;
    ``range`` in NM; ``variation``: the slaved variation of a VOR, the
    bearing of a localizer…; ``terminal`` and ``region`` (X-Plane 11 and
    later); ``name``: the rest of the line."""

    row_code: int
    type: str
    latitude: float
    longitude: float
    elevation: float
    frequency: float
    range: float
    variation: float
    ident: str
    terminal: str | None
    region: str | None
    name: str
    def to_dict(self) -> dict[str, Any]: ...

class XPlaneNavdata:
    """The navigation data of X-Plane in a folder or a zip archive (at its
    root or in one folder, as ``xplane11_native_1901.zip``):
    ``earth_fix.dat``, ``earth_nav.dat``, ``earth_awy.dat``, those there,
    at least one. The procedures of an airport, in ``CIFP/<ICAO>.dat`` next
    to them, are read when asked for."""

    airac: str | None
    def __init__(self, path: str) -> None: ...
    @staticmethod
    def from_texts(
        fix: str | None = None, nav: str | None = None, awy: str | None = None
    ) -> XPlaneNavdata: ...
    def resolve_point(
        self, code: str, kind: str | None = None
    ) -> list[_NavpointRecord]: ...
    def list_points(self, kind: str | None = None) -> list[_NavpointRecord]: ...
    def list_navaids(self) -> list[XPlaneNavaid]: ...
    def resolve_airway(self, name: str) -> list[_AirwayRecord]: ...
    def list_airways(self) -> list[_AirwayRecord]: ...
    def add_cifp(self, airport: str, text: str) -> None: ...
    def cifp_airports(self) -> list[str]: ...
    def list_procedures(
        self, airport: str, kind: str | None = None
    ) -> list[ProcedureRecord]: ...
    def resolve_procedure(
        self,
        designator: str,
        airport: str | None = None,
        kind: str | None = None,
        runway: str | None = None,
        transition: str | None = None,
    ) -> list[ProcedureRecord]: ...
    def procedure_airports(self, designator: str) -> list[str]: ...
