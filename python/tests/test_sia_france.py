import os
from pathlib import Path

import pytest

from thrust.airac import sia_france_exports
from thrust.airports import SiaFranceAirportsSource
from thrust.airspaces import SiaFranceAirspacesSource
from thrust.airways import SiaFranceAirwaysSource
from thrust.navpoints import SiaFranceNavpointsSource


@pytest.fixture(scope="module")
def folder() -> Path:
    """The exports of the SIA in ``$AIRAC_DATA/sia_france``."""
    root = os.environ.get("AIRAC_DATA")
    if not root:
        pytest.skip("Set AIRAC_DATA (the folder of the AIRAC data sets)")
    # now under other_aixm, else under its former name
    path = Path(root).expanduser() / "other_aixm" / "france"
    if not path.exists():
        path = Path(root).expanduser() / "sia_france"
    if not path.exists() or not sia_france_exports(str(path)):
        pytest.skip(f"no export of the SIA in {path}")
    return path


def test_sia_france_sources(folder: Path) -> None:
    when = "2026-12-01"
    points = SiaFranceNavpointsSource(str(folder), when)
    (narak,) = points.resolve_point("NARAK", "fix")
    assert narak.latitude == pytest.approx(44.2953, abs=1e-3)
    assert narak.longitude == pytest.approx(1.7489, abs=1e-3)
    assert SiaFranceAirportsSource(str(folder)).resolve_airport("LFBO")
    assert SiaFranceAirwaysSource(str(folder)).list_airways()

    airspaces = SiaFranceAirspacesSource(str(folder))
    lfbo = airspaces.resolve_airspace("LFBO")
    assert {v.type_ for v in lfbo} == {"CTR", "TMA"}
    # the airspaces defined by a point only: no polygon
    points_only = [v for v in airspaces.list_airspaces() if v.point]
    assert len(points_only) > 1000
    assert all(v.coordinates == [] for v in points_only)
