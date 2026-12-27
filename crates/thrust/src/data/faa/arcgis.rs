use crate::error::ThrustError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(all(feature = "net", not(target_arch = "wasm32")))]
const OPENDATA_BASE: &str = "https://opendata.arcgis.com/datasets";

const AIRPORTS_DATASET: &str = "e747ab91a11045e8b3f8a3efd093d3b5_0";
const ATS_ROUTE_DATASET: &str = "acf64966af5f48a1a40fdbcb31238ba7_0";
const DESIGNATED_POINTS_DATASET: &str = "861043a88ff4486c97c3789e7dcdccc6_0";
const NAVAID_COMPONENTS_DATASET: &str = "c9254c171b6741d3a5e494860761443a_0";
const AIRSPACE_BOUNDARY_DATASET: &str = "67885972e4e940b2aa6d74024901c561_0";
const CLASS_AIRSPACE_DATASET: &str = "c6a62360338e408cb1512366ad61559e_0";
const SPECIAL_USE_AIRSPACE_DATASET: &str = "dd0d1b726e504137ab3c41b21835d05b_0";
const ROUTE_AIRSPACE_DATASET: &str = "8bf861bb9b414f4ea9f0ff2ca0f1a851_0";
const PROHIBITED_AIRSPACE_DATASET: &str = "354ee0c77484461198ebf728a2fca50c_0";

/// A GeoJSON feature from FAA's ArcGIS Open Data platform.
///
/// Features represent geographic entities published by the FAA (e.g., ATS routes, airspace boundaries).
/// Each feature contains properties (metadata) and geometry (spatial shape in GeoJSON format).
/// Feature structures vary by dataset; properties are stored as JSON values for flexibility.
///
/// # Fields
/// - `properties`: Metadata fields specific to the feature type (name, identifier, regulations, etc.)
/// - `geometry`: GeoJSON geometry object (Point, LineString, Polygon, or MultiPolygon)
///
/// # Example
/// ```ignore
/// let routes = fetch_faa_ats_routes()?;
/// for route in routes {
///     if let Some(name) = route.properties.get("name") {
///         println!("Route: {}", name);
///     }
/// }
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FaaFeature {
    pub properties: Value,
    pub geometry: Value,
}

/// Complete collection of FAA OpenData from ArcGIS, including routes and airspace.
///
/// This struct aggregates all major FAA navigational and airspace datasets from the ArcGIS Open Data platform,
/// which are sourced from the National Airspace System (NAS) and published by the FAA. Each field contains
/// GeoJSON features for a specific category of navigational or regulatory entity.
///
/// # Fields
/// - `airports`: Airports and heliports
/// - `ats_routes`: Automatic Terminal System (ATS) routes (airways like "J500", "L738")
/// - `designated_points`: Published waypoints and fixes (e.g., "NERTY", "ELCOB")
/// - `navaid_components`: Radio navigation aids (VOR, NDB, etc.)
/// - `airspace_boundary`: Boundaries of Class A–D airspace, TRSAs, MOAs
/// - `class_airspace`: Controlled airspace classification zones
/// - `special_use_airspace`: Military Operations Areas (MOAs), restricted areas, etc.
/// - `route_airspace`: Airspace corridors and flight corridors
/// - `prohibited_airspace`: No-fly zones around sensitive locations
///
/// # Example
/// ```ignore
/// let all_data = read_faa_arcgis_folder("faa_arcgis")?;
/// println!("ATS routes: {}", all_data.ats_routes.len());
/// println!("Designated points: {}", all_data.designated_points.len());
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FaaOpenData {
    pub airports: Vec<FaaFeature>,
    pub ats_routes: Vec<FaaFeature>,
    pub designated_points: Vec<FaaFeature>,
    pub navaid_components: Vec<FaaFeature>,
    pub airspace_boundary: Vec<FaaFeature>,
    pub class_airspace: Vec<FaaFeature>,
    pub special_use_airspace: Vec<FaaFeature>,
    pub route_airspace: Vec<FaaFeature>,
    pub prohibited_airspace: Vec<FaaFeature>,
}

