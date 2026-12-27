from __future__ import annotations

import os
from pathlib import Path

import httpx
import pytest
import stamina

from thrust.airac import effective_date_from_airac_code
from thrust.airports import (
    FaaArcgisAirportsSource,
    NasrAirportsSource,
)
from thrust.airways import FaaArcgisAirwaysSource, NasrAirwaysSource
from thrust.navpoints import (
    FaaArcgisNavpointsSource,
    NasrNavpointsSource,
)

ARCGIS_BASE = "https://opendata.arcgis.com/datasets"
NASR_BASE = "https://nfdc.faa.gov/webContent/28DaySub"
#: the NASR cycle downloaded when none is there (AIRAC_TEST_DOWNLOAD=1)
NASR_AIRAC = "2508"

ARCGIS_FILES = {
    "faa_airports.json": "e747ab91a11045e8b3f8a3efd093d3b5_0",
    "faa_ats_routes.json": "acf64966af5f48a1a40fdbcb31238ba7_0",
    "faa_designated_points.json": "861043a88ff4486c97c3789e7dcdccc6_0",
    "faa_navaid_components.json": "c9254c171b6741d3a5e494860761443a_0",
}


def _airac_data(source: str) -> Path:
    """The folder of a source in $AIRAC_DATA (faa_arcgis, faa_nasr): the
    test is skipped without it."""
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    return Path(root).expanduser() / source


def _download_allowed() -> bool:
    return os.getenv("AIRAC_TEST_DOWNLOAD") == "1"


def _download(url: str, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    if target.exists() and target.stat().st_size > 0:
        return

    @stamina.retry(on=httpx.HTTPError, attempts=5)
    def _fetch_content() -> bytes:
        with httpx.Client(follow_redirects=True, timeout=120.0) as client:
            response = client.get(url)
            response.raise_for_status()
            return response.content

    target.write_bytes(_fetch_content())


def _ensure_arcgis_files() -> Path:
    root = _airac_data("faa_arcgis")
    for filename, dataset_id in ARCGIS_FILES.items():
        path = root / filename
        # the GeoJSON file, or the same compressed with Zstandard
        if any(
            p.exists() and p.stat().st_size > 0
            for p in (path, path.with_name(f"{filename}.zst"))
        ):
            continue
        if not _download_allowed():
            pytest.skip(f"{path} is missing (AIRAC_TEST_DOWNLOAD=1)")
        _download(f"{ARCGIS_BASE}/{dataset_id}.geojson", path)
    return root


def _ensure_nasr_zip() -> Path:
    """The latest NASR subscription file in $AIRAC_DATA/faa_nasr."""
    root = _airac_data("faa_nasr")
    named = sorted(
        p
        for p in root.glob("28DaySubscription_Effective_*.zip")
        if p.is_file() and p.stat().st_size > 0
    )
    if named:
        return named[-1]
    if not _download_allowed():
        pytest.skip(f"no NASR file in {root} (AIRAC_TEST_DOWNLOAD=1)")
    effective = effective_date_from_airac_code(NASR_AIRAC)
    name = f"28DaySubscription_Effective_{effective}.zip"
    _download(f"{NASR_BASE}/{name}", root / name)
    return root / name


def test_faa_arcgis_airports_source_real_data() -> None:
    src = FaaArcgisAirportsSource(_ensure_arcgis_files())

    rows = src.list_airports()
    assert len(rows) > 1000

    codes = {row.code.upper() for row in rows}
    icaos = {str(row.icao or "").upper() for row in rows}
    for code in ["KLAX", "KATL", "KJFK", "KORD"]:
        assert code in codes or code in icaos

    assert any(
        code in codes or code in icaos
        for code in ["CYVR", "CYUL", "YVR", "YUL"]
    )

    lax = src.resolve_airport("LAX")
    assert len(lax) >= 1
    assert any(row.latitude != 0.0 and row.longitude != 0.0 for row in lax)
    assert any("LOS ANGELES" in str(row.name or "").upper() for row in lax)


def test_faa_arcgis_navpoints_source_real_data() -> None:
    src = FaaArcgisNavpointsSource(_ensure_arcgis_files())

    fixes = src.resolve_point("BASYE", "fix")
    assert len(fixes) >= 1

    navaids = src.resolve_point("BAF", "navaid")
    assert len(navaids) >= 1
    assert any("BARNES" in str(row.name or "").upper() for row in navaids)

    airways = FaaArcgisAirwaysSource(_ensure_arcgis_files()).resolve_airway(
        "J48"
    )
    assert len(airways) >= 1


def test_nasr_airports_and_navpoints_sources_real_data() -> None:
    nasr_zip = _ensure_nasr_zip()

    airport_src = NasrAirportsSource(nasr_zip)
    all_airports = airport_src.list_airports()
    codes = {row.code.upper() for row in all_airports}
    icaos = {str(row.icao or "").upper() for row in all_airports}
    for code in ["KLAX", "KATL", "KJFK", "KORD"]:
        assert code in codes or code in icaos
    lax = airport_src.resolve_airport("KLAX")
    assert len(lax) >= 1
    assert any("LOS ANGELES" in str(row.name or "").upper() for row in lax)

    nav_src = NasrNavpointsSource(nasr_zip)
    fixes = nav_src.resolve_point("BASYE", "fix")
    assert len(fixes) >= 1
    assert any(row.latitude != 0.0 and row.longitude != 0.0 for row in fixes)

    bafi = nav_src.resolve_point("BAF", "navaid")
    assert len(bafi) >= 1
    assert any("BARNES" in str(row.name or "").upper() for row in bafi)

    airways = NasrAirwaysSource(nasr_zip).resolve_airway("J48")
    assert len(airways) >= 1
