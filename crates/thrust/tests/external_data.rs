//! Tests on the real data sets, in the folder `AIRAC_DATA` (one sub-folder
//! per source: `faa_arcgis/`, `faa_nasr/`, `eurocontrol_aixm/AIRAC_XXXX/`,
//! `eurocontrol_ddr/`), read from the environment or a `.env` file. A test
//! is skipped when its data is missing; with `AIRAC_TEST_DOWNLOAD=1` (and
//! the feature `net`), the FAA data are downloaded into `AIRAC_DATA` first.

use dotenvy::dotenv;
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use thrust::data::eurocontrol::aixm::airport_heliport::parse_airport_heliport_zip_file;
use thrust::data::eurocontrol::aixm::designated_point::parse_designated_point_zip_file;
use thrust::data::eurocontrol::aixm::navaid::parse_navaid_zip_file;
use thrust::data::eurocontrol::database::{AirwayDatabase, ResolvedRoute};
use thrust::data::eurocontrol::ddr::navpoints::parse_navpoints_path;
use thrust::data::eurocontrol::ddr::routes::parse_routes_path;
use thrust::data::faa::nasr::{parse_field15_data_from_nasr_bytes, NasrFiles};

/// The EUROCONTROL cycle tested (the place names asserted below are
/// checked on it).
const EUROCONTROL_AIRAC: &str = "2413";
/// The DDR data set tested.
const DDR_FILE: &str = "ENV_PostOPS_AIRAC_2111_04NOV2021_With_Airspace_Closure.zip";
/// The NASR cycle downloaded when none is there (`AIRAC_TEST_DOWNLOAD=1`).
#[cfg(feature = "net")]
const NASR_AIRAC: &str = "2508";

/// The sub-folder of a source in `AIRAC_DATA`, if set.
fn airac_data(source: &str) -> Option<PathBuf> {
    let _ = dotenv();
    let root = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty())?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => PathBuf::from(env::var("HOME").ok()?).join(rest),
        None => PathBuf::from(root),
    };
    Some(root.join(source))
}

fn download_allowed() -> bool {
    cfg!(feature = "net") && env::var("AIRAC_TEST_DOWNLOAD").is_ok_and(|v| v == "1")
}

/// The folder of the FAA ArcGIS layers, if its files are there (downloaded
/// first if allowed).
fn arcgis_folder() -> Option<PathBuf> {
    let folder = airac_data("faa_arcgis")?;
    let present = |folder: &Path| {
        [
            "faa_airports.json",
            "faa_designated_points.json",
            "faa_navaid_components.json",
            "faa_ats_routes.json",
        ]
        .iter()
        .all(|name| json_or_zst(&folder.join(name)).metadata().is_ok_and(|m| m.len() > 0))
    };
    if !present(&folder) && download_allowed() {
        #[cfg(feature = "net")]
        thrust::data::faa::arcgis::download_faa_arcgis(&folder).expect("unable to download the FAA ArcGIS layers");
    }
    present(&folder).then_some(folder)
}

/// The latest NASR subscription file (downloaded first if none and allowed).
fn nasr_zip() -> Option<PathBuf> {
    let folder = airac_data("faa_nasr")?;
    let latest = NasrFiles::open(&folder).ok().and_then(|files| files.latest().ok());
    if latest.is_none() && download_allowed() {
        #[cfg(feature = "net")]
        return Some(thrust::data::faa::nasr::download_nasr(&folder, NASR_AIRAC).expect("unable to download NASR"));
    }
    latest
}

/// The file, or the same compressed with Zstandard (`.json.zst`).
fn json_or_zst(path: &Path) -> PathBuf {
    let compressed = PathBuf::from(format!("{}.zst", path.display()));
    if compressed.exists() {
        compressed
    } else {
        path.to_path_buf()
    }
}

fn read_features(path: &Path) -> Vec<Value> {
    let path = json_or_zst(path);
    let bytes = fs::read(&path).expect("unable to read json");
    let text = if path.extension().is_some_and(|e| e == "zst") {
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(&bytes[..]).expect("invalid zst");
        let mut text = Vec::new();
        std::io::Read::read_to_end(&mut decoder, &mut text).expect("invalid zst");
        text
    } else {
        bytes
    };
    let payload: Value = serde_json::from_slice(&text).expect("invalid json");
    payload
        .get("features")
        .and_then(Value::as_array)
        .cloned()
        .expect("missing features")
}

