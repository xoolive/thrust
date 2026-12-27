//! The navaids of the real data sets (type, frequency, channel, status),
//! in the folder `AIRAC_DATA` (from the environment or a `.env` file); a
//! test is skipped when its data is missing:
//!
//! - `sia_france/<date>/*.zip` (an export of the SIA): CGN, PGS;
//! - `aiploader/asia/japan/<date>.tar.zst`: AKE;
//! - `eaipchina/CN_AIP-DS_*.zip`: a VOR/DME of China;
//! - `faa_nasr/28DaySubscription_Effective_*.zip`: SEA, LAX;
//! - `faa_arcgis/faa_navaid_components.json(.zst)`: SEA (positions in DMS);
//! - `eurocontrol_ddr/ENV_PostOPS_AIRAC_2111_*.zip`: the collapsed sectors;
//! - `xplane/xplane11_native_1901.zip` (X-Plane 11, AIRAC 1901): TOU, UN869.

use dotenvy::dotenv;
use std::env;
use std::path::PathBuf;

use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::navaid::{NavpointRecord, PointType};

fn airac_data(source: &str) -> Option<PathBuf> {
    let _ = dotenv();
    let root = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty())?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => PathBuf::from(env::var("HOME").ok()?).join(rest),
        None => PathBuf::from(root),
    };
    // the AIXM data of France and China, now under `other_aixm`, else
    // under their former names
    let moved = match source {
        "sia_france" => Some("other_aixm/france"),
        "eaipchina" => Some("other_aixm/china"),
        _ => None,
    };
    moved
        .into_iter()
        .chain([source])
        .map(|s| root.join(s))
        .find(|p| p.exists())
}

fn find<'a>(points: &'a [NavpointRecord], code: &str, kind: PointType) -> &'a NavpointRecord {
    points
        .iter()
        .find(|p| p.code == code && p.r#type.as_ref() == Some(&kind))
        .unwrap_or_else(|| {
            let found: Vec<_> = points.iter().filter(|p| p.code == code).collect();
            panic!("no {kind} {code}: {found:#?}")
        })
}

fn close(value: Option<f64>, expected: f64) -> bool {
    value.is_some_and(|v| (v - expected).abs() < 1e-6)
}

#[test]
fn sia_france_dme() {
    let Some(folder) = airac_data("sia_france") else {
        return;
    };
    let edition = thrust::data::sia_france::open(&folder, None)
        .and_then(|export| export.edition())
        .expect("unable to read the export of the SIA");
    let points = thrust::data::records::edition_records(&[&edition], "sia_france").navaids;
    let cgn = find(&points, "CGN", PointType::Dme);
    assert_eq!(cgn.channel.as_deref(), Some("82Y"), "{cgn:?}");
    assert!(close(cgn.frequency, 113.55), "{cgn:?}");
    let pgs = find(&points, "PGS", PointType::Dme);
    assert_eq!(pgs.channel.as_deref(), Some("117Y"), "{pgs:?}");
    assert!(close(pgs.frequency, 117.05), "{pgs:?}");
}

#[test]
fn aiploader_japan_vor_dme() {
    let Some(root) = airac_data("aiploader") else {
        return;
    };
    if !thrust::data::aiploader::editions(&root).contains_key("japan") {
        return;
    }
    let editions = thrust::data::aiploader::at_country(&root, None, Some("japan")).expect("aiploader");
    let editions: Vec<_> = editions.iter().collect();
    let points = thrust::data::records::edition_records(&editions, "aiploader").navaids;
    let ake = find(&points, "AKE", PointType::VorDme);
    assert!(close(ake.frequency, 113.45), "{ake:?}");
    assert_eq!(ake.channel.as_deref(), Some("81Y"), "{ake:?}");
    assert_eq!(ake.name.as_deref(), Some("AMAKUSA"), "{ake:?}");
}

