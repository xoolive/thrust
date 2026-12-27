"""The SIDs and STARs of every source, with the attributes of their legs
(the data tests are skipped without $AIRAC_DATA)."""

import os
from pathlib import Path

import pytest

from thrust.airac import AiracSources
from thrust.core.field15 import AiracDatabase
from thrust.procedures import (
    AiploaderProceduresSource,
    AixmProceduresSource,
    CifpProceduresSource,
    DdrProceduresSource,
    NasrProceduresSource,
)


def airac_data(*parts: str) -> Path:
    """A path in $AIRAC_DATA: the test is skipped without it."""
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    path = Path(root).joinpath(*parts)
    moved = {"sia_france": "other_aixm/france", "eaipchina": "other_aixm/china"}
    if (
        parts
        and parts[0] in moved
        and Path(root, moved[parts[0]], *parts[1:]).exists()
    ):
        # now under other_aixm
        path = Path(root, moved[parts[0]], *parts[1:])
    if not path.exists():
        pytest.skip(f"{path} is missing")
    return path


def aiploader_country(country: str) -> Path:
    """The aiploader folder, with the archives of a country (in
    ``<region>/<country>/`` or ``<country>/``): skipped without them."""
    root = airac_data("aiploader")
    if not any(root.glob(f"{country}/*.tar.zst")) and not any(
        root.glob(f"*/{country}/*.tar.zst")
    ):
        pytest.skip(f"no archive of {country} in {root}")
    return root


def latest(folder: Path, pattern: str) -> Path:
    files = sorted(folder.glob(pattern))
    if not files:
        pytest.skip(f"no {pattern} in {folder}")
    return files[-1]


def test_aiploader_china_botpu3t() -> None:
    root = aiploader_country("china")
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
    root = aiploader_country("china")
    aiploader_country("japan")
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
    # the latest cycle with its SIDs (the CI data set has none)
    cycles = sorted(airac_data("eurocontrol_aixm").glob("AIRAC_*"))
    cycles = [c for c in cycles if any(c.glob("StandardInstrumentDeparture*"))]
    if not cycles:
        pytest.skip("no AIRAC cycle with SIDs")
    source = AixmProceduresSource(cycles[-1])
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
    root = aiploader_country("china")
    database = AiracDatabase.from_aiploader(str(root))
    procedures = database.procedures("BOTPU3T", airport="ZBTJ", runway="34R")
    assert [p.runways for p in procedures] == [["34R"]]
    segments = database.enrich_route(
        "BOTPU3T BOTPU", origin="ZBTJ", origin_runway="34L"
    )
    # from the airport: the first leg ends at an altitude (CA)
    assert [s.start.name for s in segments[:2]] == ["ZBTJ", "TJ896"]
    assert segments[-1].end.name == "BOTPU"


def test_cifp_klax() -> None:
    folder = airac_data("faa_cifp")
    source = CifpProceduresSource(folder, when="2026-12-01")
    assert source.airac == "2612"
    star = source.resolve_procedure(
        "ANJLL4", airport="KLAX", runway="25L", transition="CGNEY"
    )
    assert len(star) == 1
    glesn = next(leg for leg in star[0].legs if leg.fix == "GLESN")
    assert str(glesn.altitude) == "FL240–FL300"  # noqa: RUF001
    assert str(glesn.speed) == "280 kt"
    sids = {p.designator for p in source.list_procedures("SID")}
    assert {"CHATY5", "GARDY4"} <= sids
    sid = source.resolve_procedure("CHATY5", airport="KLAX", runway="06R")
    assert sid[0].legs[0].to_dict()["path_terminator"] == "VA"
    # an approach with its transition and its missed approach
    (approach,) = source.resolve_procedure(
        "I25L", kind="APPROACH", airport="KLAX", transition="SEAVU"
    )
    assert approach.legs[0].fix == "SEAVU"
    missed = [leg.fix for leg in approach.legs if leg.missed and leg.fix]
    assert missed == ["CATLY", "CATLY"]
    # the routes of field 15
    database = AiracDatabase.from_cifp(str(folder), when="2026-12-01")
    segments = database.enrich_route(
        "CHATY5 GMN", origin="KLAX", origin_runway="06R"
    )
    names = [s.to_dict()["end"]["name"] for s in segments]
    assert names[-1] == "GMN" and "CHATY" in names


def test_airac_sources() -> None:
    sia = airac_data("sia_france")
    xplane = airac_data("xplane", "xplane11_native_1901.zip")
    sources = AiracSources(sia_france=sia, xplane=xplane)
    labels = [s["label"] for s in sources.select("2026-12-01")]
    assert labels == ["sia_france", "xplane"]
    airports = [a for a in sources.airports("2026-12-01") if a.code == "LFBO"]
    assert [a.source for a in airports] == ["sia_france"]
    tou = [
        p
        for p in sources.navaids("2026-12-01")
        if p.code == "TOU" and p.kind == "navaid"
    ]
    assert tou and tou[0].source == "sia_france"
    afric = sources.resolve_procedure(
        "AFRIC5A", airport="LFBO", runway="14R", when="2026-12-01"
    )
    assert [p.source for p in afric] == ["xplane"]
    # without airport: from the index of X-Plane
    afric = sources.resolve_procedure("AFRI5A", runway="14R", when="2026-12-01")
    assert [p.airport for p in afric] == ["LFBO"]
    # the routes of field 15: SIA France and X-Plane merged
    database = sources.database("2026-12-01")
    segments = database.enrich_route(
        "AFRIC5A AFRIC", origin="LFBO", origin_runway="14R"
    )
    assert segments[-1].to_dict()["end"]["name"] == "AFRIC"