/// The datasets of the FAA ArcGIS Open Data platform: the name of the file
/// written by [`download_faa_arcgis`] (and read by
/// [`read_faa_arcgis_folder`]), and the identifier of the dataset.
pub const ARCGIS_DATASETS: [(&str, &str); 9] = [
    ("faa_airports.json", AIRPORTS_DATASET),
    ("faa_ats_routes.json", ATS_ROUTE_DATASET),
    ("faa_designated_points.json", DESIGNATED_POINTS_DATASET),
    ("faa_navaid_components.json", NAVAID_COMPONENTS_DATASET),
    ("faa_airspace_boundary.json", AIRSPACE_BOUNDARY_DATASET),
    ("faa_class_airspace.json", CLASS_AIRSPACE_DATASET),
    ("faa_special_use_airspace.json", SPECIAL_USE_AIRSPACE_DATASET),
    ("faa_route_airspace.json", ROUTE_AIRSPACE_DATASET),
    ("faa_prohibited_airspace.json", PROHIBITED_AIRSPACE_DATASET),
];

/// The features of a GeoJSON payload.
pub fn geojson_features(payload: &Value) -> Vec<FaaFeature> {
    payload
        .get("features")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .map(|feature| FaaFeature {
                    properties: feature.get("properties").cloned().unwrap_or(Value::Null),
                    geometry: feature.get("geometry").cloned().unwrap_or(Value::Null),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

#[cfg(all(feature = "net", not(target_arch = "wasm32")))]
fn fetch_geojson_bytes(dataset_id: &str) -> Result<Vec<u8>, ThrustError> {
    let url = format!("{OPENDATA_BASE}/{dataset_id}.geojson");
    Ok(reqwest::blocking::get(url)?.error_for_status()?.bytes()?.to_vec())
}

fn fetch_geojson(dataset_id: &str) -> Result<Vec<FaaFeature>, ThrustError> {
    #[cfg(not(all(feature = "net", not(target_arch = "wasm32"))))]
    {
        let _ = dataset_id;
        Err("FAA ArcGIS network fetch is disabled; enable feature 'net'".into())
    }

    #[cfg(all(feature = "net", not(target_arch = "wasm32")))]
    {
        let payload: Value = serde_json::from_slice(&fetch_geojson_bytes(dataset_id)?)?;
        Ok(geojson_features(&payload))
    }
}

/// Downloads the datasets of the FAA ArcGIS Open Data platform into a
/// folder (created if needed), one GeoJSON file each compressed with
/// Zstandard (`faa_airports.json.zst`, see [`ARCGIS_DATASETS`]), replacing
/// the files there (and an uncompressed `.json` of the same dataset);
/// returns their paths. Requires the feature `net`.
pub fn download_faa_arcgis<P: AsRef<std::path::Path>>(folder: P) -> Result<Vec<std::path::PathBuf>, ThrustError> {
    #[cfg(not(all(feature = "net", not(target_arch = "wasm32"))))]
    {
        let _ = folder;
        Err("FAA ArcGIS download is disabled; enable feature 'net'".into())
    }

    #[cfg(all(feature = "net", not(target_arch = "wasm32")))]
    {
        let folder = folder.as_ref();
        std::fs::create_dir_all(folder)?;
        let mut written = Vec::new();
        for (name, dataset) in ARCGIS_DATASETS {
            let bytes = fetch_geojson_bytes(dataset)?;
            let compressed = ruzstd::encoding::compress_to_vec(&bytes[..], ruzstd::encoding::CompressionLevel::Fastest);
            let path = folder.join(format!("{name}.zst"));
            let partial = folder.join(format!("{name}.zst.part"));
            std::fs::write(&partial, &compressed)?;
            std::fs::rename(&partial, &path)?;
            let plain = folder.join(name);
            if plain.exists() {
                std::fs::remove_file(plain)?;
            }
            written.push(path);
        }
        Ok(written)
    }
}

/// Reads one GeoJSON file of a folder written by [`download_faa_arcgis`]
/// (`faa_airports.json`): compressed with Zstandard (`.json.zst`), else as
/// is; `None` if neither is there.
pub fn read_faa_arcgis_file<P: AsRef<std::path::Path>>(folder: P, name: &str) -> Result<Option<Value>, ThrustError> {
    let folder = folder.as_ref();
    let compressed = folder.join(format!("{name}.zst"));
    let path = folder.join(name);
    if compressed.exists() {
        let file = std::io::BufReader::new(std::fs::File::open(&compressed)?);
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(file)
            .map_err(|e| ThrustError::from(format!("{}: {e}", compressed.display())))?;
        // decompressed whole, then parsed: serde_json is much slower
        // through a reader
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut decoder, &mut bytes)?;
        Ok(Some(serde_json::from_slice(&bytes)?))
    } else if path.exists() {
        Ok(Some(serde_json::from_slice(&std::fs::read(path)?)?))
    } else {
        Ok(None)
    }
}

/// Reads the datasets of the FAA ArcGIS Open Data platform written in a
/// folder by [`download_faa_arcgis`] (each file is optional): the file
/// compressed with Zstandard (`faa_airports.json.zst`), else the GeoJSON
/// file itself (`faa_airports.json`).
pub fn read_faa_arcgis_folder<P: AsRef<std::path::Path>>(folder: P) -> Result<FaaOpenData, ThrustError> {
    let folder = folder.as_ref();
    if !folder.is_dir() {
        return Err(ThrustError::FileNotFound(format!(
            "{}: no such folder",
            folder.display()
        )));
    }
    let read = |name: &str| -> Result<Vec<FaaFeature>, ThrustError> {
        Ok(read_faa_arcgis_file(folder, name)?
            .map(|payload| geojson_features(&payload))
            .unwrap_or_default())
    };
    Ok(FaaOpenData {
        airports: read("faa_airports.json")?,
        ats_routes: read("faa_ats_routes.json")?,
        designated_points: read("faa_designated_points.json")?,
        navaid_components: read("faa_navaid_components.json")?,
        airspace_boundary: read("faa_airspace_boundary.json")?,
        class_airspace: read("faa_class_airspace.json")?,
        special_use_airspace: read("faa_special_use_airspace.json")?,
        route_airspace: read("faa_route_airspace.json")?,
        prohibited_airspace: read("faa_prohibited_airspace.json")?,
    })
}

/// Fetches the airports (network, feature `net`).
pub fn fetch_faa_airports() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(AIRPORTS_DATASET)
}

/// Fetches the ATS routes (network, feature `net`).
pub fn fetch_faa_ats_routes() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(ATS_ROUTE_DATASET)
}