#[test]
fn eurocontrol_entities_are_resolvable_when_paths_are_set() {
    let Some(aixm_path) = airac_data("eurocontrol_aixm").map(|p| p.join(format!("AIRAC_{EUROCONTROL_AIRAC}"))) else {
        return;
    };
    if !aixm_path.exists() {
        return;
    }

    let airports = parse_airport_heliport_zip_file(aixm_path.join("AirportHeliport.BASELINE.zip"))
        .expect("unable to parse AIXM airports");
    let airport_codes = airports.values().map(|a| a.icao.to_uppercase()).collect::<HashSet<_>>();
    for code in ["EHAM", "LSZH", "LFCL", "LFCX"] {
        assert!(airport_codes.contains(code), "missing AIXM airport {code}");
    }
    assert!(
        airports
            .values()
            .any(|a| a.icao.eq_ignore_ascii_case("EHAM") && a.name.to_uppercase().contains("SCHIPHOL")),
        "EHAM airport name does not include SCHIPHOL"
    );
    assert!(
        airports
            .values()
            .any(|a| a.icao.eq_ignore_ascii_case("LSZH") && a.name.to_uppercase().contains("ZURICH")),
        "LSZH airport name does not include ZURICH"
    );

    let fixes = parse_designated_point_zip_file(aixm_path.join("DesignatedPoint.BASELINE.zip"))
        .expect("unable to parse AIXM fixes");
    let fix_codes = fixes
        .values()
        .map(|p| p.designator.to_uppercase())
        .collect::<HashSet<_>>();
    assert!(fix_codes.contains("NARAK"), "missing AIXM fix NARAK");

    let navaids = parse_navaid_zip_file(aixm_path.join("Navaid.BASELINE.zip")).expect("unable to parse AIXM navaids");
    let navaid_codes = navaids
        .values()
        .filter_map(|n| n.name.clone())
        .map(|s| s.to_uppercase())
        .collect::<HashSet<_>>();
    assert!(navaid_codes.contains("GAI"), "missing AIXM navaid GAI");
    assert!(navaid_codes.contains("TOU"), "missing AIXM navaid TOU");

    let db = AirwayDatabase::new(&aixm_path).expect("unable to build AIXM airway db");
    let routes = ResolvedRoute::lookup("UM605", &db);
    assert!(!routes.is_empty(), "missing AIXM route UM605");

    if let Some(ddr_path) = airac_data("eurocontrol_ddr").map(|p| p.join(DDR_FILE)) {
        if ddr_path.exists() {
            let ddr_navpoints = parse_navpoints_path(&ddr_path).expect("unable to parse DDR navpoints");
            let ddr_routes = parse_routes_path(&ddr_path).expect("unable to parse DDR routes");
            assert!(
                ddr_navpoints.iter().any(|p| p.name.eq_ignore_ascii_case("NARAK")),
                "missing DDR navpoint NARAK"
            );
            assert!(
                ddr_routes.iter().any(|r| r.route.eq_ignore_ascii_case("UM605")),
                "missing DDR route UM605"
            );
        }
    }
}

#[test]
fn faa_arcgis_entities_are_present() {
    let Some(root) = arcgis_folder() else {
        return;
    };
    let features = read_features(&root.join("faa_airports.json"));
    let airport_codes = features
        .iter()
        .filter_map(|f| f.get("properties"))
        .filter_map(|p| p.get("ICAO_ID").or_else(|| p.get("IDENT")))
        .filter_map(Value::as_str)
        .map(|s| s.to_uppercase())
        .collect::<HashSet<_>>();
    for code in ["KLAX", "KATL", "KJFK", "KORD", "CYVR", "CYUL"] {
        assert!(airport_codes.contains(code), "missing FAA airport {code}");
    }

    let designated_points = read_features(&root.join("faa_designated_points.json"));
    assert!(
        designated_points
            .iter()
            .filter_map(|f| f.get("properties"))
            .any(|p| p.get("IDENT").and_then(Value::as_str) == Some("BASYE")),
        "missing FAA fix BASYE"
    );

    let navaids = read_features(&root.join("faa_navaid_components.json"));
    assert!(
        navaids
            .iter()
            .filter_map(|f| f.get("properties"))
            .any(|p| p.get("IDENT").and_then(Value::as_str) == Some("BAF")),
        "missing FAA navaid BAF"
    );
    assert!(
        navaids.iter().any(|f| {
            f.get("properties").and_then(|p| p.get("IDENT")).and_then(Value::as_str) == Some("BAF")
                && f.get("properties")
                    .and_then(|p| p.get("NAME"))
                    .and_then(Value::as_str)
                    .map(|s| s.to_uppercase().contains("BARNES"))
                    .unwrap_or(false)
        }),
        "missing FAA navaid BAF with expected name"
    );

    let routes = read_features(&root.join("faa_ats_routes.json"));
    assert!(
        routes
            .iter()
            .filter_map(|f| f.get("properties"))
            .any(|p| p.get("IDENT").and_then(Value::as_str) == Some("J48")),
        "missing FAA route J48"
    );
}