#[test]
fn eaipchina_vor_dme() {
    let Some(folder) = airac_data("eaipchina") else {
        return;
    };
    let source = thrust::data::core::aixm51::open(&folder, None).expect("eaipchina");
    let dataset = thrust::data::core::aixm51::dataset::parse_aixm_dataset(source.as_ref()).expect("dataset");
    let vor_dmes: Vec<_> = dataset
        .navaids
        .iter()
        .filter(|p| p.r#type == Some(PointType::VorDme))
        .collect();
    assert!(vor_dmes.len() > 100, "{} VOR/DME", vor_dmes.len());
    // the channel of each VOR/DME is the one of its frequency
    let paired = vor_dmes
        .iter()
        .filter(|p| p.frequency.and_then(thrust::data::navaid::frequency_channel) == p.channel)
        .count();
    assert!(paired * 10 >= vor_dmes.len() * 9, "{paired} of {}", vor_dmes.len());
    let pek = find(&dataset.navaids, "PEK", PointType::VorDme);
    assert!(close(pek.frequency, 114.7), "{pek:?}");
    assert_eq!(pek.channel.as_deref(), Some("94X"), "{pek:?}");
}

#[test]
fn nasr_vortac() {
    let Some(folder) = airac_data("faa_nasr") else {
        return;
    };
    let Ok(zip) = thrust::data::faa::nasr::NasrFiles::open(&folder).and_then(|f| f.latest()) else {
        return;
    };
    let data = thrust::data::faa::nasr::parse_field15_data_from_nasr_zip(zip).expect("nasr");
    let points = thrust::data::faa::nasr::nasr_navpoints(&data.points);
    let sea = find(&points, "SEA", PointType::Vortac);
    assert!(close(sea.frequency, 116.8), "{sea:?}");
    assert_eq!(sea.channel.as_deref(), Some("115X"), "{sea:?}");
    assert_eq!(sea.in_service, Some(true), "{sea:?}");
    let lax = find(&points, "LAX", PointType::Vortac);
    assert!(close(lax.frequency, 113.6), "{lax:?}");
    assert_eq!(lax.channel.as_deref(), Some("83X"), "{lax:?}");
}

#[test]
fn faa_arcgis_vortac() {
    let Some(folder) = airac_data("faa_arcgis") else {
        return;
    };
    let name = "faa_navaid_components.json";
    if !folder.join(name).exists() && !folder.join(format!("{name}.zst")).exists() {
        return;
    }
    let data = thrust::data::faa::arcgis::read_faa_arcgis_folder(&folder).expect("arcgis");
    let features = thrust::data::faa::arcgis::features_values(&data.navaid_components);
    let points = thrust::data::faa::arcgis::arcgis_navpoints(&features);
    let sea = find(&points, "SEA", PointType::Vortac);
    assert!((sea.latitude - 47.435).abs() < 0.01, "{sea:?}");
    assert!((sea.longitude + 122.31).abs() < 0.01, "{sea:?}");
    assert!(close(sea.frequency, 116.8), "{sea:?}");
    assert_eq!(sea.channel.as_deref(), Some("115X"), "{sea:?}");
    assert!(points.iter().all(|p| p.latitude != 0.0 || p.longitude != 0.0));
}

#[test]
fn ddr_collapsed_sectors() {
    let Some(folder) = airac_data("eurocontrol_ddr") else {
        return;
    };
    let zip = folder.join("ENV_PostOPS_AIRAC_2111_04NOV2021_With_Airspace_Closure.zip");
    if !zip.exists() {
        return;
    }
    let files = DdrFiles::from_path(&zip).expect("ddr");
    let sectors = files.sectors().expect("sectors");
    for code in ["EDYYUTAX", "LFBBBDX", "LFBBRL"] {
        let layers: Vec<_> = sectors.iter().filter(|s| s.designator == code).collect();
        assert!(!layers.is_empty(), "no collapsed sector {code}");
        assert!(layers.iter().all(|s| s.coordinates.len() >= 3), "{code}");
    }
}

#[test]
fn xplane_1901() {
    let Some(zip) = airac_data("xplane/xplane11_native_1901.zip") else {
        return;
    };
    let data = thrust::data::xplane::XPlaneNavdata::open(&zip).expect("xplane");
    assert_eq!(data.airac.as_deref(), Some("1901"));
    assert!(data.fixes.len() > 200_000, "{} fixes", data.fixes.len());
    assert!(data.navaids.len() > 20_000, "{} navaids", data.navaids.len());
    assert!(data.airways.len() > 10_000, "{} airways", data.airways.len());
    let points = data.navpoints();
    let tou = points
        .iter()
        .find(|p| p.code == "TOU" && p.region.as_deref() == Some("LF") && p.r#type == Some(PointType::Vor))
        .expect("no VOR TOU in France");
    assert!(close(tou.frequency, 117.7), "{tou:?}");
    assert_eq!(tou.name.as_deref(), Some("TOULOUSE BLAGNAC VOR/DME"));
    assert!(close(tou.elevation, 574.), "{tou:?}");
    assert!(close(tou.range, 130.), "{tou:?}");
    assert!(tou.declination.is_some(), "{tou:?}");
    let dme = points
        .iter()
        .find(|p| p.code == "TOU" && p.region.as_deref() == Some("LF") && p.r#type == Some(PointType::Dme))
        .expect("no DME TOU in France");
    assert_eq!(dme.channel.as_deref(), Some("124X"), "{dme:?}");
    let un869: Vec<&str> = data
        .airways
        .iter()
        .filter(|a| a.name == "UN869")
        .flat_map(|a| a.points.iter().map(|p| p.code.as_str()))
        .collect();
    assert!(un869.contains(&"NARAK") && un869.contains(&"AGN"), "{un869:?}");
    // every point placed
    assert!(data.airways.iter().all(|a| a.points.len() >= 2));
}

/// The SIA first, X-Plane (AIRAC 1901) completing it: CGN keeps the
/// channel and the frequency of the SIA (X-Plane has 115.35), and takes the
/// elevation and the range of X-Plane; the VOR of PGS, withdrawn since,
/// is not brought back by X-Plane.
#[test]
fn sia_france_completed_by_xplane() {
    let (Some(sia), Some(xplane)) = (airac_data("sia_france"), airac_data("xplane/xplane11_native_1901.zip")) else {
        return;
    };
    let mut sources = thrust::data::sources::AiracSources::new();
    sources.set_sia_france(sia);
    sources.set_xplane(xplane);
    let points = sources.navaids(None).expect("navaids");
    let cgn = find(&points, "CGN", PointType::Dme);
    assert_eq!(cgn.source, "sia_france", "{cgn:?}");
    assert_eq!(cgn.channel.as_deref(), Some("82Y"), "{cgn:?}");
    assert!(close(cgn.frequency, 113.55), "{cgn:?}");
    assert!(close(cgn.elevation, 385.), "{cgn:?}");
    assert!(close(cgn.range, 25.), "{cgn:?}");
    // the name of the SIA, not the code of EUROCONTROL
    assert!(cgn.name.as_deref().is_some_and(|n| n != "CGN"), "{cgn:?}");
    let pgs: Vec<_> = points
        .iter()
        .filter(|p| p.code == "PGS" && p.kind == "navaid" && (p.latitude - 49.0).abs() < 0.1)
        .collect();
    assert!(
        !pgs.is_empty() && pgs.iter().all(|p| p.r#type == Some(PointType::Dme)),
        "{pgs:#?}"
    );
}