/// Fetches the designated points (network, feature `net`).
pub fn fetch_faa_designated_points() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(DESIGNATED_POINTS_DATASET)
}

/// Fetches the navaid components (network, feature `net`).
pub fn fetch_faa_navaid_components() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(NAVAID_COMPONENTS_DATASET)
}

/// Fetches the airspace boundaries (network, feature `net`).
pub fn fetch_faa_airspace_boundary() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(AIRSPACE_BOUNDARY_DATASET)
}

/// Fetches the class airspaces (network, feature `net`).
pub fn fetch_faa_class_airspace() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(CLASS_AIRSPACE_DATASET)
}

/// Fetches the special use airspaces (network, feature `net`).
pub fn fetch_faa_special_use_airspace() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(SPECIAL_USE_AIRSPACE_DATASET)
}

/// Fetches the route airspaces (network, feature `net`).
pub fn fetch_faa_route_airspace() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(ROUTE_AIRSPACE_DATASET)
}

/// Fetches the prohibited airspaces (network, feature `net`).
pub fn fetch_faa_prohibited_airspace() -> Result<Vec<FaaFeature>, ThrustError> {
    fetch_geojson(PROHIBITED_AIRSPACE_DATASET)
}

/// Fetches all the datasets, in memory (network, feature `net`); see
/// [`download_faa_arcgis`] to keep them in a folder.
pub fn fetch_all_faa_open_data() -> Result<FaaOpenData, ThrustError> {
    Ok(FaaOpenData {
        airports: fetch_faa_airports()?,
        ats_routes: fetch_faa_ats_routes()?,
        designated_points: fetch_faa_designated_points()?,
        navaid_components: fetch_faa_navaid_components()?,
        airspace_boundary: fetch_faa_airspace_boundary()?,
        class_airspace: fetch_faa_class_airspace()?,
        special_use_airspace: fetch_faa_special_use_airspace()?,
        route_airspace: fetch_faa_route_airspace()?,
        prohibited_airspace: fetch_faa_prohibited_airspace()?,
    })
}

