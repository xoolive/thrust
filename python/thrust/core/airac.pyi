from datetime import datetime
from typing import TypedDict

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
