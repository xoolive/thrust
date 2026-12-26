//! Tests on a synthetic archive laid out as the AIP data set of China.

use std::collections::HashMap;
use std::io::{Cursor, Write};

use chrono::{TimeZone, Utc};
use zip::{write::SimpleFileOptions, ZipWriter};

use super::*;
use crate::data::core::aixm51::airspace::parse_airspaces;
use crate::data::core::aixm51::dataset::parse_aixm_dataset;
use crate::data::eurocontrol::aixm::EurocontrolAixmBytes;
use crate::data::eurocontrol::database::AirwayDatabase;

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?><message:AIXMBasicMessage xmlns:message="http://www.aixm.aero/schema/5.1.1/message" xmlns:aixm="http://www.aixm.aero/schema/5.1.1" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:xlink="http://www.w3.org/1999/xlink" gml:id="m">"#;

fn message(members: &[String]) -> String {
    let members: String = members
        .iter()
        .map(|m| format!("<message:hasMember>{m}</message:hasMember>"))
        .collect();
    format!("{HEADER}{members}</message:AIXMBasicMessage>")
}

fn feature(kind: &str, id: &str, content: &str) -> String {
    format!(
        r#"<aixm:{kind} gml:id="uuid.{id}"><gml:identifier codeSpace="urn:uuid:">{id}</gml:identifier><aixm:timeSlice><aixm:{kind}TimeSlice gml:id="ts.{id}"><aixm:interpretation>BASELINE</aixm:interpretation>{content}</aixm:{kind}TimeSlice></aixm:timeSlice></aixm:{kind}>"#
    )
}

fn point(id: &str, designator: &str, lat: f64, lon: f64) -> String {
    feature(
        "DesignatedPoint",
        id,
        &format!(
            r#"<aixm:designator>{designator}</aixm:designator><aixm:name>{designator}</aixm:name><aixm:type>ICAO</aixm:type><aixm:location><aixm:Point gml:id="p.{id}"><gml:pos>{lat} {lon}</gml:pos></aixm:Point></aixm:location>"#
        ),
    )
}

fn segment(id: &str, route: &str, start: &str, end: &str) -> String {
    let end_point = |tag: &str, point: &str| {
        format!(
            r#"<aixm:{tag}><aixm:EnRouteSegmentPoint gml:id="{tag}.{id}"><aixm:pointChoice_fixDesignatedPoint xlink:href="urn:uuid:{point}"/></aixm:EnRouteSegmentPoint></aixm:{tag}>"#
        )
    };
    feature(
        "RouteSegment",
        id,
        &format!(
            r#"{}<aixm:routeFormed xlink:href="urn:uuid:{route}"/>{}"#,
            end_point("start", start),
            end_point("end", end)
        ),
    )
}

