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
