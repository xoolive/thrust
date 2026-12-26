"""The SIDs and STARs of every source, with the attributes of their legs
(the data tests are skipped without $AIRAC_DATA)."""

import os
from pathlib import Path

import pytest

from thrust.core.field15 import AiracDatabase
from thrust.procedures import (
    AiploaderProceduresSource,
    AixmProceduresSource,
    DdrProceduresSource,
    NasrProceduresSource,
)


def airac_data(*parts: str) -> Path:
    """A path in $AIRAC_DATA: the test is skipped without it."""
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    path = Path(root).joinpath(*parts)
    if not path.exists():
        pytest.skip(f"{path} is missing")
    return path


def latest(folder: Path, pattern: str) -> Path:
    files = sorted(folder.glob(pattern))
    if not files:
        pytest.skip(f"no {pattern} in {folder}")
    return files[-1]


def test_aiploader_china_botpu3t() -> None:
    root = airac_data("aiploader")
    airac_data("aiploader", "china")
    source = AiploaderProceduresSource(root, country="china")
    both = source.resolve_procedure("BOTPU3T")
    assert {tuple(p.runways) for p in both} == {("34L",), ("34R",)}
    (sid,) = source.resolve_procedure(
        "botpu3t", kind="SID", airport="ZBTJ", runway="34L"
    )
    # the designator of the navigation databases, by the rule of ARINC 424
    assert sid.label() == "BOTPU3T/BOTP3T (SID ZBTJ RWY 34L)"
    assert sid.database_designator == "BOTP3T"
    assert sid.to_dict()["database_designator"] == "BOTP3T"
    first, *_, last = sid.legs
    assert (first.path_terminator, first.fix) == ("CA", None)
    assert first.altitude is not None and first.altitude.unit == "M"
    assert first.speed is not None
    assert (first.speed.condition, first.speed.upper) == ("at_or_below", 205)
    assert str(first.speed) == "≤ 205 kt"
    assert (last.fix, str(last.altitude)) == ("BOTPU", "4800 m")
    assert last.to_dict()["altitude"]["lower"] == 4800
    # a runway of the other side
    assert source.resolve_procedure("BOTPU3T", runway="16L") == []


def test_aiploader_short_and_long_names() -> None:
    root = airac_data("aiploader")
    airac_data("aiploader", "china")
    airac_data("aiploader", "japan")
    china = AiploaderProceduresSource(root, when="2026-12-24", country="china")
    # IDKEX FIVE Y at Beijing: IDKE5Y in the coding tables
    for name in ["IDKEX5Y", "IDKE5Y", "idkex-5y"]:
        found = china.resolve_procedure(name, airport="ZBAA", runway="36L")
        assert [(p.designator, p.database_designator) for p in found] == [
            ("IDKEX5Y", "IDKE5Y")
        ], name
    japan = AiploaderProceduresSource(root, when="2026-12-24", country="japan")
    # OSHIMA 1A ARRIVAL at Tokyo: XAC1A, after the VORTAC of OSHIMA
    (long,) = japan.resolve_procedure("OSHIMA1A", kind="STAR")
    (short,) = japan.resolve_procedure("XAC1A", kind="STAR")
    assert long.to_dict() == short.to_dict()
    assert short.label() == "OSHIMA1A/XAC1A (STAR RJTT RWY 34R/34L)"
    # a route of field 15 with either name
    database = AiracDatabase.from_aiploader(str(root), "2026-12-24")
    ends = {
        tuple(
            s.end.name
            for s in database.enrich_route(
                f"Y56 XAC {name}", destination="RJTT"
            )
        )
        for name in ["XAC1A", "OSHIMA1A"]
    }
    assert len(ends) == 1 and "ANZAC" in next(iter(ends))


def test_aixm_eurocontrol_lfpg() -> None:
    path = latest(airac_data("eurocontrol_aixm"), "AIRAC_*")
    source = AixmProceduresSource(path)
    sids = [p for p in source.list_procedures("SID") if p.airport == "LFPG"]
    assert len(sids) > 50
    designator = sids[0].designator
    # no runway in the data: the procedures are kept for any runway
    (sid,) = source.resolve_procedure(designator, airport="LFPG", runway="27L")
    assert sid.runways == [] and sid.legs[0].fix == "LFPG"
    assert any(leg.altitude is not None for leg in sid.legs)
    # seven characters: the designator of the databases has six (ARINC 424)
    long = [p for p in sids if len(p.designator) == 7 and p.database_designator]
    assert long
    short = long[0].database_designator
    assert short is not None and len(short) == 6
    found = source.resolve_procedure(short, airport="LFPG")
    assert {p.designator for p in found} == {long[0].designator}


def test_ddr_lfpg() -> None:
    folder = airac_data("eurocontrol_ddr")
    path = latest(folder, "ENV_PostOPS_AIRAC_2111*.zip")
    source = DdrProceduresSource(path)
    (sid,) = source.resolve_procedure("AGOPA5A")
    assert (sid.kind, sid.airport) == ("SID", "LFPG")
    assert sid.legs[-1].fix == "AGOPA"


def test_nasr_runways_and_transitions() -> None:
    path = latest(airac_data("faa_nasr"), "28DaySubscription_Effective_*.zip")
    source = NasrProceduresSource(path)
    bodies = source.resolve_procedure("LBSTA8", airport="KBOS")
    assert len(bodies) > 2
    assert all(p.legs[-1].fix == "LBSTA" for p in bodies)
    (rwy09,) = source.resolve_procedure("LBSTA8", airport="KBOS", runway="9")
    assert rwy09.runways == ["09"]
    (joined,) = source.resolve_procedure(
        "ACONY3", airport="TJSJ", runway="08", transition="SAPPO"
    )
    assert [leg.fix for leg in joined.legs] == ["ACONY", "PALDE", "SAPPO"]
    assert joined.transition == "SAPPO"


def test_database_runway_selection() -> None:
    root = airac_data("aiploader")
    airac_data("aiploader", "china")
    database = AiracDatabase.from_aiploader(str(root))
    procedures = database.procedures("BOTPU3T", airport="ZBTJ", runway="34R")
    assert [p.runways for p in procedures] == [["34R"]]
    segments = database.enrich_route(
        "BOTPU3T BOTPU", origin="ZBTJ", origin_runway="34L"
    )
    # from the airport: the first leg ends at an altitude (CA)
    assert [s.start.name for s in segments[:2]] == ["ZBTJ", "TJ896"]
    assert segments[-1].end.name == "BOTPU"