pub type ArcgisAirportRecord = crate::data::records::AirportRecord;

/// A navigation point of the FAA open data.
pub type ArcgisNavpointRecord = crate::data::navaid::NavpointRecord;

pub type ArcgisAirwayPointRecord = crate::data::records::AirwayPointRecord;

pub type ArcgisAirwayRecord = crate::data::records::AirwayRecord;

pub type ArcgisAirspaceRecord = crate::data::records::AirspaceRecord;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArcgisDataset {
    pub airports: Vec<ArcgisAirportRecord>,
    pub navaids: Vec<ArcgisNavpointRecord>,
    pub airways: Vec<ArcgisAirwayRecord>,
    pub airspaces: Vec<ArcgisAirspaceRecord>,
}

/// The navaids and fixes of features (see [`parse_arcgis_features`]),
/// sorted by code, once each (code, type and position).
pub fn arcgis_navpoints(features: &[Value]) -> Vec<ArcgisNavpointRecord> {
    let (fixes, mut navaids) = arcgis_features_to_navpoints(features);
    navaids.extend(fixes);
    navaids.sort_by(|a, b| a.code.cmp(&b.code).then(a.point_type.cmp(&b.point_type)));
    navaids.dedup_by(|a, b| {
        a.code == b.code && a.point_type == b.point_type && a.latitude == b.latitude && a.longitude == b.longitude
    });
    navaids
}

/// The features of a folder (see [`read_faa_arcgis_folder`]), as GeoJSON
/// features (`properties`, `geometry`).
pub fn features_values(features: &[FaaFeature]) -> Vec<Value> {
    features
        .iter()
        .map(|f| serde_json::json!({"properties": f.properties, "geometry": f.geometry}))
        .collect()
}

pub fn parse_arcgis_features(features: &[Value]) -> ArcgisDataset {
    let airports = arcgis_features_to_airports(features);
    let airspaces = arcgis_features_to_airspaces(features);
    let navaids = arcgis_navpoints(features);
    let airways = arcgis_features_to_airways(features);

    ArcgisDataset {
        airports,
        navaids,
        airways,
        airspaces,
    }
}

#[cfg(test)]
mod airports_tests {
    use super::*;

    #[test]
    fn airports_layer_only() {
        let features = vec![
            serde_json::json!({"properties": {"IDENT": "AK38", "NAME": "Providence Hospital", "SERVCITY": "Anchorage",
                "TYPE_CODE": "HP", "LATITUDE": 61.19, "LONGITUDE": -149.82}}),
            serde_json::json!({"properties": {"IDENT": "BOOCH", "TYPE_CODE": "RPT",
                "LATITUDE": 40.24, "LONGITUDE": -75.27}}),
        ];
        let airports = arcgis_features_to_airports(&features);
        assert_eq!(airports.len(), 1);
        assert_eq!(airports[0].code, "AK38");
        assert_eq!(airports[0].kind.as_deref(), Some("heliport"));
    }
}

fn value_to_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))
}

fn parse_coord(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    if let Some(v) = value.as_f64() {
        return Some(v);
    }
    let s = value.as_str()?.trim();
    let hemi = s.chars().last()?;
    let sign = match hemi {
        'N' | 'E' => 1.0,
        'S' | 'W' => -1.0,
        _ => 1.0,
    };
    let core = s.strip_suffix(hemi).unwrap_or(s);
    let parts: Vec<&str> = core.split('-').collect();
    if parts.len() != 3 {
        return core.parse::<f64>().ok();
    }
    let deg = parts[0].parse::<f64>().ok()?;
    let min = parts[1].parse::<f64>().ok()?;
    let sec = parts[2].parse::<f64>().ok()?;
    Some(sign * (deg + min / 60.0 + sec / 3600.0))
}

