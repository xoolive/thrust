"""The AIXM data sets of the countries (``$AIRAC_DATA/open_aixm/<country>/
AIRAC_<cycle>/``), read as those of EUROCONTROL: skipped without them."""

from __future__ import annotations

import os
from pathlib import Path

import pytest

from thrust.airac import AiracSources


def open_aixm() -> Path:
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    path = Path(root).expanduser() / "open_aixm"
    if not any(path.glob("*/AIRAC_*/AirportHeliport.BASELINE.zip")):
        pytest.skip(f"no AIXM data set in {path}")
    return path


def test_open_aixm_sources() -> None:
    sources = AiracSources(open_aixm=open_aixm())
    selected = sources.select()
    assert selected and all(s["label"] == "open_aixm" for s in selected)
    navaids = sources.navaids()
    assert navaids and {n.source for n in navaids} == {"open_aixm"}
    # Biggin Hill VOR/DME, in the United Kingdom
    if any("uk" in Path(s["path"]).parts for s in selected):
        (big,) = [n for n in navaids if n.code == "BIG" and n.type == "VOR/DME"]
        assert big.latitude == pytest.approx(51.33, abs=0.1)
        assert big.frequency == pytest.approx(115.1)
    assert sources.airports()
    # no procedures in these data sets: none, without error
    assert sources.procedures() == []


def test_open_aixm_exclude_and_kind() -> None:
    root = open_aixm()
    sources = AiracSources(open_aixm=root)
    countries = {Path(s["path"]).parent.name for s in sources.select()}
    excluded = sorted(countries)[0]
    sources.exclude_countries("open_aixm", [excluded])
    left = {Path(s["path"]).parent.name for s in sources.select()}
    assert left == countries - {excluded}
    sources.exclude_countries("open_aixm", [])
    assert {Path(s["path"]).parent.name for s in sources.select()} == countries
    kinds = {a.kind for a in sources.airports()}
    assert "airport" in kinds and kinds <= {
        None,
        "airport",
        "heliport",
        "airport_heliport",
        "landing_site",
        "other",
    }


def test_eurocontrol_ddr_source() -> None:
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    ddr = Path(root).expanduser() / "eurocontrol_ddr"
    if not any(ddr.glob("*AIRAC 1903*.zip")):
        pytest.skip(f"no DDR data set of 1903 in {ddr}")
    sources = AiracSources(eurocontrol_ddr=ddr)
    (selected,) = sources.select("2019-03-10")
    assert (selected["label"], selected["airac"]) == ("eurocontrol_ddr", "1903")


def test_open_aixm_navpoints_starting() -> None:
    sources = AiracSources(open_aixm=open_aixm())
    points = sources.navpoints_starting("big")
    assert points and all(p.code.startswith("BIG") for p in points)
    assert sources.navpoints_starting("") == []
