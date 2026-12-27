# ruff: noqa: E501

import os
import zipfile
from pathlib import Path

import pytest

from thrust.core.field15 import AiracDatabase
from thrust.xplane import XPlaneNavdata

FIX = """I
1101 Version - data cycle 1901, build 20181230, metadata FixXP1101.

 44.295277778    1.748888889  NARAK ENRT LF 2118994
 44.000000000    1.500000000  FISTO ENRT LF 2118994
 43.900000000    1.600000000  FISTO LFBO LF 2105409
99
"""

NAV = """I
1100 Version - data cycle 1901, build 20181230, metadata NavXP1100.

 3  43.680833333    1.309805556      574    11770   130     -0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME
12  43.680833333    1.309805556      574    11770   130      0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME
 2  43.500000000    1.000000000      500      415    50      0.000  TS ENRT LF TOULOUSE NDB
99
"""

AWY = """I
1100 Version - data cycle 1901, build 20181230, metadata AwyXP1100.

  TOU LF  3 FISTO LF 11 N 2 195 460 UN869
FISTO LF 11 NARAK LF 11 N 2 195 460 UN869
99
"""

# the files bundled with traffic: no header, older layouts
FIX_OLD = " 00.00000000  000.00000000 0000E\r\n 44.29527778  001.74888889 NARAK\r\n99\r\n"
NAV_OLD = (
    "3  43.68083333  001.30980556 000574 11770 130    0.0 TOU  "
    "TOULOUSE BLAGNAC VOR-DME\r\n99\r\n"
)
AWY_OLD = (
    "UN869 001 TOU 43.680833 1.309806\r\nUN869 002 NARAK 44.295278 1.748889\r\n"
)


def test_xplane_folder(tmp_path: Path) -> None:
    (tmp_path / "earth_fix.dat").write_text(FIX)
    (tmp_path / "earth_nav.dat").write_text(NAV)
    (tmp_path / "earth_awy.dat").write_text(AWY)
    data = XPlaneNavdata(str(tmp_path))
    assert data.airac == "1901"
    assert len(data.list_points("fix")) == 3
    (vor, dme) = data.resolve_point("TOU", "navaid")
    assert (vor.type, vor.frequency, vor.region) == ("VOR", 117.7, "LF")
    assert (dme.type, dme.channel) == ("DME", "124X")
    assert vor.source == "xplane"
    navaids = data.list_navaids()
    assert [n.row_code for n in navaids] == [3, 12, 2]
    assert navaids[2].to_dict()["frequency"] == 415
    assert navaids[0].elevation == 574
    (un869,) = data.resolve_airway("UN869")
    assert [p.code for p in un869.points] == ["TOU", "FISTO", "NARAK"]
    # the enroute FISTO
    assert un869.points[1].latitude == 44.0


def test_xplane_zip(tmp_path: Path) -> None:
    path = tmp_path / "xplane11_native_1901.zip"
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("earth_fix.dat", FIX)
        archive.writestr("earth_nav.dat", NAV)
        archive.writestr("earth_awy.dat", AWY)
        archive.writestr("CIFP/LFBO.dat", "")
    data = XPlaneNavdata(str(path))
    assert data.airac == "1901"
    assert len(data.list_points()) == 6
    assert len(data.resolve_airway("UN869")) == 1


def test_xplane_texts() -> None:
    data = XPlaneNavdata.from_texts(fix=FIX_OLD, nav=NAV_OLD, awy=AWY_OLD)
    assert data.airac is None
    assert [p.code for p in data.list_points("fix")] == ["0000E", "NARAK"]
    (tou,) = data.list_navaids()
    assert (tou.type, tou.frequency) == ("VOR", 117.7)
    assert tou.name == "TOULOUSE BLAGNAC VOR-DME"
    (un869,) = data.list_airways()
    assert [p.kind for p in un869.points] == ["navaid", "fix"]
    assert XPlaneNavdata.from_texts().list_points() == []