/// A limit of the open data of the FAA in flight levels (hundreds of
/// feet): `<PREFIX>_VAL` in the unit of `<PREFIX>_UOM` (`FT`, `FL`; feet
/// when missing), heights above the surface as altitudes; the surface
/// (-9998 for a lower limit) is 0; `UNLTD` (or -9998 for an upper limit)
/// and a limit not given are `None`.
pub fn arcgis_flight_level(properties: &Value, prefix: &str) -> Option<f64> {
    let code = value_to_string(properties.get(format!("{prefix}_CODE").as_str()));
    if code.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("UNLTD")) {
        return None;
    }
    let value = properties.get(format!("{prefix}_VAL").as_str()).and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_i64().map(|n| n as f64))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
    })?;
    if (value + 9998.0).abs() < f64::EPSILON {
        return if prefix == "LOWER" { Some(0.0) } else { None };
    }
    let uom = value_to_string(properties.get(format!("{prefix}_UOM").as_str()));
    match uom.map(|u| u.to_uppercase()).as_deref() {
        Some("FL") => Some(value),
        Some("M") => Some(value / 0.3048 / 100.0),
        _ => Some(value / 100.0),
    }
}

fn value_to_string(v: Option<&Value>) -> Option<String> {
    v.and_then(|x| x.as_str().map(|s| s.to_string()))
}

fn value_to_i64(v: Option<&Value>) -> Option<i64> {
    v.and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|n| n as i64)))
}

