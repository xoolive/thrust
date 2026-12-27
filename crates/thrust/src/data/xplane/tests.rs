use super::*;
use crate::data::navaid::PointType;

// format 600 (as in traffic): no header, the grid points at 0° included
const FIX_600: &str = " 00.00000000  000.00000000 0000E\r
 00.00000000 -001.00000000 0001N\r
 44.29527778  001.74888889 NARAK\r
-33.94611111  151.17722222 BOREE\r
99\r
";

const FIX_1101: &str = "I
1101 Version - data cycle 1901, build 20181230, metadata FixXP1101. Copyright (c) 2018 Someone

 44.295277778    1.748888889  NARAK ENRT LF 2118994
 44.000000000    1.500000000  FISTO ENRT LF 2118994
 43.500000000    1.200000000  BO501 LFBO LF 2105409
 43.900000000    1.600000000  FISTO LFBO LF 2105409
 45.000000000    2.000000000  KEPER ENRT LF 2118994 KEPER POINT
99
";

// format 810 (as in traffic), no header
const NAV_810: &str = "2  52.22061667  004.55760000 -00011  388 025    0.0 CH   SCHIPHOL AMSTERDAM NDB\r
3  43.68083333  001.30980556 000574 11770 130    0.0 TOU  TOULOUSE BLAGNAC VOR-DME\r
3  48.29990000 -124.62704167 001652 11220 130   22.0 TOU  TATOOSH NEAH BAY VORTAC\r
4  50.04681111  008.30977222 000454 10850 018     253.298 ITOU ETOU 25  ILS-cat-I\r
6  50.05093056  008.33580833 00454 10850 010 300253.298 ITOU ETOU 25  GS\r
7  50.00000000  008.20000000 000400     0   0     253.298 ----  ETOU 25  OM\r
12  43.68083333  001.30980556 000574 11770 130    0.0 TOU  TOULOUSE BLAGNAC VOR-DME\r
13  11.54922222  043.15486111 000040 11460 130    0.0 ABI  DJIBOUTI TACAN\r
13  54.37861111 -116.75194444 0-0010 11000 040    0.0 5F   FOX CREEK DME\r
99\r
";

const NAV_1100: &str = "I
1100 Version - data cycle 1901, build 20181230, metadata NavXP1100. Copyright (c) 2018 Someone

 2  43.500000000    1.000000000      500      415    50      0.000  TS ENRT LF TOULOUSE NDB
 3  43.680833333    1.309805556      574    11770   130     -0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME
12  43.680833333    1.309805556      574    11770   130      0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME
 3  48.299900000 -124.627041667     1652    11220   130     22.000  TOU ENRT K1 TATOOSH (NEAH BAY) VORTAC
 4  43.620000000    1.360000000      499    10990    18    142.100  TBN LFBO LF 14R ILS-cat-I
14  43.620000000    1.360000000      499    61010     0    142.100  R14R LFBO LF W1 LP
99
";

const AWY_TRAFFIC: &str = "A1 001 HCE 33.114350 139.788483\r
A1 002 KARTA 33.193211 138.972397\r
UN869 001 TOU 43.680833 1.309806\r
UN869 002 NARAK 44.295278 1.748889\r
UN869 003 NA -18.042306 178.561944\r
";

const AWY_1100: &str = "I
1100 Version - data cycle 1901, build 20181230, metadata AwyXP1100. Copyright (c) 2018 Someone

FISTO LF 11 NARAK LF 11 N 2 195 460 UN869
  TOU LF  3 FISTO LF 11 N 2 195 460 UN869-UN871
  TOU LF  3 FISTO LF 11 N 1  50 195 UN869
NARAK LF 11 KEPER LF 11 F 2 195 460 UN869
   TS LF  2 NARAK LF 11 B 1  50 195 B12
   TS LF  2 UNKNW LF 11 B 1  50 195 B13
99
";

