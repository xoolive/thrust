"""The navaids: type, frequency, channel and status, and their completion
with other sources (the data tests are skipped without $AIRAC_DATA)."""

from __future__ import annotations

import os
from pathlib import Path

import pytest

from thrust.navpoints import (
    FaaArcgisNavpointsSource,
    NasrNavpointsSource,
    SiaFranceNavpointsSource,
    channel_frequency,
    completed,
    frequency_channel,
)

#: The AIXM data of France and China, now under ``other_aixm``.
_MOVED = {"sia_france": "other_aixm/france", "eaipchina": "other_aixm/china"}


def _moved(root: Path, source: str) -> Path:
    """The folder of a source in ``root``, under ``other_aixm`` when moved
    there, else under its former name."""
    new = root / _MOVED.get(source, source)
    return new if new.exists() else root / source


def _airac_data(source: str) -> Path:
    root = os.getenv("AIRAC_DATA")
    if not root:
        pytest.skip("AIRAC_DATA is not set")
    path = _moved(Path(root).expanduser(), source)
    if not path.exists():
        pytest.skip(f"no {path}")
    return path


def test_channels() -> None:
    assert channel_frequency("82Y") == pytest.approx(113.55)
    assert channel_frequency("117Y") == pytest.approx(117.05)
    assert channel_frequency("CH 95X") == pytest.approx(114.8)
    assert channel_frequency("ABC") is None
    assert frequency_channel(113.55) == "82Y"
    assert frequency_channel(116.8) == "115X"
    assert frequency_channel(100.0) is None


def test_completed_dme_stays_dme() -> None:
    sia = {
        "code": "CGN",
        "source": "sia_france",
        "type": "DME",
        "channel": "82Y",
        "latitude": 49.0,
        "longitude": 2.5,
    }
    xplane = {
        "code": "CGN",
        "source": "xplane",
        "type": "VOR/DME",
        "frequency": 115.35,
        "latitude": 49.0001,
        "longitude": 2.5001,
    }
    result = completed(sia, [xplane])
    assert result["type"] == "DME"
    assert result["channel"] == "82Y"
    assert result["frequency"] == pytest.approx(113.55)


def test_completed_frequency_from_open_source() -> None:
    official = {
        "code": "ABC",
        "source": "eurocontrol",
        "type": "VOR/DME",
        "latitude": 45.0,
        "longitude": 5.0,
    }
    far = {
        "code": "ABC",
        "source": "xplane",
        "frequency": 112.0,
        "latitude": 46.0,
        "longitude": 5.0,
    }
    near = {
        "code": "ABC",
        "source": "xplane",
        "frequency": 113.0,
        "latitude": 45.0,
        "longitude": 5.0,
    }
    assert completed(official, [far]).get("frequency") is None
    result = completed(official, [far, near])
    assert result["frequency"] == pytest.approx(113.0)
    assert result["channel"] == "77X"


def test_sia_france() -> None:
    source = SiaFranceNavpointsSource(_airac_data("sia_france"))
    (cgn,) = [p for p in source.resolve_point("CGN") if p.type == "DME"]
    assert cgn.channel == "82Y"
    assert cgn.frequency == pytest.approx(113.55)
    assert cgn.to_dict()["type"] == "DME"


def test_nasr_vortac() -> None:
    folder = _airac_data("faa_nasr")
    zips = sorted(folder.glob("28DaySubscription_Effective_*.zip"))
    if not zips:
        pytest.skip("no NASR subscription file")
    source = NasrNavpointsSource(zips[-1])
    (sea,) = [
        p for p in source.resolve_point("SEA", "navaid") if p.type == "VORTAC"
    ]
    assert sea.frequency == pytest.approx(116.8)
    assert sea.channel == "115X"
    assert sea.in_service is True


def test_faa_arcgis_position() -> None:
    folder = _airac_data("faa_arcgis")
    if not any(folder.glob("faa_navaid_components.json*")):
        pytest.skip("no navaid components")
    source = FaaArcgisNavpointsSource(folder)
    (sea,) = [
        p for p in source.resolve_point("SEA", "navaid") if p.type == "VORTAC"
    ]
    # LATITUDE and LONGITUDE are DMS strings ("47-26-07.390N")
    assert sea.latitude == pytest.approx(47.435, abs=0.01)
    assert sea.longitude == pytest.approx(-122.31, abs=0.01)
    assert sea.channel == "115X"
    points = source.list_points()
    assert all(p.latitude != 0 or p.longitude != 0 for p in points)