#[test]
fn faa_nasr_entities_are_present() {
    let Some(nasr_zip) = nasr_zip() else {
        return;
    };
    let bytes = fs::read(nasr_zip).expect("unable to read NASR zip bytes");
    let parsed = parse_field15_data_from_nasr_bytes(&bytes).expect("unable to parse NASR field15 data");

    let airport_codes = parsed
        .points
        .iter()
        .filter(|p| p.kind == "AIRPORT")
        .map(|p| p.identifier.to_uppercase())
        .collect::<HashSet<_>>();
    for code in ["KLAX", "KATL", "KJFK", "KORD"] {
        assert!(airport_codes.contains(code), "missing NASR airport {code}");
    }
    assert!(
        parsed.points.iter().any(|p| {
            p.kind == "AIRPORT"
                && p.identifier.eq_ignore_ascii_case("KLAX")
                && p.name
                    .as_deref()
                    .map(|name| name.to_uppercase().contains("LOS ANGELES"))
                    .unwrap_or(false)
        }),
        "missing NASR KLAX airport with expected name"
    );

    assert!(
        parsed
            .points
            .iter()
            .any(|p| p.kind == "FIX" && p.identifier.eq_ignore_ascii_case("BASYE")),
        "missing NASR fix BASYE"
    );

    assert!(
        parsed.points.iter().any(|p| {
            p.kind == "NAVAID"
                && p.identifier.to_uppercase().starts_with("BAF:")
                && p.name
                    .as_deref()
                    .map(|name| name.to_uppercase().contains("BARNES"))
                    .unwrap_or(false)
                && p.point_type.as_deref().unwrap_or("").to_uppercase().contains("VOR")
        }),
        "missing NASR navaid BAF VOR/DME"
    );

    // KLAX coordinates (NASR 2026-03-19 ground truth)
    let klax = parsed
        .points
        .iter()
        .find(|p| p.kind == "AIRPORT" && p.identifier.eq_ignore_ascii_case("KLAX"))
        .expect("missing NASR KLAX airport");
    assert!(
        (klax.latitude - 33.94249638_f64).abs() < 1e-4,
        "KLAX lat off: {}",
        klax.latitude
    );
    assert!(
        (klax.longitude - (-118.40804861_f64)).abs() < 1e-4,
        "KLAX lon off: {}",
        klax.longitude
    );

    // BASYE fix coordinates (NASR 2026-03-19 ground truth)
    let basye = parsed
        .points
        .iter()
        .find(|p| p.kind == "FIX" && p.identifier.eq_ignore_ascii_case("BASYE"))
        .expect("missing NASR fix BASYE");
    assert!(
        (basye.latitude - 41.34372222_f64).abs() < 1e-4,
        "BASYE lat off: {}",
        basye.latitude
    );
    assert!(
        (basye.longitude - (-73.79860833_f64)).abs() < 1e-4,
        "BASYE lon off: {}",
        basye.longitude
    );

    // BAF VORTAC coordinates, name, and point_type (NASR 2026-03-19 ground truth)
    let baf = parsed
        .points
        .iter()
        .find(|p| {
            p.kind == "NAVAID"
                && p.identifier.to_uppercase().starts_with("BAF:")
                && p.point_type.as_deref().unwrap_or("").to_uppercase().contains("VOR")
        })
        .expect("missing NASR navaid BAF VORTAC");
    assert!(
        baf.name
            .as_deref()
            .map(|n| n.to_uppercase().contains("BARNES"))
            .unwrap_or(false),
        "BAF name should contain BARNES, got {:?}",
        baf.name
    );
    assert!(
        (baf.latitude - 42.16195908_f64).abs() < 1e-4,
        "BAF lat off: {}",
        baf.latitude
    );
    assert!(
        (baf.longitude - (-72.7161995_f64)).abs() < 1e-4,
        "BAF lon off: {}",
        baf.longitude
    );

    // J48 airway — collect and order the segment chain, then verify waypoint sequence
    // and LANNA fix coordinates.
    {
        let mut j48_segs: Vec<_> = parsed
            .airways
            .iter()
            .filter(|a| a.airway_name.eq_ignore_ascii_case("J48"))
            .collect();
        assert!(!j48_segs.is_empty(), "missing NASR route J48");

        // Sort segments by chaining: find the segment whose from_point is not any
        // other segment's to_point (= the first segment), then follow the chain.
        j48_segs.sort_by_key(|s| s.airway_id.clone());
        let ordered = chain_airway_segments(&j48_segs);
        assert_eq!(
            ordered,
            vec!["LANNA", "PTW", "BYRDD", "HAAGN", "PENSY", "EMI", "CSN", "MOL"],
            "J48 waypoint sequence mismatch"
        );

        // LANNA fix coordinates
        let lanna = parsed
            .points
            .iter()
            .find(|p| p.identifier.eq_ignore_ascii_case("LANNA"))
            .expect("missing NASR fix LANNA");
        assert!(
            (lanna.latitude - 40.55974166_f64).abs() < 1e-4,
            "LANNA lat off: {}",
            lanna.latitude
        );
        assert!(
            (lanna.longitude - (-75.027725_f64)).abs() < 1e-4,
            "LANNA lon off: {}",
            lanna.longitude
        );
    }

    // Q448 airway — waypoint sequence and BASYE coordinate within the airway.
    // Note: in the raw AWY_BASE.csv, Q-routes have AWY_DESIGNATION="RN", so
    // build_airway_name("RN", "Q448") produces "RNQ448".  The WASM NasrResolver
    // re-maps "Q448" → "RNQ448" transparently; in the Rust layer we use the raw name.
    {
        let mut q448_segs: Vec<_> = parsed
            .airways
            .iter()
            .filter(|a| a.airway_name.eq_ignore_ascii_case("RNQ448"))
            .collect();
        assert!(!q448_segs.is_empty(), "missing NASR route RNQ448 (Q448 RNAV route)");

        q448_segs.sort_by_key(|s| s.airway_id.clone());
        let ordered = chain_airway_segments(&q448_segs);
        assert_eq!(
            ordered,
            vec!["PTW", "LANNA", "DBABE", "BASYE", "TRIBS", "BIGGO", "BAF"],
            "Q448 waypoint sequence mismatch"
        );

        // BASYE is the 4th waypoint (index 3) — its coordinates come from the points vec
        let basye_in_q448 = parsed
            .points
            .iter()
            .find(|p| p.kind == "FIX" && p.identifier.eq_ignore_ascii_case("BASYE"))
            .expect("missing NASR fix BASYE for Q448 coordinate check");
        assert!(
            (basye_in_q448.latitude - 41.34372222_f64).abs() < 1e-4,
            "BASYE lat in Q448 context off: {}",
            basye_in_q448.latitude
        );
        assert!(
            (basye_in_q448.longitude - (-73.79860833_f64)).abs() < 1e-4,
            "BASYE lon in Q448 context off: {}",
            basye_in_q448.longitude
        );
    }
}

