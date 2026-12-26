use std::io::Write;

use super::*;
use crate::data::field15::Field15Parser;

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<AIXM-Snapshot origin="Sia-France" version="4.5" effective="2026-11-26T00:00:00.000+01:00">
  <Ase><AseUid mid="1"><codeType>RAS</codeType><codeId>LFBOFS1</codeId></AseUid><txtLocalType>FLIGHT INFORMATION SECTOR</txtLocalType><txtName>TOULOUSE</txtName></Ase>
  <Abd><AbdUid><AseUid mid="1"/></AbdUid><Circle><geoLatCen>433000.00N</geoLatCen><geoLongCen>0013000.00E</geoLongCen><valRadius>10</valRadius><uomRadius>NM</uomRadius></Circle></Abd>
  <Dpn><DpnUid mid="50"><codeId>NARAK</codeId><geoLat>441743.00N</geoLat><geoLong>0014456.00E</geoLong></DpnUid><codeType>ICAO</codeType></Dpn>
  <Dpn><DpnUid mid="52"><codeId>FISTO</codeId><geoLat>450000.00N</geoLat><geoLong>0020000.00E</geoLong></DpnUid><codeType>ICAO</codeType></Dpn>
  <Rte><RteUid mid="70"><txtDesig>UN871</txtDesig></RteUid></Rte>
  <Rsg><RsgUid mid="71"><RteUid mid="70"/><DpnUidSta mid="50"/><DpnUidEnd mid="52"/></RsgUid></Rsg>
</AIXM-Snapshot>"#;

fn zip(xml: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("Lisez_moi.txt", options).unwrap();
    writer.write_all(b"readme").unwrap();
    writer.start_file("AIXM4.5_all_FR_OM_2026-11-26.xml", options).unwrap();
    writer.write_all(xml.as_bytes()).unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn metadata() {
    let m = ExportMetadata::from_file_name("export_xml_bd_sia_2026-11-26-v03.zip");
    assert_eq!(m.date, NaiveDate::from_ymd_opt(2026, 11, 26));
    assert_eq!((m.airac.as_deref(), m.version), (Some("2612"), Some(3)));
    assert!(!ExportMetadata::is_export("AIXM4.5_all_FR_OM_2026-11-26.xml"));
    assert_eq!(kind("RAS", Some("FLIGHT INFORMATION SECTOR")), "SIV");
    assert_eq!(kind("D-OTHER", Some("AER")), "AER");
    assert_eq!(kind("D-OTHER", None), "D-OTHER");
    assert_eq!(kind("CTR", None), "CTR");
}

#[test]
fn exports_in_a_folder() {
    let folder = std::env::temp_dir().join(format!("thrust-sia-france-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("20261126")).unwrap();
    let bytes = zip(XML);
    // two versions of a cycle in its folder, an earlier cycle directly
    for name in [
        "20261126/export_xml_bd_sia_2026-11-26-v03.zip",
        "20261126/export_xml_bd_sia_2026-11-26-v01.zip",
        "export_xml_bd_sia_2026-10-29-v01.zip",
    ] {
        std::fs::write(folder.join(name), &bytes).unwrap();
    }
    std::fs::write(folder.join("notes.txt"), "ignored").unwrap();

    let exports = SiaFranceExports::open(&folder).unwrap();
    assert_eq!(exports.list().len(), 3);
    let day = |d: &str| day_start(NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap());
    let latest = exports.latest().unwrap();
    assert_eq!(latest.metadata.version, Some(3));
    assert_eq!(
        exports.at(day("2026-11-01")).unwrap().metadata.airac.as_deref(),
        Some("2611")
    );
    let before = exports.select(Some(day("2026-01-01"))).unwrap();
    assert!(!before.in_effect);

    let edition = open(&folder, None).unwrap().edition().unwrap();
    assert_eq!(edition.manifest.country, "france");
    assert_eq!(edition.airspaces[0].type_, "SIV");
    assert_eq!(edition.points.len(), 2);

    let database = AirwayDatabase::from_sia_france(&folder, Some(day("2026-12-01"))).unwrap();
    let segments = database.enrich_route(Field15Parser::parse("NARAK UN871 FISTO"));
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].name.as_deref(), Some("UN871"));

    let in_memory = SiaFranceExport::from_bytes("export_xml_bd_sia_2026-11-26-v03.zip", bytes).unwrap();
    assert_eq!(in_memory.edition().unwrap().routes.len(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The export of the SIA in `$AIRAC_DATA/sia_france`, if any.
#[test]
fn export_of_the_sia() {
    let Some(folder) = std::env::var_os("AIRAC_DATA").map(|root| PathBuf::from(root).join("sia_france")) else {
        eprintln!("AIRAC_DATA is not set: skipped");
        return;
    };
    let Ok(export) = SiaFranceExports::open(&folder).and_then(|e| e.latest()) else {
        eprintln!("no export of the SIA in {}: skipped", folder.display());
        return;
    };
    let edition = export.edition().unwrap();
    assert!(edition.airports.len() > 500);
    assert!(edition.routes.len() > 300);
    let narak = edition.points.iter().find(|p| p.ident == "NARAK").expect("NARAK");
    assert!((narak.latitude - 44.2953).abs() < 1e-3 && (narak.longitude - 1.7489).abs() < 1e-3);
    let of = |type_: &str, designator: &str| {
        edition
            .airspaces
            .iter()
            .find(|a| a.type_ == type_ && a.designator.as_deref() == Some(designator))
    };
    let ctr = of("CTR", "LFBO").expect("CTR LFBO");
    assert!(ctr.volumes.iter().all(|v| v.polygon.len() > 3));
    let tma = of("TMA", "LFBO").expect("TMA LFBO");
    assert!(tma.volumes.len() > 1);
    // the airspaces defined by one point
    let points = edition
        .airspaces
        .iter()
        .flat_map(|a| &a.volumes)
        .filter(|v| v.point.is_some())
        .count();
    assert!(points > 1000);
}
