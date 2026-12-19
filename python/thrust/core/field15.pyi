from datetime import datetime
from typing import Any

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
    def __init__(self, path: str, when: None | datetime = None) -> None:
        """AIXM data: a directory of EUROCONTROL zip files, an archive of
        the AIP data set of China, or a directory of such archives (the
        archive in effect at `when`, or the latest one)."""
    def merge(self, other: AiracDatabase) -> None:
        """Add the data of another database, to resolve routes crossing
        both: points of the same name a few kilometres apart are taken as
        one."""
    def enrich_route(
        self,
        route: str,
        origin: None | str = None,
        destination: None | str = None,
    ) -> list[Segment]: ...

def parse(route: str) -> list[Any]:
    """Parse a raw ICAO field 15 route string into a list of tokens."""