def test_xplane_missing(tmp_path: Path) -> None:
    with pytest.raises(OSError):
        XPlaneNavdata(str(tmp_path))


def test_xplane_1901() -> None:
    """The X-Plane 11 data of ``$AIRAC_DATA/xplane/xplane11_native_1901.zip``."""
    root = os.environ.get("AIRAC_DATA")
    if not root:
        pytest.skip("Set AIRAC_DATA (the folder of the AIRAC data sets)")
    path = Path(root).expanduser() / "xplane" / "xplane11_native_1901.zip"
    if not path.exists():
        pytest.skip(f"no X-Plane data in {path}")
    data = XPlaneNavdata(str(path))
    assert data.airac == "1901"
    (tou,) = [
        p
        for p in data.resolve_point("TOU", "navaid")
        if p.region == "LF" and p.type == "VOR"
    ]
    assert tou.frequency == pytest.approx(117.7)
    codes = [p.code for a in data.resolve_airway("UN869") for p in a.points]
    assert "NARAK" in codes


def _leg(fields: list[str]) -> str:
    """A line of ``CIFP/<ICAO>.dat`` (hand-written, XP-CIFP1101): the first
    fields of a leg, the others blank."""
    blank = [" "] * (38 - len(fields))
    return "SID:" + ",".join(fields + blank) + ";"


def test_xplane_procedures() -> None:
    navdata = XPlaneNavdata.from_texts(fix=FIX, nav=NAV)
    assert navdata.list_procedures("LFBO") == []
    text = "\n".join(
        [
            _leg(["010", "2", "NARA1A", "RW14B", "FISTO", "LF", "P", "C"]),
            _leg(["020", "2", "NARA1A", "RW14B", "TOU", "LF", "D", " "]),
            _leg(["030", "2", "NARA1A", "RW14B", "NARAK", "LF", "E", "A"]),
            "RWY:RW14L,     ,      ,00489, ,IAB ,1,   ;N43380000,E001210000,0000;",
            "RWY:RW14R,     ,      ,00488, ,IAC ,1,   ;N43383000,E001200000,0000;",
        ]
    )
    navdata.add_cifp("LFBO", text)
    assert navdata.cifp_airports() == ["LFBO"]
    (sid,) = navdata.resolve_procedure("NARAK1A", "LFBO", runway="14L")
    assert sid.database_designator == "NARA1A"
    assert sid.runways == ["14L", "14R"]
    assert [leg.fix for leg in sid.legs] == ["FISTO", "TOU", "NARAK"]
    # the terminal FISTO of LFBO
    assert sid.legs[0].latitude == 43.9
    assert [leg.fix_kind for leg in sid.legs] == ["fix", "navaid", "fix"]
    # without airport: from the designators of the files
    assert navdata.procedure_airports("NARAK1A") == ["LFBO"]
    (found,) = navdata.resolve_procedure("NARA1A", runway="14R")
    assert found.label() == sid.label()


def test_xplane_1901_procedures() -> None:
    root = os.environ.get("AIRAC_DATA")
    if not root:
        pytest.skip("Set AIRAC_DATA (the folder of the AIRAC data sets)")
    path = Path(root).expanduser() / "xplane" / "xplane11_native_1901.zip"
    if not path.exists():
        pytest.skip(f"{path} is missing")
    navdata = XPlaneNavdata(str(path))
    (afric,) = navdata.resolve_procedure("AFRI5A", "LFBO", runway="14R")
    assert afric.designator == "AFRIC5A"
    assert [leg.fix for leg in afric.legs if leg.fix] == [
        "D143H",
        "D143H",
        "D086L",
        "FINOT",
        "AFRIC",
    ]
    # without airport, and in the routes of field 15
    assert navdata.procedure_airports("AFRIC5A") == ["LFBO"]
    database = AiracDatabase.from_xplane(str(path))
    segments = database.enrich_route(
        "AFRI5A AFRIC", origin="LFBO", origin_runway="14R"
    )
    names = [s.to_dict()["end"]["name"] for s in segments]
    assert names[-1] == "AFRIC"