#[test]
fn headers() {
    let fix = header(FIX_1101);
    assert_eq!(fix.version, Some(1101));
    assert_eq!(fix.airac.as_deref(), Some("1901"));
    assert_eq!(header(NAV_810), Header::default());
    let old = header("I\n810 Version - DAFIF data cycle 2006.08, build 20060801\n");
    assert_eq!((old.version, old.airac), (Some(810), None));
}

#[test]
fn fixes() {
    let fixes = parse_fixes(FIX_600);
    let idents: Vec<_> = fixes.iter().map(|f| f.ident.as_str()).collect();
    assert_eq!(idents, ["0000E", "0001N", "NARAK", "BOREE"]);
    assert_eq!((fixes[3].latitude, fixes[3].longitude), (-33.94611111, 151.17722222));
    assert_eq!(fixes[2].region, None);

    let fixes = parse_fixes(FIX_1101);
    assert_eq!(fixes.len(), 5);
    let narak = fixes[0].record();
    assert_eq!((narak.code.as_str(), narak.kind.as_str()), ("NARAK", "fix"));
    assert_eq!(narak.region.as_deref(), Some("LF"));
    assert_eq!(narak.r#type, Some(PointType::Fix));
    assert_eq!(narak.source, "xplane");
    assert_eq!(fixes[2].terminal.as_deref(), Some("LFBO"));
    assert_eq!(fixes[4].name.as_deref(), Some("KEPER POINT"));
}

#[test]
fn navaids_810() {
    let navaids = parse_navaids(NAV_810);
    let types: Vec<_> = navaids.iter().map(|n| (n.ident.as_str(), n.type_name())).collect();
    assert_eq!(
        types,
        [
            ("CH", "NDB"),
            ("TOU", "VOR"),
            ("TOU", "VOR"),
            ("ITOU", "ILS"),
            ("ITOU", "GS"),
            ("----", "OM"),
            ("TOU", "DME"),
            ("ABI", "TACAN"),
            ("5F", "DME"),
        ]
    );
    let ndb = &navaids[0];
    assert_eq!((ndb.frequency, ndb.elevation), (388., -11.));
    let tou = &navaids[1];
    assert_eq!((tou.frequency, tou.range, tou.elevation), (117.7, 130., 574.));
    assert_eq!(tou.name, "TOULOUSE BLAGNAC VOR-DME");
    assert_eq!(navaids[2].variation, 22.);
    // the spaces within the rest of the line are kept
    assert_eq!(navaids[3].name, "ETOU 25  ILS-cat-I");
    assert_eq!(navaids[4].variation, 300253.298);
    assert_eq!(navaids[8].elevation, -10.);

    let record = tou.record();
    assert_eq!((record.code.as_str(), record.kind.as_str()), ("TOU", "navaid"));
    assert_eq!(record.r#type, Some(PointType::Vor));
    assert_eq!(record.frequency, Some(117.7));
    assert_eq!(record.name.as_deref(), Some("TOULOUSE BLAGNAC VOR-DME"));
    // a DME: the paired frequency and its channel
    let dme = navaids[6].record();
    assert_eq!(
        (dme.r#type, dme.channel.as_deref()),
        (Some(PointType::Dme), Some("124X"))
    );
    // a marker: no frequency
    assert_eq!(navaids[5].record().frequency, None);
    assert_eq!(ndb.record().frequency, Some(388.));
}

#[test]
fn navaids_1100() {
    let navaids = parse_navaids(NAV_1100);
    // the GLS (14) is not read
    assert_eq!(navaids.len(), 5);
    let tou = &navaids[1];
    assert_eq!((tou.ident.as_str(), tou.type_name()), ("TOU", "VOR"));
    assert_eq!(tou.frequency, 117.7);
    assert_eq!(
        (tou.terminal.as_deref(), tou.region.as_deref()),
        (Some("ENRT"), Some("LF"))
    );
    assert_eq!(tou.name, "TOULOUSE BLAGNAC VOR/DME");
    assert_eq!(navaids[3].name, "TATOOSH (NEAH BAY) VORTAC");
    let ils = &navaids[4];
    assert_eq!((ils.type_name(), ils.terminal.as_deref()), ("ILS", Some("LFBO")));
    assert_eq!(ils.name, "14R ILS-cat-I");
    assert_eq!(ils.record().r#type, Some(PointType::Ils));
    assert_eq!(navaids[0].record().region.as_deref(), Some("LF"));
}

fn codes(airway: &AirwayRecord) -> Vec<&str> {
    airway.points.iter().map(|p| p.code.as_str()).collect()
}

#[test]
fn airways_of_traffic() {
    let navaids = parse_navaids(NAV_810);
    let airways = parse_airways(AWY_TRAFFIC, &[], &navaids);
    assert_eq!(airways.len(), 2);
    assert_eq!(
        (airways[0].name.as_str(), codes(&airways[0])),
        ("A1", vec!["HCE", "KARTA"])
    );
    let un869 = &airways[1];
    assert_eq!(codes(un869), ["TOU", "NARAK", "NA"]);
    let kinds: Vec<_> = un869.points.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, ["navaid", "fix", "fix"]);
    assert_eq!(un869.points[1].latitude, 44.295278);
    assert_eq!(un869.source, "xplane");
}

#[test]
fn airways_1100() {
    let data = XPlaneNavdata::from_texts(Some(FIX_1101), Some(NAV_1100), Some(AWY_1100));
    assert_eq!(data.airac.as_deref(), Some("1901"));
    let names: Vec<_> = data.airways.iter().map(|a| a.name.as_str()).collect();
    // B13: a point unknown, no segment
    assert_eq!(names, ["UN869", "UN871", "B12"]);
    let un869 = &data.airways[0];
    // the segments chained, the low and high ones once
    assert_eq!(codes(un869), ["TOU", "FISTO", "NARAK", "KEPER"]);
    // the enroute FISTO, not the terminal one
    assert_eq!(un869.points[1].latitude, 44.0);
    assert_eq!(un869.points[0].kind, "navaid");
    // the VOR TOU of France, not the one of the United States
    assert_eq!(un869.points[0].latitude, 43.680833333);
    assert_eq!(codes(&data.airways[1]), ["TOU", "FISTO"]);
    assert_eq!(codes(&data.airways[2]), ["TS", "NARAK"]);

    let records = data.records();
    assert_eq!(records.navaids.len(), 10);
    assert_eq!(records.navaids.iter().filter(|n| n.kind == "fix").count(), 5);
    assert_eq!(records.airways.len(), 3);
}

#[test]
fn folder() {
    let folder = std::env::temp_dir().join(format!("thrust-xplane-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert!(XPlaneNavdata::open(&folder).is_err());
    std::fs::write(folder.join(FIX_FILE), FIX_600).unwrap();
    std::fs::write(folder.join(NAV_FILE), NAV_810).unwrap();
    let data = XPlaneNavdata::open(&folder).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!((data.fixes.len(), data.navaids.len(), data.airways.len()), (4, 9, 0));
    assert_eq!(data.airac, None);
}

#[test]
fn zip_archive() {
    use std::io::Write;
    let folder = std::env::temp_dir().join(format!("thrust-xplane-zip-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("xplane11_native_1901.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [
        ("cycle_info.txt", "AIRAC cycle    : 1901"),
        ("1901/earth_fix.dat", FIX_1101),
        ("1901/earth_nav.dat", NAV_1100),
        ("1901/earth_awy.dat", AWY_1100),
        ("1901/CIFP/earth_nav.dat", ""),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let data = XPlaneNavdata::open(&path).unwrap();
    let empty = folder.join("empty.zip");
    zip::ZipWriter::new(std::fs::File::create(&empty).unwrap())
        .finish()
        .unwrap();
    let missing = XPlaneNavdata::open(&empty);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(missing.is_err());
    assert_eq!(data.airac.as_deref(), Some("1901"));
    assert_eq!((data.fixes.len(), data.navaids.len(), data.airways.len()), (5, 5, 3));
}

/// A line of a file of procedures (XP-CIFP1101): the fields of a leg, the
/// others blank.
fn cifp_leg(row: &str, fields: [&str; 9], altitude: &str) -> String {
    let [seq, route_type, procedure, transition, fix, region, section, subsection, path] = fields;
    let (description, alt) = match altitude {
        "" => ("E   ", " ,     ".to_string()),
        a => ("E   ", format!("+,{a}")),
    };
    format!(
        "{row}:{seq},{route_type},{procedure},{transition},{fix},{region},{section},{subsection},{description}, ,   ,{path}, , , , , ,      ,    ,    ,    ,    ,{alt},     ,     , ,   ,    ,   , , , , , , , , ;"
    )
}

#[test]
fn procedures() {
    let mut data = XPlaneNavdata::from_texts(Some(FIX_1101), Some(NAV_1100), None);
    assert!(data.procedures("LFBO").unwrap().is_empty());
    let text = [
        cifp_leg(
            "SID",
            ["010", "2", "NARA1A", "RW14B", " ", " ", " ", " ", "CA"],
            "02500",
        ),
        cifp_leg(
            "SID",
            ["020", "2", "NARA1A", "RW14B", "FISTO", "LF", "P", "C", "TF"],
            "",
        ),
        cifp_leg("SID", ["030", "2", "NARA1A", "RW14B", "TOU", "LF", "D", " ", "TF"], ""),
        cifp_leg(
            "SID",
            ["040", "2", "NARA1A", "RW14B", "NARAK", "LF", "E", "A", "TF"],
            "06000",
        ),
        cifp_leg(
            "SID",
            ["010", "3", "NARA1A", "KEPER", "NARAK", "LF", "E", "A", "IF"],
            "",
        ),
        cifp_leg(
            "SID",
            ["020", "3", "NARA1A", "KEPER", "KEPER", "LF", "E", "A", "TF"],
            "",
        ),
        cifp_leg("STAR", ["010", "5", "KEPE1B", "ALL", "KEPER", "LF", "E", "A", "IF"], ""),
        cifp_leg("STAR", ["020", "5", "KEPE1B", "ALL", "RW14R", "LF", "P", "G", "TF"], ""),
        cifp_leg("APPCH", ["010", "A", "I14R", "TOU", "TOU", "LF", "D", " ", "IF"], ""),
        cifp_leg("APPCH", ["010", "I", "I14R", " ", "RW14R", "LF", "P", "G", "CF"], ""),
        cifp_leg("APPCH", ["020", "I", "I14R", " ", "LFBO", "LF", "P", "A", "CA"], "").replace("E   ", "  M "),
        "RWY:RW14R,     ,      ,00488, ,TBN ,3,   ;N43380000,E001210000,0000;".to_string(),
        "RWY:RW32L,     ,      ,00497, ,TBS ,1,   ;N43370000,E001220000,0000;".to_string(),
    ]
    .join("\n");
    data.add_cifp("lfbo", &text);
    assert_eq!(data.cifp_airports(), ["LFBO"]);
    let records = data.procedures("LFBO").unwrap();
    let labels: Vec<_> = records.iter().map(|r| r.label()).collect();
    assert_eq!(
        labels,
        [
            "NARAK1A/NARA1A (SID LFBO RWY 14R)",
            "NARAK1A/NARA1A (SID LFBO transition KEPER)",
            "KEPER1B/KEPE1B (STAR LFBO RWY 14R/32L)",
            "I14R (APPROACH LFBO RWY 14R transition TOU)",
            "I14R (APPROACH LFBO RWY 14R)",
        ]
    );
    let sid = &records[0];
    let fixes: Vec<_> = sid
        .legs
        .iter()
        .map(|l| (l.fix.as_deref(), l.fix_kind.as_deref(), l.latitude))
        .collect();
    assert_eq!(
        fixes,
        [
            (None, None, None),
            // the terminal FISTO of LFBO, not the enroute one
            (Some("FISTO"), Some("fix"), Some(43.9)),
            (Some("TOU"), Some("navaid"), Some(43.680833333)),
            (Some("NARAK"), Some("fix"), Some(44.295277778)),
        ]
    );
    assert_eq!(sid.legs[3].altitude.as_ref().unwrap().to_string(), "≥ 6000 ft");
    let star = &records[2];
    assert_eq!(star.legs[1].fix_kind.as_deref(), Some("runway"));
    assert_eq!(star.legs[1].latitude, Some(43. + 38. / 60.));
    // the missed approach, from the airport: at the centroid of the
    // thresholds
    let approach = &records[4];
    let missed: Vec<_> = approach.legs.iter().map(|l| l.missed).collect();
    assert_eq!(missed, [false, true]);
    assert_eq!(approach.legs[1].fix_kind.as_deref(), Some("airport"));
    let (latitude, longitude) = data.airport_position("LFBO").unwrap().unwrap();
    assert_eq!(approach.legs[1].latitude, Some(latitude));
    assert!((latitude - (43. + 37.5 / 60.)).abs() < 1e-9);
    assert!((longitude - (1. + 21.5 / 60.)).abs() < 1e-9);
    // without airport: by the designators of the files
    assert_eq!(data.procedure_airports("NARAK1A").unwrap(), ["LFBO"]);
    assert_eq!(data.procedure_airports("KEPE1B").unwrap(), ["LFBO"]);
    assert!(data.procedure_airports("NARAK2A").unwrap().is_empty());
    assert_eq!(data.procedures_named("NARA1A").unwrap().len(), 5);
    // the routes of field 15: X-Plane as the source of last resort, for
    // what the database does not have
    use crate::data::eurocontrol::database::{AirwayDatabase, Endpoint, RouteFallback};
    use crate::data::field15::Field15Parser;
    let fallback = std::sync::Arc::new(XPlaneFallback::from_data(std::sync::Arc::new(data)));
    let mut database = AirwayDatabase::default();
    database.set_fallback(fallback.clone());
    let origin = Endpoint {
        airport: Some("LFBO"),
        runway: Some("14R"),
    };
    let elements = Field15Parser::parse("NARAK1A NARAK");
    let unresolved = database.unresolved(&elements, &origin, &Endpoint::default());
    assert_eq!(unresolved.points, ["NARAK"]);
    assert_eq!(unresolved.sids, [("NARAK1A".to_string(), Some("LFBO".to_string()))]);
    assert!(database
        .complete_route(&elements, &origin, &Endpoint::default())
        .unwrap());
    // the SID and its transition
    assert_eq!(database.procedure_records().len(), 2);
    let segments = database.enrich_route_at(elements.clone(), origin, Endpoint::default());
    assert_eq!(segments.last().unwrap().end.name().as_deref(), Some("NARAK"));
    // once only
    assert!(!database
        .complete_route(&elements, &origin, &Endpoint::default())
        .unwrap());
    assert_eq!(fallback.stats(), (1, true));
}

#[test]
fn procedures_in_zip() {
    use std::io::Write;
    let folder = std::env::temp_dir().join(format!("thrust-xplane-cifp-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("navdata.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let sid = cifp_leg("SID", ["010", "2", "NARA1A", "ALL", "NARAK", "LF", "E", "A", "IF"], "");
    for (name, text) in [("1901/earth_fix.dat", FIX_1101), ("1901/CIFP/LFBO.dat", sid.as_str())] {
        writer.start_file(name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let data = XPlaneNavdata::open(&path).unwrap();
    assert_eq!(data.cifp_airports(), ["LFBO"]);
    let records = data.procedures("LFBO").unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].legs[0].latitude, Some(44.295277778));
    // read once
    assert!(Arc::ptr_eq(&records, &data.procedures("LFBO").unwrap()));
}
