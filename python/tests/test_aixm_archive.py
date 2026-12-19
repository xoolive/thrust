"""AIXM data read from archives laid out as the AIP data set of China."""

from __future__ import annotations

import zipfile
from datetime import datetime, timezone
from pathlib import Path

from thrust.airac import aixm_archives
from thrust.airports import AixmAirportsSource
from thrust.airspaces import AixmAirspacesSource
from thrust.field15 import AiracDatabase
from thrust.navpoints import AixmNavpointsSource

HEADER = (
    '<?xml version="1.0" encoding="UTF-8"?>'
    "<message:AIXMBasicMessage"
    ' xmlns:message="http://www.aixm.aero/schema/5.1.1/message"'
    ' xmlns:aixm="http://www.aixm.aero/schema/5.1.1"'
    ' xmlns:gml="http://www.opengis.net/gml/3.2"'
    ' xmlns:xlink="http://www.w3.org/1999/xlink" gml:id="m">'
)


def message(*members: str) -> str:
    content = "".join(
        f"<message:hasMember>{m}</message:hasMember>" for m in members
    )
    return f"{HEADER}{content}</message:AIXMBasicMessage>"


def feature(kind: str, uuid: str, content: str) -> str:
    return (
        f'<aixm:{kind} gml:id="uuid.{uuid}">'
        f'<gml:identifier codeSpace="urn:uuid:">{uuid}</gml:identifier>'
        f'<aixm:timeSlice><aixm:{kind}TimeSlice gml:id="ts.{uuid}">'
        "<aixm:interpretation>BASELINE</aixm:interpretation>"
        f"{content}</aixm:{kind}TimeSlice></aixm:timeSlice></aixm:{kind}>"
    )


def point(uuid: str, name: str, lat: float, lon: float) -> str:
    return feature(
        "DesignatedPoint",
        uuid,
        f"<aixm:designator>{name}</aixm:designator>"
        f"<aixm:name>{name}</aixm:name><aixm:type>ICAO</aixm:type>"
        f'<aixm:location><aixm:Point gml:id="p.{uuid}">'
        f"<gml:pos>{lat} {lon}</gml:pos></aixm:Point></aixm:location>",
    )


def segment(uuid: str, start: str, end: str) -> str:
    def end_point(tag: str, ref: str) -> str:
        return (
            f'<aixm:{tag}><aixm:EnRouteSegmentPoint gml:id="{tag}.{uuid}">'
            "<aixm:pointChoice_fixDesignatedPoint"
            f' xlink:href="urn:uuid:{ref}"/>'
            f"</aixm:EnRouteSegmentPoint></aixm:{tag}>"
        )

    return feature(
        "RouteSegment",
        uuid,
        end_point("start", start)
        + '<aixm:routeFormed xlink:href="urn:uuid:r1"/>'
        + end_point("end", end),
    )


def documents() -> dict[str, str]:
    surface = (
        "<gml:GeodesicString><gml:posList>"
        "30.0 110.0 31.0 110.0 31.0 111.0 30.0 110.0"
        "</gml:posList></gml:GeodesicString>"
    )
    return {
        "DesignatedPoint": message(
            point("pa", "AAAAA", 30.0, 110.0),
            point("pb", "BBBBB", 30.0, 111.0),
            point("pc", "CCCCC", 30.0, 112.0),
        ),
        "Route": message(
            feature(
                "Route",
                "r1",
                "<aixm:designatorSecondLetter>A</aixm:designatorSecondLetter>"
                "<aixm:designatorNumber>999</aixm:designatorNumber>",
            )
        ),
        # segments in no particular order
        "RouteSegment": message(
            segment("s2", "pb", "pc"), segment("s1", "pa", "pb")
        ),
        "AirportHeliport": message(
            feature(
                "AirportHeliport",
                "ad1",
                "<aixm:designator>ZZZZ</aixm:designator>"
                "<aixm:name>TEST</aixm:name>"
                "<aixm:locationIndicatorICAO>ZZZZ</aixm:locationIndicatorICAO>"
                "<aixm:type>AD</aixm:type>"
                '<aixm:ARP><aixm:ElevatedPoint gml:id="e.ad1">'
                "<gml:pos>31.0 121.0</gml:pos></aixm:ElevatedPoint></aixm:ARP>",
            )
        ),
        "Navaid": message(),
        "Airspace": message(
            feature(
                "Airspace",
                "as1",
                "<aixm:type>TMA</aixm:type>"
                "<aixm:designator>POLY</aixm:designator>"
                "<aixm:name>POLY</aixm:name>"
                "<aixm:geometryComponent><aixm:AirspaceGeometryComponent>"
                "<aixm:theAirspaceVolume><aixm:AirspaceVolume>"
                '<aixm:upperLimit uom="M">6000</aixm:upperLimit>'
                "<aixm:horizontalProjection><aixm:Surface>"
                f"{surface}"
                "</aixm:Surface></aixm:horizontalProjection>"
                "</aixm:AirspaceVolume></aixm:theAirspaceVolume>"
                "</aixm:AirspaceGeometryComponent></aixm:geometryComponent>",
            )
        ),
    }


def write_archive(path: Path) -> Path:
    eff = path.name.split("_EFF")[1][:12]
    with zipfile.ZipFile(path, "w") as archive:
        for kind, xml in documents().items():
            name = f"Baseline/CN_AIP-DS_{kind}_BASELINE_EFF{eff}_AIRAC_V0.xml"
            archive.writestr(name, xml)
        # differences are left aside
        archive.writestr(
            f"Difference/CN_AIP-DS_DesignatedPoint_DIFF-BL_EFF{eff}_AIRAC_V0.xml",
            message(point("trap", "TRAPP", 0.0, 0.0)),
        )
    return path


def test_archive_sources(tmp_path: Path) -> None:
    archive = write_archive(
        tmp_path / "CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip"
    )

    airports = AixmAirportsSource(archive).list_airports()
    assert [a.to_dict()["icao"] for a in airports] == ["ZZZZ"]

    fixes = AixmNavpointsSource(archive).list_points("fix")
    assert sorted(p.to_dict()["code"] for p in fixes) == [
        "AAAAA",
        "BBBBB",
        "CCCCC",
    ]

    segments = AiracDatabase(str(archive)).enrich_route("AAAAA A999 CCCCC")
    names = [s.to_dict()["end"]["name"] for s in segments]
    assert names == ["BBBBB", "CCCCC"]

    (airspace,) = AixmAirspacesSource(archive).list_airspaces()
    record = airspace.to_dict()
    assert record["designator"] == "POLY"
    assert record["source"] == "eaipchina_aixm"
    assert len(record["coordinates"]) == 4
    # 6000 m, in flight levels
    assert abs(record["upper"] - 6000 / 0.3048 / 100) < 1e-6


def test_archive_selection_by_date(tmp_path: Path) -> None:
    for name in [
        "CN_AIP-DS_EFF202610281600_AIRAC2611_V0.zip",
        "CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip",
    ]:
        write_archive(tmp_path / name)

    archives = aixm_archives(str(tmp_path))
    assert [a["airac"] for a in archives] == ["2611", "2612"]
    assert archives[1]["effective"] == datetime(
        2026, 11, 25, 16, tzinfo=timezone.utc
    )

    when = datetime(2026, 11, 1, tzinfo=timezone.utc)
    database = AiracDatabase(str(tmp_path), when)
    assert len(database.enrich_route("AAAAA A999 CCCCC")) == 2
