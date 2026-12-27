from datetime import date, datetime
from pathlib import Path
from typing import TypedDict

from .field15 import AiracDatabase
from .procedures import ProcedureRecord

class AixmArchive(TypedDict):
    path: str
    airac: None | str
    effective: None | datetime
    version: None | int

def airac_code_from_date(date: str) -> str: ...
def effective_date_from_airac_code(airac_code: str) -> str: ...
def airac_interval(airac_code: str) -> tuple[str, str]: ...
def aixm_archives(path: str) -> list[AixmArchive]:
    """The archives of the AIP data set of China at a path (an archive or a
    directory of archives), by effective time."""

def sia_france_exports(path: str) -> list[AixmArchive]:
    """The exports of the SIA (France) at a path (an export, or a folder of
    exports, in it or in its sub-folders), by effective date and version."""

class SelectedSource(TypedDict):
    family: str
    label: str
    path: str
    airac: None | str
    exact: bool

class _AirportRecord:
    code: str
    latitude: float
    longitude: float
    altitude: float | None
    iata: str | None
    icao: str | None
    name: str | None
    kind: str | None
    """``airport``, ``heliport``, ``airport_heliport``, ``landing_site``;
    ``seaplane_base``, ``gliderport``, ``ultralight``, ``balloonport`` (FAA);
    ``other`` (EUROCONTROL location indicators outside its area, such as
    cities)"""
    country: str | None
    source: str

class _NavpointRecord:
    code: str
    kind: str
    latitude: float
    longitude: float
    name: str | None
    frequency: float | None
    type: str | None
    channel: str | None
    declination: float | None
    magnetic_variation: float | None
    elevation: float | None
    range: float | None
    source: str

_When = None | str | date | datetime

class AiracSources:
    """The AIRAC data of several providers, each given by its path (a file
    or a folder of files, one per cycle). For a date (the latest data if
    None), the data in effect of each provider are read on first use, then
    kept, and merged: ``navaids()`` (one record per point, the official
    sources first, completed by the others; X-Plane only completes the
    frequencies), ``airports()``, ``procedures()`` (those of X-Plane with
    an airport only). ``open_aixm`` is a folder of the AIXM data sets some
    countries publish, as those of EUROCONTROL (``<country>/AIRAC_2613/``),
    the cycle in effect of each country used; ``eurocontrol_ddr`` the DDR
    data sets, used before the AIXM ones for a cycle these miss."""

    def __init__(
        self,
        *,
        eurocontrol: None | str | Path = None,
        eaipchina: None | str | Path = None,
        aiploader: None | str | Path = None,
        nasr: None | str | Path = None,
        sia_france: None | str | Path = None,
        faa_cifp: None | str | Path = None,
        faa_arcgis: None | str | Path = None,
        xplane: None | str | Path = None,
        open_aixm: None | str | Path = None,
        eurocontrol_ddr: None | str | Path = None,
    ) -> None: ...
    def exclude_countries(self, label: str, countries: list[str]) -> None:
        """Leave out the countries of ``aiploader`` or ``open_aixm`` by
        folder name (``china``, ``uk``); an empty list takes them all."""
    def select(self, when: _When = None) -> list[SelectedSource]: ...
    def database(self, when: _When = None) -> AiracDatabase: ...
    def navaids(self, when: _When = None) -> list[_NavpointRecord]: ...
    def navpoints_starting(
        self, prefix: str, when: _When = None
    ) -> list[_NavpointRecord]:
        """The fixes and navaids whose code starts with ``prefix``, merged."""
        ...
    def airports(self, when: _When = None) -> list[_AirportRecord]: ...
    def procedures(
        self, when: _When = None, airport: None | str = None
    ) -> list[ProcedureRecord]: ...
    def resolve_procedure(
        self,
        designator: str,
        kind: None | str = None,
        airport: None | str = None,
        runway: None | str = None,
        transition: None | str = None,
        when: _When = None,
    ) -> list[ProcedureRecord]: ...