fn geometry_to_polygons(geometry: &Value) -> Vec<Vec<(f64, f64)>> {
    let gtype = geometry.get("type").and_then(|v| v.as_str());
    let coords = geometry.get("coordinates");

    match (gtype, coords) {
        (Some("Polygon"), Some(c)) => c
            .as_array()
            .and_then(|rings| rings.first())
            .and_then(|ring| ring.as_array())
            .map(|ring| {
                ring.iter()
                    .filter_map(|pt| {
                        let arr = pt.as_array()?;
                        if arr.len() < 2 {
                            return None;
                        }
                        let lon = arr[0].as_f64()?;
                        let lat = arr[1].as_f64()?;
                        Some((lon, lat))
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .collect(),
        (Some("MultiPolygon"), Some(c)) => c
            .as_array()
            .map(|polys| {
                polys
                    .iter()
                    .filter_map(|poly| {
                        let ring = poly.as_array()?.first()?.as_array()?;
                        Some(
                            ring.iter()
                                .filter_map(|pt| {
                                    let arr = pt.as_array()?;
                                    if arr.len() < 2 {
                                        return None;
                                    }
                                    let lon = arr[0].as_f64()?;
                                    let lat = arr[1].as_f64()?;
                                    Some((lon, lat))
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// The airspaces of features (Polygon and MultiPolygon geometries), with limits
/// in flight levels.
pub fn arcgis_features_to_airspaces(features: &[Value]) -> Vec<ArcgisAirspaceRecord> {
    let mut out = Vec::new();
    for feature in features {
        let properties = feature.get("properties").unwrap_or(&Value::Null);
        let geometry = feature.get("geometry").unwrap_or(&Value::Null);
        let polygons = geometry_to_polygons(geometry);
        if polygons.is_empty() {
            continue;
        }

        let designator = value_to_string(properties.get("IDENT"))
            .or_else(|| value_to_string(properties.get("NAME")))
            .unwrap_or_else(|| "UNKNOWN".to_string());
        let name = value_to_string(properties.get("NAME"));
        let type_ = value_to_string(properties.get("TYPE_CODE"));
        let lower = arcgis_flight_level(properties, "LOWER");
        let upper = arcgis_flight_level(properties, "UPPER");

        for coords in polygons {
            if coords.len() < 3 {
                continue;
            }
            out.push(ArcgisAirspaceRecord {
                designator: designator.clone(),
                name: name.clone(),
                type_: type_.clone(),
                lower,
                upper,
                coordinates: coords,
                source: "faa_arcgis".to_string(),
                ..Default::default()
            });
        }
    }
    out
}

/// The fixes and navaids of the features: a navaid is the components of a
/// navigation system (`NAVSYS_ID`: NAV_TYPE 1 NDB, 2 DME, 3 VOR, 4
/// TACAN), its type made of theirs (`VORTAC`, `VOR/DME`, `NDB/DME`…), its
/// frequency that of the VOR or NDB (else the frequency of the DME or
/// TACAN), its channel that of the DME or TACAN, its hours `WKHR_CODE`;
/// `STATUS` 1 is in service, 0 out of service.
fn arcgis_features_to_navpoints(features: &[Value]) -> (Vec<ArcgisNavpointRecord>, Vec<ArcgisNavpointRecord>) {
    #[derive(Default)]
    struct Components {
        record: Option<ArcgisNavpointRecord>,
        // ndb, dme, vor, tacan
        kinds: [bool; 4],
        frequency: Option<f64>,
        measuring_frequency: Option<f64>,
        channel: Option<String>,
        status: Vec<i64>,
    }
    let mut fixes = Vec::new();
    let mut groups: Vec<(String, Components)> = Vec::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for feature in features {
        let props = feature.get("properties").unwrap_or(&Value::Null);
        let ident = value_to_string(props.get("IDENT")).unwrap_or_default().to_uppercase();
        if ident.is_empty() {
            continue;
        }
        let latitude = parse_coord(props.get("LATITUDE")).unwrap_or(0.0);
        let longitude = parse_coord(props.get("LONGITUDE")).unwrap_or(0.0);

        if props.get("NAV_TYPE").is_some() || props.get("FREQUENCY").is_some() {
            let group_key = value_to_string(props.get("NAVSYS_ID"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ident.clone());
            let i = *index.entry(group_key.clone()).or_insert_with(|| {
                groups.push((group_key, Components::default()));
                groups.len() - 1
            });
            let group = &mut groups[i].1;
            group.record.get_or_insert_with(|| ArcgisNavpointRecord {
                code: ident.clone(),
                identifier: ident,
                kind: "navaid".to_string(),
                name: value_to_string(props.get("NAME")),
                latitude,
                longitude,
                description: value_to_string(props.get("NAME")),
                point_type: value_to_string(props.get("TYPE_CODE")),
                region: value_to_string(props.get("US_AREA")),
                hours: value_to_string(props.get("WKHR_CODE")),
                source: "faa_arcgis".to_string(),
                ..Default::default()
            });
            let frequency = value_to_f64(props.get("FREQUENCY")).filter(|f| *f > 0.);
            let nav_type = value_to_i64(props.get("NAV_TYPE"));
            match nav_type {
                Some(1) | Some(3) => group.frequency = group.frequency.or(frequency),
                _ => group.measuring_frequency = group.measuring_frequency.or(frequency),
            }
            if let Some(kind @ 1..=4) = nav_type {
                group.kinds[kind as usize - 1] = true;
            }
            if group.channel.is_none() {
                group.channel =
                    value_to_string(props.get("CHANNEL")).and_then(|c| crate::data::navaid::parse_channel(&c));
            }
            if let Some(status) = value_to_i64(props.get("STATUS")) {
                group.status.push(status);
            }
        } else {
            fixes.push(
                ArcgisNavpointRecord {
                    code: ident.clone(),
                    identifier: ident.clone(),
                    kind: "fix".to_string(),
                    name: Some(ident),
                    latitude,
                    longitude,
                    description: value_to_string(props.get("REMARKS")),
                    point_type: value_to_string(props.get("TYPE_CODE")).map(|s| s.to_uppercase()),
                    region: value_to_string(props.get("US_AREA")).or_else(|| value_to_string(props.get("STATE"))),
                    source: "faa_arcgis".to_string(),
                    ..Default::default()
                }
                .normalized(),
            );
        }
    }

    let mut navaids: Vec<ArcgisNavpointRecord> = groups
        .into_iter()
        .filter_map(|(_, group)| {
            let mut record = group.record?;
            let [ndb, dme, vor, tacan] = group.kinds;
            let kind = match (ndb, dme, vor, tacan) {
                (_, _, true, true) => Some("VORTAC"),
                (_, true, true, _) => Some("VOR_DME"),
                (_, _, true, _) => Some("VOR"),
                (true, true, _, _) => Some("NDB_DME"),
                (_, _, _, true) => Some("TACAN"),
                (_, true, _, _) => Some("DME"),
                (true, _, _, _) => Some("NDB"),
                _ => None,
            };
            if let Some(kind) = kind {
                record.point_type = Some(kind.to_string());
            }
            record.frequency = group.frequency.or(group.measuring_frequency);
            record.channel = group.channel;
            if !group.status.is_empty() {
                record.in_service = Some(group.status.iter().all(|s| *s == 1));
            }
            Some(record.normalized())
        })
        .collect();
    navaids.sort_by(|a, b| a.code.cmp(&b.code));

    (fixes, navaids)
}

/// The kind of an airport of the FAA (`TYPE_CODE`): AD, HP, SP (seaplane
/// base), GL (gliderport), UL (ultralight), BP (balloonport).
fn airport_kind(code: Option<&str>) -> Option<String> {
    let kind = match code? {
        "AD" => "airport",
        "HP" => "heliport",
        "SP" => "seaplane_base",
        "GL" => "gliderport",
        "UL" => "ultralight",
        "BP" => "balloonport",
        _ => return None,
    };
    Some(kind.to_string())
}

fn arcgis_features_to_airports(features: &[Value]) -> Vec<ArcgisAirportRecord> {
    let mut airports = Vec::new();

    for feature in features {
        let props = feature.get("properties").unwrap_or(&Value::Null);
        // the features of the airports layer only: the designated points
        // (BOOCH) and the navaids have an IDENT and coordinates too
        if props.get("SERVCITY").is_none() && props.get("ICAO_ID").is_none() {
            continue;
        }
        let ident = value_to_string(props.get("IDENT")).unwrap_or_default().to_uppercase();
        let icao = value_to_string(props.get("ICAO_ID")).map(|x| x.to_uppercase());
        if ident.is_empty() && icao.is_none() {
            continue;
        }

        let latitude = parse_coord(props.get("LATITUDE"));
        let longitude = parse_coord(props.get("LONGITUDE"));
        let (latitude, longitude) = match (latitude, longitude) {
            (Some(lat), Some(lon)) => (lat, lon),
            _ => continue,
        };

        let code = if ident.is_empty() {
            icao.clone().unwrap_or_default()
        } else {
            ident.clone()
        };
        if code.is_empty() {
            continue;
        }

        airports.push(ArcgisAirportRecord {
            code,
            iata: if ident.len() == 3 { Some(ident) } else { None },
            icao,
            name: value_to_string(props.get("NAME")),
            latitude,
            longitude,
            region: value_to_string(props.get("STATE")).or_else(|| value_to_string(props.get("US_AREA"))),
            source: "faa_arcgis".to_string(),
            kind: airport_kind(value_to_string(props.get("TYPE_CODE")).as_deref()),
        });
    }

    airports
}

/// The ATS routes of features: their points resolved through the designated
/// points and navaids of the features (`STARTPT_ID`, `ENDPT_ID`).
pub fn arcgis_features_to_airways(features: &[Value]) -> Vec<ArcgisAirwayRecord> {
    let mut grouped: std::collections::HashMap<String, Vec<ArcgisAirwayPointRecord>> = std::collections::HashMap::new();
    let mut point_id_to_ident: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    for feature in features {
        let props = feature.get("properties").unwrap_or(&Value::Null);
        let global_id = value_to_string(props.get("GLOBAL_ID")).map(|s| s.to_uppercase());
        let ident = value_to_string(props.get("IDENT")).map(|s| s.to_uppercase());
        if let (Some(gid), Some(idt)) = (global_id, ident) {
            if !gid.is_empty() && !idt.is_empty() {
                point_id_to_ident.entry(gid).or_insert(idt);
            }
        }
    }

    for feature in features {
        let props = feature.get("properties").unwrap_or(&Value::Null);
        let name = value_to_string(props.get("IDENT")).unwrap_or_default().to_uppercase();
        if name.is_empty() {
            continue;
        }

        let geom = feature.get("geometry").unwrap_or(&Value::Null);
        if geom.get("type").and_then(|x| x.as_str()) != Some("LineString") {
            continue;
        }
        let coords = geom
            .get("coordinates")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();

        let start_id = value_to_string(props.get("STARTPT_ID")).map(|s| s.to_uppercase());
        let end_id = value_to_string(props.get("ENDPT_ID")).map(|s| s.to_uppercase());
        let start_code = start_id
            .as_ref()
            .and_then(|id| point_id_to_ident.get(id).cloned())
            .or(start_id.clone());
        let end_code = end_id
            .as_ref()
            .and_then(|id| point_id_to_ident.get(id).cloned())
            .or(end_id.clone());

        let entry = grouped.entry(name).or_default();
        let coord_len = coords.len();
        for (idx, p) in coords.into_iter().enumerate() {
            let arr = match p.as_array() {
                Some(v) if v.len() >= 2 => v,
                _ => continue,
            };
            let lon = arr[0].as_f64().unwrap_or(0.0);
            let lat = arr[1].as_f64().unwrap_or(0.0);
            if entry
                .last()
                .map(|x| (x.latitude, x.longitude) == (lat, lon))
                .unwrap_or(false)
            {
                continue;
            }

            let raw_code = if idx == 0 {
                start_code.clone().unwrap_or_default()
            } else if idx + 1 == coord_len {
                end_code.clone().unwrap_or_default()
            } else {
                String::new()
            };
            let code = if raw_code.is_empty() {
                format!("{},{}", lat, lon)
            } else {
                raw_code.clone()
            };

            entry.push(ArcgisAirwayPointRecord {
                code,
                raw_code,
                kind: "point".to_string(),
                latitude: lat,
                longitude: lon,
            });
        }
    }

    grouped
        .into_iter()
        .map(|(name, points)| ArcgisAirwayRecord {
            name,
            source: "faa_arcgis".to_string(),
            route_class: None,
            points,
        })
        .collect()
}

#[cfg(test)]
mod flight_level_tests {
    use super::arcgis_flight_level;
    use serde_json::json;

    #[test]
    fn limits_in_flight_levels() {
        let p = json!({"UPPER_VAL": "4500", "UPPER_UOM": "FT", "LOWER_VAL": 0, "LOWER_UOM": "FT"});
        assert_eq!(arcgis_flight_level(&p, "UPPER"), Some(45.0));
        assert_eq!(arcgis_flight_level(&p, "LOWER"), Some(0.0));
        let p = json!({"UPPER_VAL": 270, "UPPER_UOM": "FL", "LOWER_VAL": -9998});
        assert_eq!(arcgis_flight_level(&p, "UPPER"), Some(270.0));
        assert_eq!(arcgis_flight_level(&p, "LOWER"), Some(0.0));
        let p = json!({"UPPER_CODE": "UNLTD", "LOWER_VAL": 180, "LOWER_UOM": "FL"});
        assert_eq!(arcgis_flight_level(&p, "UPPER"), None);
        assert_eq!(arcgis_flight_level(&p, "LOWER"), Some(180.0));
        assert_eq!(arcgis_flight_level(&json!({"UPPER_VAL": -9998}), "UPPER"), None);
    }
}

#[cfg(test)]
mod folder_tests {
    use super::read_faa_arcgis_folder;

    const POINTS: &str = r#"{"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"IDENT": "BOSOX"},
         "geometry": {"type": "Point", "coordinates": [-71.0, 42.3]}}]}"#;

    #[test]
    fn compressed_or_plain_files() {
        let folder = std::env::temp_dir().join(format!("thrust-arcgis-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // compressed with Zstandard, as written by download_faa_arcgis
        let compressed =
            ruzstd::encoding::compress_to_vec(POINTS.as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
        std::fs::write(folder.join("faa_designated_points.json.zst"), compressed).unwrap();
        // a plain GeoJSON file is read too
        std::fs::write(folder.join("faa_airports.json"), POINTS).unwrap();
        let data = read_faa_arcgis_folder(&folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(data.designated_points.len(), 1);
        assert_eq!(data.airports.len(), 1);
        assert!(data.ats_routes.is_empty());
    }
}