/// Reconstruct an ordered waypoint list from a slice of airway segments.
///
/// The segments are stored as directed `from_point → to_point` pairs (already
/// sorted by `airway_id` before calling this function).  We find the unique
/// starting point (one whose code never appears as a `to_point`) and then walk
/// the chain.  If the chain is unexpectedly disconnected the function returns
/// whatever it managed to collect.
fn chain_airway_segments(segs: &[&thrust::data::faa::nasr::NasrAirwaySegment]) -> Vec<String> {
    use std::collections::HashMap;

    if segs.is_empty() {
        return vec![];
    }

    // Build a from_point → to_point map and find the entry point.
    let to_points: HashSet<_> = segs.iter().map(|s| s.to_point.as_str()).collect();
    let start: &thrust::data::faa::nasr::NasrAirwaySegment = segs
        .iter()
        .find(|s| !to_points.contains(s.from_point.as_str()))
        .copied()
        .unwrap_or(segs[0]);

    let next: HashMap<&str, &str> = segs
        .iter()
        .map(|s| (s.from_point.as_str(), s.to_point.as_str()))
        .collect();

    let mut result = vec![start.from_point.clone()];
    let mut current = start.from_point.as_str();
    for _ in 0..segs.len() {
        match next.get(current) {
            Some(&nxt) => {
                result.push(nxt.to_string());
                current = nxt;
            }
            None => break,
        }
    }
    result
}
