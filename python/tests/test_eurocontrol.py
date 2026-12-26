from __future__ import annotations

import os
from pathlib import Path

import pytest

from thrust.airports import AixmAirportsSource, DdrAirportsSource
from thrust.airspaces import AixmAirspacesSource, DdrAirspacesSource
from thrust.airways import AixmAirwaysSource, DdrAirwaysSource
from thrust.navpoints import AixmNavpointsSource, DdrNavpointsSource

#: the EUROCONTROL data tested, in $AIRAC_DATA
AIXM_CYCLE = "eurocontrol_aixm/AIRAC_2413"
DDR_FILE = (
    "eurocontrol_ddr/ENV_PostOPS_AIRAC_2111_04NOV2021_With_Airspace_Closure.zip"
)


def _airac_data(relative: str) -> Path:
    """A path in $AIRAC_DATA: the test is skipped without it."""
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    path = Path(root).expanduser() / relative
    if not path.exists():
        pytest.skip(f"{path} does not exist")
    return path


def _aixm_path() -> Path:
    return _airac_data(AIXM_CYCLE)


def _ddr_path() -> Path:
    return _airac_data(DDR_FILE)


def test_aixm_sources_parse_when_folder_available() -> None:
    path = _aixm_path()

    airports = AixmAirportsSource(path).list_airports()
    navpoint_src = AixmNavpointsSource(path)
    fixes = navpoint_src.list_points("fix")
    navaids = navpoint_src.list_points("navaid")
    airways = AixmAirwaysSource(path).list_airways()
    airspaces = AixmAirspacesSource(path).list_airspaces()

    assert len(airports) > 1000
    assert len(fixes) + len(navaids) > 1000
    assert isinstance(airways, list)
    assert len(airspaces) > 100

    airport_codes = {row.code.upper() for row in airports}
    for code in ["EHAM", "LSZH", "LFCL", "LFCX"]:
        assert code in airport_codes

    eham = AixmAirportsSource(path).resolve_airport("EHAM")
    assert len(eham) >= 1
    assert any(
        any(
            token in str(row.name or "").upper()
            for token in ("SCHIPHOL", "AMSTERDAM")
        )
        for row in eham
    )

    lszh = AixmAirportsSource(path).resolve_airport("LSZH")
    assert len(lszh) >= 1
    assert any("ZURICH" in str(row.name or "").upper() for row in lszh)

    # Depending on DDR cycle/source typing,
    # NARAK can be exposed as FIX or NAVAID.
    narak_fix = navpoint_src.resolve_point("NARAK", "fix")
    narak_navaid = navpoint_src.resolve_point("NARAK", "navaid")
    assert len(narak_fix) + len(narak_navaid) >= 1
    gai = navpoint_src.resolve_point("GAI", "navaid")
    tou = navpoint_src.resolve_point("TOU", "navaid")
    assert len(gai) >= 1
    assert len(tou) >= 1
    assert all(str(row.name or "").strip() for row in gai)
    assert all(str(row.name or "").strip() for row in tou)
    assert len(AixmAirwaysSource(path).resolve_airway("UM605")) >= 1


def test_ddr_sources_parse_when_folder_available() -> None:
    path = _ddr_path()

    airports = DdrAirportsSource(path).list_airports()
    navpoint_src = DdrNavpointsSource(path)
    fixes = navpoint_src.list_points("fix")
    navaids = navpoint_src.list_points("navaid")
    airways = DdrAirwaysSource(path).list_airways()
    airspaces = DdrAirspacesSource(path).list_airspaces()

    assert len(airports) > 100
    assert len(fixes) + len(navaids) > 1000
    assert len(airways) > 100
    assert len(airspaces) > 100

    airport_codes = {row.code.upper() for row in airports}
    for code in ["EHAM", "LSZH", "LFCL", "LFCX"]:
        assert code in airport_codes

    narak_fix = navpoint_src.resolve_point("NARAK", "fix")
    narak_navaid = navpoint_src.resolve_point("NARAK", "navaid")
    assert len(narak_fix) + len(narak_navaid) >= 1
    assert len(navpoint_src.resolve_point("GAI", "navaid")) >= 1
    assert len(navpoint_src.resolve_point("TOU", "navaid")) >= 1
    assert len(DdrAirwaysSource(path).resolve_airway("UM605")) >= 1


def test_enrich_route_selects_procedures_at_airports() -> None:
    from thrust.core.field15 import AiracDatabase

    database = AiracDatabase(str(_aixm_path()))
    # KEPER9E is published for Paris-Charles de Gaulle and Paris-Le Bourget
    route = (
        "N0430F300 FISTO7B FISTO DCT POI DCT PEPAX UT182 "
        "NIMER/N0401F240 UT182 KEPER KEPER9E"
    )
    for destination in ("LFPG", "LFPB"):
        segments = database.enrich_route(
            route, origin="LFBO", destination=destination
        )
        assert segments[0].to_dict()["start"]["name"] == "LFBO"
        assert segments[-1].to_dict()["end"]["name"] == destination
    # unknown airport: the procedure is looked for at any airport
    segments = database.enrich_route(route, destination="XXXX")
    assert segments[-1].to_dict()["end"]["name"] in ("LFPG", "LFPB")
