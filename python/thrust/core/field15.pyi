from datetime import date, datetime
from typing import Any

from .procedures import ProcedureRecord

class Point:
    latitude: float
    longitude: float
    name: str | None

    def to_dict(self) -> dict[str, Any]: ...

class Segment:
    start: Point
    end: Point
    name: str | None

    def to_dict(self) -> dict[str, Any]: ...

class AiracDatabase:
    def __init__(
        self, path: str, when: None | str | date | datetime = None
    ) -> None:
        """AIXM data: a directory of EUROCONTROL zip files, an archive of
        the AIP data set of China, or a directory of such archives (the
        archive in effect at `when`, or the latest one)."""
    @staticmethod
    def from_aiploader(
        root: str, when: None | str | date | datetime = None
    ) -> AiracDatabase:
        """The archives of aiploader in a folder, in effect at `when`."""
    @staticmethod
    def from_sia_france(
        path: str, when: None | str | date | datetime = None
    ) -> AiracDatabase:
        """An export of the SIA (France): the zip file, or a folder of
        exports (the one in effect at `when`, the latest one by default)."""
    @staticmethod
    def from_nasr(path: str) -> AiracDatabase: ...
    def merge(self, other: AiracDatabase) -> None:
        """Add the data of another database, to resolve routes crossing
        both: points of the same name a few kilometres apart are taken as
        one."""
    def enrich_route(
        self,
        route: str,
        origin: None | str = None,
        destination: None | str = None,
        origin_runway: None | str = None,
        destination_runway: None | str = None,
    ) -> list[Segment]:
        """The segments of a route; the airports and runways select the
        variants of the SID and STAR."""
    def procedures(
        self,
        designator: str,
        kind: None | str = None,
        airport: None | str = None,
        runway: None | str = None,
        transition: None | str = None,
    ) -> list[ProcedureRecord]:
        """The SIDs and STARs of the merged data sets for a query."""

def parse(route: str) -> list[Any]:
    """Parse a raw ICAO field 15 route string into a list of tokens."""