/// The documents of the synthetic data set, by feature type.
fn documents() -> Vec<(&'static str, String)> {
    let points = message(&[
        point("pa", "AAAAA", 30.0, 110.0),
        point("pb", "BBBBB", 30.0, 111.0),
        point("pc", "CCCCC", 30.0, 112.0),
        point("pd", "DDDDD", 30.0, 113.0),
        point("px", "XXXXX", 21.974, 100.760),
    ]);
    let route = message(&[feature(
        "Route",
        "r1",
        "<aixm:designatorSecondLetter>A</aixm:designatorSecondLetter><aixm:designatorNumber>999</aixm:designatorNumber>",
    )]);
    // segments in no particular order
    let segments = message(&[
        segment("s3", "r1", "pc", "pd"),
        segment("s1", "r1", "pa", "pb"),
        segment("s2", "r1", "pb", "pc"),
    ]);
    let airport = message(&[feature(
        "AirportHeliport",
        "ad1",
        r#"<aixm:designator>ZZZZ</aixm:designator><aixm:name>TEST</aixm:name><aixm:locationIndicatorICAO>ZZZZ</aixm:locationIndicatorICAO><aixm:type>AD</aixm:type><aixm:fieldElevation uom="M">10</aixm:fieldElevation><aixm:ARP><aixm:ElevatedPoint gml:id="e.ad1"><gml:pos>31.0 121.0</gml:pos></aixm:ElevatedPoint></aixm:ARP>"#,
    )]);
    let navaid = message(&[feature(
        "Navaid",
        "n1",
        r#"<aixm:type>NDB</aixm:type><aixm:designator>FO</aixm:designator><aixm:name>NDB</aixm:name><aixm:location xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:nil="true"/>"#,
    )]);
    let volume = |surface: &str| {
        format!(
            r#"<aixm:geometryComponent><aixm:AirspaceGeometryComponent gml:id="g"><aixm:theAirspaceVolume><aixm:AirspaceVolume gml:id="v"><aixm:upperLimit uom="M">6000</aixm:upperLimit><aixm:upperLimitReference>STD</aixm:upperLimitReference><aixm:horizontalProjection><aixm:Surface gml:id="s"><gml:patches><gml:PolygonPatch><gml:exterior><gml:Ring><gml:curveMember><gml:Curve gml:id="c"><gml:segments>{surface}</gml:segments></gml:Curve></gml:curveMember></gml:Ring></gml:exterior></gml:PolygonPatch></gml:patches></aixm:Surface></aixm:horizontalProjection></aixm:AirspaceVolume></aixm:theAirspaceVolume></aixm:AirspaceGeometryComponent></aixm:geometryComponent>"#
        )
    };
    let airspaces = message(&[
        // a nil name must not swallow the following airspaces
        feature(
            "Airspace",
            "as0",
            r#"<aixm:type>FIR</aixm:type><aixm:designator>NIL</aixm:designator><aixm:name xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" nilReason="unknown" xsi:nil="true"/>"#,
        ),
        feature(
            "Airspace",
            "as1",
            &format!(
                "<aixm:type>TMA</aixm:type><aixm:designator>POLY</aixm:designator><aixm:name>POLY</aixm:name>{}",
                volume("<gml:GeodesicString><gml:posList>30.0 110.0 31.0 110.0 31.0 111.0 30.0 110.0</gml:posList></gml:GeodesicString>")
            ),
        ),
        feature(
            "Airspace",
            "as2",
            &format!(
                "<aixm:type>CTA</aixm:type><aixm:designator>ARC</aixm:designator><aixm:name>ARC</aixm:name>{}",
                volume(
                    r#"<gml:GeodesicString><gml:posList>21.5236 100.7325</gml:posList></gml:GeodesicString><gml:ArcByCenterPoint numArc="1"><gml:pointProperty xlink:href="urn:uuid:px" xlink:title="XXXXX"/><gml:radius uom="KM">50.0</gml:radius><gml:startAngle uom="deg">184.0</gml:startAngle><gml:endAngle uom="deg">488.0</gml:endAngle></gml:ArcByCenterPoint>"#
                )
            ),
        ),
        feature(
            "Airspace",
            "as3",
            &format!(
                "<aixm:type>R</aixm:type><aixm:designator>CIRCLE</aixm:designator><aixm:name>CIRCLE</aixm:name>{}",
                volume(r#"<gml:CircleByCenterPoint numArc="1"><gml:pos>25.0 106.0</gml:pos><gml:radius uom="KM">5.0</gml:radius></gml:CircleByCenterPoint>"#)
            ),
        ),
    ]);
    vec![
        ("DesignatedPoint", points),
        ("Route", route),
        ("RouteSegment", segments),
        ("AirportHeliport", airport),
        ("Navaid", navaid),
        ("Airspace", airspaces),
    ]
}

fn zip(entries: &[(String, String)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in entries {
        writer.start_file(name.as_str(), SimpleFileOptions::default()).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const NAME: &str = "CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip";

/// An archive laid out as the AIP data set of China, with a document of
/// differences (with other points) and a checksum file to leave aside.
fn china_archive() -> Vec<u8> {
    let mut entries: Vec<(String, String)> = documents()
        .into_iter()
        .map(|(kind, xml)| {
            (
                format!("Baseline/CN_AIP-DS_{kind}_BASELINE_EFF202611251600_AIRAC_V0.xml"),
                xml,
            )
        })
        .collect();
    entries.push((
        "Difference/CN_AIP-DS_DesignatedPoint_DIFF-BL_EFF202611251600_AIRAC_V0.xml".to_string(),
        message(&[point("trap", "TRAPP", 0.0, 0.0)]),
    ));
    entries.push(("checksum.xml".to_string(), "<checksum><file/></checksum>".to_string()));
    zip(&entries)
}

/// The same documents laid out as EUROCONTROL data: a zip file per type.
fn eurocontrol_files() -> HashMap<String, Vec<u8>> {
    documents()
        .into_iter()
        .map(|(kind, xml)| {
            (
                format!("{kind}.BASELINE.zip"),
                zip(&[(format!("{kind}.BASELINE"), xml)]),
            )
        })
        .collect()
}

#[test]
fn metadata_from_file_name() {
    let metadata = ArchiveMetadata::from_file_name(NAME);
    assert_eq!(metadata.airac.as_deref(), Some("2612"));
    assert_eq!(metadata.version, Some(0));
    assert_eq!(
        metadata.effective,
        Some(Utc.with_ymd_and_hms(2026, 11, 25, 16, 0, 0).unwrap())
    );
    assert!(ArchiveMetadata::is_archive(NAME));
    assert!(!ArchiveMetadata::is_archive("AirportHeliport.BASELINE.zip"));
}

#[test]
fn features_found_by_content_without_differences() {
    let archive = EaipChinaArchive::from_bytes(NAME, china_archive()).unwrap();
    assert_eq!(
        archive.features(),
        [
            "AirportHeliport",
            "Airspace",
            "DesignatedPoint",
            "Navaid",
            "Route",
            "RouteSegment"
        ]
    );
    let database = AirwayDatabase::from_source(&archive).unwrap();
    assert_eq!(database.designated_points.len(), 5);
    assert!(database.designated_points.values().all(|p| p.designator != "TRAPP"));
}

#[test]
fn feature_of_an_empty_document_from_its_name() {
    let bytes = zip(&[(
        "Baseline/CN_AIP-DS_Navaid_BASELINE_EFF202611251600_AIRAC_V0.xml".to_string(),
        message(&[]),
    )]);
    let archive = EaipChinaArchive::from_bytes(NAME, bytes).unwrap();
    assert_eq!(archive.features(), ["Navaid"]);
    assert_eq!(feature_from_name("checksum.xml"), None);
}

#[test]
fn two_baselines_of_a_type_are_an_error() {
    let xml = message(&[point("pa", "AAAAA", 30.0, 110.0)]);
    let bytes = zip(&[
        ("Baseline/a.xml".to_string(), xml.clone()),
        ("Baseline/b.xml".to_string(), xml),
    ]);
    assert!(matches!(
        EaipChinaArchive::from_bytes(NAME, bytes),
        Err(ThrustError::InvalidData(_))
    ));
}

#[test]
fn same_dataset_as_eurocontrol_layout() {
    let china = EaipChinaArchive::from_bytes(NAME, china_archive()).unwrap();
    let eurocontrol = EurocontrolAixmBytes {
        files: eurocontrol_files(),
    };
    let a = parse_aixm_dataset(&china).unwrap();
    let b = parse_aixm_dataset(&eurocontrol).unwrap();
    assert_eq!(a.airports.len(), 1);
    assert_eq!(a.airports.len(), b.airports.len());
    assert_eq!(a.navaids.len(), b.navaids.len());
    assert_eq!(a.airways.len(), 1);
    assert_eq!(a.airways[0].source, LABEL);
    assert_eq!(b.airways[0].source, "eurocontrol_aixm");

    // the segments are chained whatever their order
    let codes = |points: &[crate::data::core::aixm51::dataset::AirwayPointRecord]| {
        points.iter().map(|p| p.code.clone()).collect::<Vec<_>>()
    };
    let mut chained = codes(&a.airways[0].points);
    if chained[0] != "AAAAA" {
        chained.reverse();
    }
    assert_eq!(chained, ["AAAAA", "BBBBB", "CCCCC", "DDDDD"]);
    assert_eq!(a.airways[0].name, b.airways[0].name);
    assert_eq!(a.airways[0].name, "A999");
}

#[test]
fn airspaces_with_lists_arcs_and_circles() {
    let archive = EaipChinaArchive::from_bytes(NAME, china_archive()).unwrap();
    let airspaces = parse_airspaces(&archive).unwrap();
    let polygon = |id: &str| airspaces[id].volumes[0].polygon.clone();
    assert_eq!(airspaces.len(), 4);
    assert_eq!(airspaces["as0"].name, None);
    assert_eq!(airspaces["as1"].name.as_deref(), Some("POLY"));

    assert_eq!(
        polygon("as1"),
        [(30.0, 110.0), (31.0, 110.0), (31.0, 111.0), (30.0, 110.0)]
    );
    assert_eq!(airspaces["as1"].volumes[0].upper_limit_uom.as_deref(), Some("M"));

    // an arc around a referenced designated point, 50 km away
    let arc = polygon("as2");
    assert!(arc.len() > 10);
    assert_eq!(arc[0], (21.5236, 100.7325));
    let center = (21.974_f64, 100.760_f64);
    for &(lat, lon) in &arc[1..] {
        let dy = (lat - center.0) * 111.195;
        let dx = (lon - center.1) * 111.195 * center.0.to_radians().cos();
        assert!(((dx * dx + dy * dy).sqrt() - 50.0).abs() < 0.5);
    }

    // a circle around a position
    let circle = polygon("as3");
    assert!(circle.len() > 10);
    assert!((circle[0].0 - circle[circle.len() - 1].0).abs() < 1e-9);
}

#[test]
fn archive_in_effect_at_a_date() {
    let directory = std::env::temp_dir().join(format!("thrust-eaipchina-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    for name in [
        "CN_AIP-DS_EFF202610281600_AIRAC2611_V0.zip",
        NAME,
        "CN_AIP-DS_EFF202611251600_AIRAC2612_V1.zip",
    ] {
        std::fs::write(directory.join(name), china_archive()).unwrap();
    }
    std::fs::write(directory.join("readme.md"), "not an archive").unwrap();

    let archives = EaipChinaArchives::open(&directory).unwrap();
    assert_eq!(archives.list().len(), 3);
    let at = |y, m, d| archives.at(Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap());
    assert_eq!(at(2026, 11, 1).unwrap().metadata.airac.as_deref(), Some("2611"));
    let latest = at(2026, 12, 1).unwrap().metadata;
    assert_eq!((latest.airac.as_deref(), latest.version), (Some("2612"), Some(1)));
    // before them all: the earliest one (the rule of airac::select)
    assert_eq!(at(2026, 1, 1).unwrap().metadata.airac.as_deref(), Some("2611"));
    assert_eq!(archives.latest().unwrap().metadata.version, Some(1));

    // a directory of archives and a single archive open as AIXM data
    let database = AirwayDatabase::new(&directory).unwrap();
    assert_eq!(database.routes.len(), 1);
    let database = AirwayDatabase::new(&directory.join(NAME)).unwrap();
    assert_eq!(database.route_segments.len(), 3);

    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn merged_datasets_meet_at_shared_points() {
    // another data set: airway B111 from EEEEE to AAAAA, published there
    // with its own identifier and a position 100 m away
    let documents = [
        (
            "DesignatedPoint",
            message(&[point("qe", "EEEEE", 30.0, 108.0), point("qa", "AAAAA", 30.0009, 110.0)]),
        ),
        (
            "Route",
            message(&[feature(
                "Route",
                "r2",
                "<aixm:designatorSecondLetter>B</aixm:designatorSecondLetter><aixm:designatorNumber>111</aixm:designatorNumber>",
            )]),
        ),
        ("RouteSegment", message(&[segment("t1", "r2", "qe", "qa")])),
        ("AirportHeliport", message(&[])),
        ("Navaid", message(&[])),
    ];
    let files = documents
        .into_iter()
        .map(|(kind, xml)| {
            (
                format!("{kind}.BASELINE.zip"),
                zip(&[(format!("{kind}.BASELINE"), xml)]),
            )
        })
        .collect();
    let mut database = AirwayDatabase::from_source(&EurocontrolAixmBytes { files }).unwrap();
    let china = EaipChinaArchive::from_bytes(NAME, china_archive()).unwrap();
    database.merge(AirwayDatabase::from_source(&china).unwrap());

    let route = crate::data::field15::Field15Parser::parse("EEEEE B111 AAAAA A999 DDDDD");
    let segments = database.enrich_route(route);
    let names = segments.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let b111 = Some("B111".to_string());
    let a999 = Some("A999".to_string());
    assert_eq!(names, [b111, a999.clone(), a999.clone(), a999]);
    // AAAAA is the point of the first data set
    assert!(matches!(
        &segments[0].end,
        crate::data::eurocontrol::database::ResolvedPoint::DesignatedPoint(p) if p.identifier == "qa"
    ));
}

#[test]
fn restricted_areas_looked_up_by_name() {
    use crate::data::core::aixm51::airspace::Airspace;
    let airspace = |designator: Option<&str>, type_: Option<&str>, name: Option<&str>| Airspace {
        designator: designator.map(str::to_string),
        type_: type_.map(str::to_string),
        name: name.map(str::to_string),
        ..Default::default()
    };
    // a nil designator, the designator as name (China)
    assert_eq!(
        airspace(None, Some("R"), Some("ZZ(R)001")).lookup_designator(),
        Some("ZZ(R)001")
    );
    assert_eq!(
        airspace(Some("ZZZZAPP"), Some("TMA"), Some("APPROACH")).lookup_designator(),
        Some("ZZZZAPP")
    );
    // the parts of other airspaces (EUROCONTROL)
    assert_eq!(airspace(None, Some("PART"), Some("PART 1")).lookup_designator(), None);
    assert_eq!(airspace(None, None, Some("PART 1")).lookup_designator(), None);
}
