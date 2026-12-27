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
    @staticmethod
    def from_cifp(
        path: str, when: None | str | date | datetime = None
    ) -> AiracDatabase:
        """The CIFP of the FAA: an archive, ``FAACIFP18``, or a folder of
        archives (the one in effect at `when`): airports, navaids,
        waypoints, SIDs and STARs (merge with the NASR for the airways)."""
    @staticmethod
    def from_xplane(path: str) -> AiracDatabase:
        """The navigation data of X-Plane (a folder or a zip archive) as
        the source of last resort of the routes: an empty database (to
        merge last) whose ``enrich_route`` looks in X-Plane for the
        features of a route found nowhere else, read only then."""
    def fallback_stats(self) -> tuple[int, bool] | None: ...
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
