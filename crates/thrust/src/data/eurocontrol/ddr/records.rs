//! The records of a DDR data set (EUROCONTROL), the same for every binding:
//! the files of a folder or a zip archive ([`DdrFiles`]), read as
//! navigation points, airports, airways and airspaces (sectors, collapsed
//! sectors, free route areas).

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

use zip::read::ZipArchive;

use super::airports::parse_airports_bytes;
use super::airspaces::{parse_are_bytes, parse_sls_bytes, DdrSectorLayer, DdrSpc};
use super::navpoints::parse_navpoints_bytes;
use super::routes::parse_routes_bytes;
use crate::data::navaid::PointType;
use crate::data::records::{
    AirportRecord, AirspaceRecord, AirwayPointRecord, AirwayRecord, NavpointRecord, ProcedureRecord, Records,
};
use crate::error::ThrustError;

/// The label of the records of DDR data.
pub const LABEL: &str = "eurocontrol_ddr";

/// The files of a DDR data set, by key: `navpoints.nnpt`, `routes.routes`,
/// `airports.arp`, `sectors.are`, `sectors.sls`, `sectors.spc`,
/// `free_route.are`, `free_route.sls`, `free_route.frp`.
pub const DDR_FILES: [&str; 9] = [
    "navpoints.nnpt",
    "routes.routes",
    "airports.arp",
    "sectors.are",
    "sectors.sls",
    "sectors.spc",
    "free_route.are",
    "free_route.sls",
    "free_route.frp",
];

/// The key of a file of a DDR data set (see [`DDR_FILES`]), after its
/// name: `AIRAC_484E.nnpt`, `VST_2111_Airports.arp`, `Sectors_2111_Collapse.spc`
/// or `AIRAC_484E.spc`…
pub fn ddr_file_key(name: &str) -> Option<&'static str> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let starts = |prefix: &str, suffix: &str| base.starts_with(prefix) && base.ends_with(suffix);
    Some(match () {
        _ if starts("airac_", ".nnpt") => "navpoints.nnpt",
        _ if starts("airac_", ".routes") => "routes.routes",
        _ if starts("vst_", "_airports.arp") => "airports.arp",
        _ if starts("sectors_", ".are") => "sectors.are",
        _ if starts("sectors_", ".sls") => "sectors.sls",
        _ if starts("sectors_", ".spc") || starts("airac_", ".spc") => "sectors.spc",
        _ if starts("free_route_", ".are") => "free_route.are",
        _ if starts("free_route_", ".sls") => "free_route.sls",
        _ if starts("free_route_", ".frp") => "free_route.frp",
        _ => return None,
    })
}

/// The text files of a DDR data set, by key (see [`DDR_FILES`]).
#[derive(Debug, Clone, Default)]
pub struct DdrFiles {
    pub files: HashMap<String, String>,
}

impl DdrFiles {
    /// The files given by key (`navpoints.nnpt`…), or by name
    /// (`AIRAC_484E.nnpt`…).
    pub fn from_texts(texts: HashMap<String, String>) -> Self {
        let mut files = HashMap::new();
        for (name, text) in texts {
            let key = if DDR_FILES.contains(&name.as_str()) {
                Some(name.as_str())
            } else {
                ddr_file_key(&name)
            };
            if let Some(key) = key {
                Self::insert(&mut files, key, &name, text);
            }
        }
        DdrFiles { files }
    }

    /// Keeps the first file of a key, except a `Sectors_*.spc` file, which
    /// comes before an `AIRAC_*.spc` one (the same content).
    fn insert(files: &mut HashMap<String, String>, key: &str, name: &str, text: String) {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
        if !files.contains_key(key) || (key == "sectors.spc" && base.starts_with("sectors_")) {
            files.insert(key.to_string(), text);
        }
    }

    /// The files of a zip archive (in any folder of the archive).
    pub fn from_zip_bytes(bytes: &[u8]) -> Result<Self, ThrustError> {
        Self::from_zip(Cursor::new(bytes))
    }

    fn from_zip<R: Read + std::io::Seek>(reader: R) -> Result<Self, ThrustError> {
        let mut archive = ZipArchive::new(reader)?;
        let mut files = HashMap::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name()?.to_string();
            let Some(key) = ddr_file_key(&name) else { continue };
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            Self::insert(&mut files, key, &name, String::from_utf8_lossy(&bytes).into_owned());
        }
        Ok(DdrFiles { files })
    }

    /// The files of a folder, or of a zip archive.
    pub fn from_path(path: &Path) -> Result<Self, ThrustError> {
        if path.is_dir() {
            let mut files = HashMap::new();
            let mut entries: Vec<_> = std::fs::read_dir(path)?.flatten().map(|e| e.path()).collect();
            entries.sort();
            for entry in entries {
                let name = entry
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if let Some(key) = ddr_file_key(&name) {
                    let text = String::from_utf8_lossy(&std::fs::read(&entry)?).into_owned();
                    Self::insert(&mut files, key, &name, text);
                }
            }
            return Ok(DdrFiles { files });
        }
        Self::from_zip(std::fs::File::open(path)?)
    }

    fn get(&self, key: &str) -> Result<&str, ThrustError> {
        self.files
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| ThrustError::MissingField(format!("missing DDR file '{key}'")))
    }

    /// The navigation points (`.nnpt`): `NA` navaids (of unknown type), `WP`
    /// waypoints and `DB` other fixes.
    pub fn navpoints(&self) -> Result<Vec<NavpointRecord>, ThrustError> {
        let points = parse_navpoints_bytes(self.get("navpoints.nnpt")?.as_bytes())?;
        Ok(points
            .into_iter()
            .map(|point| {
                let point_type = point.point_type.to_uppercase();
                let kind = if point_type == "NA" { "navaid" } else { "fix" };
                let code = point.name.to_uppercase();
                NavpointRecord {
                    code: code.clone(),
                    identifier: code.clone(),
                    kind: kind.to_string(),
                    name: Some(code),
                    latitude: point.latitude,
                    longitude: point.longitude,
                    description: point.description,
                    r#type: match point_type.as_str() {
                        "WP" => Some(PointType::Waypoint),
                        "DB" => Some(PointType::Fix),
                        _ => None, // a navaid of unknown type
                    },
                    point_type: Some(point_type),
                    source: LABEL.to_string(),
                    ..Default::default()
                }
                .normalized()
            })
            .collect())
    }

    /// The airports (`.arp`).
    pub fn airports(&self) -> Result<Vec<AirportRecord>, ThrustError> {
        Ok(parse_airports_bytes(self.get("airports.arp")?.as_bytes())?
            .into_iter()
            .map(|airport| AirportRecord {
                code: airport.code.clone(),
                iata: None,
                icao: Some(airport.code),
                name: None,
                latitude: airport.latitude,
                longitude: airport.longitude,
                region: None,
                source: LABEL.to_string(),
                kind: None,
            })
            .collect())
    }

    /// The airways (`.routes`, with the points of `.nnpt`): the points of
    /// each route by sequence number, a route being split where two
    /// consecutive points are more than [`DDR_AIRWAY_SPLIT_GAP_NM`] apart
    /// (variants of the same name merged in the file); the points without
    /// position are of kind `point`, at (0, 0).
    pub fn airways(&self) -> Result<Vec<AirwayRecord>, ThrustError> {
        let navpoints = parse_navpoints_bytes(self.get("navpoints.nnpt")?.as_bytes())?;
        let route_points = parse_routes_bytes(self.get("routes.routes")?.as_bytes(), &navpoints)?;

        let mut grouped: HashMap<String, Vec<(i32, AirwayPointRecord, bool)>> = HashMap::new();
        let mut route_class_by_name: HashMap<String, String> = HashMap::new();
        for point in route_points {
            // the procedures apart
            if is_procedure(&point.route_class) {
                continue;
            }
            let route = point.route.to_uppercase();
            let navaid = point.navaid.to_uppercase();
            let (lat, lon, kind, has_coords) = match (point.latitude, point.longitude) {
                (Some(lat), Some(lon)) => {
                    let kind = if point.point_type.eq_ignore_ascii_case("NA") {
                        "navaid"
                    } else {
                        "fix"
                    };
                    (lat, lon, kind, true)
                }
                _ => (0.0, 0.0, "point", false),
            };
            route_class_by_name
                .entry(route.clone())
                .or_insert(point.route_class.to_uppercase());
            grouped.entry(route).or_default().push((
                point.seq,
                AirwayPointRecord {
                    code: navaid.clone(),
                    raw_code: navaid,
                    kind: kind.to_string(),
                    latitude: lat,
                    longitude: lon,
                },
                has_coords,
            ));
        }

        let mut names: Vec<String> = grouped.keys().cloned().collect();
        names.sort();
        let mut out = Vec::new();
        for name in names {
            let mut points = grouped.remove(&name).unwrap_or_default();
            points.sort_by_key(|(seq, _, _)| *seq);
            let mut deduped: Vec<(AirwayPointRecord, bool)> = Vec::new();
            for (_, p, has_coords) in points {
                if deduped.last().map(|(x, _)| x.code.as_str()) != Some(p.code.as_str()) {
                    deduped.push((p, has_coords));
                }
            }
            let Some(first) = deduped.first() else { continue };
            let mut variants: Vec<Vec<AirwayPointRecord>> = vec![vec![first.0.clone()]];
            for pair in deduped.windows(2) {
                let ((prev, prev_has), (point, has)) = (&pair[0], &pair[1]);
                let split = *prev_has
                    && *has
                    && distance_nm(prev.latitude, prev.longitude, point.latitude, point.longitude)
                        >= DDR_AIRWAY_SPLIT_GAP_NM;
                if split {
                    variants.push(vec![point.clone()]);
                } else if let Some(current) = variants.last_mut() {
                    current.push(point.clone());
                }
            }
            let route_class = route_class_by_name.get(&name).cloned();
            for points in variants.into_iter().filter(|points| points.len() >= 2) {
                out.push(AirwayRecord {
                    route_class: route_class.clone(),
                    name: name.clone(),
                    source: LABEL.to_string(),
                    points,
                });
            }
        }
        Ok(out)
    }

    /// The SIDs (`DP`) and STARs (`AP`) of `.routes`, named after the
    /// procedure and the airport (`AGOPA5ALFPG`): their points in order (with
    /// their position when `.nnpt` has it), without runway nor attributes.
    pub fn procedures(&self) -> Result<Vec<ProcedureRecord>, ThrustError> {
        use crate::data::procedures::{ProcedureLeg, SID, STAR};
        let navpoints = parse_navpoints_bytes(self.get("navpoints.nnpt")?.as_bytes())?;
        let kinds: HashMap<String, String> = navpoints
            .iter()
            .map(|p| {
                let kind = if p.point_type.eq_ignore_ascii_case("NA") {
                    "navaid"
                } else {
                    "fix"
                };
                (p.name.to_uppercase(), kind.to_string())
            })
            .collect();
        let route_points = parse_routes_bytes(self.get("routes.routes")?.as_bytes(), &navpoints)?;
        let mut grouped: std::collections::BTreeMap<(String, String), Vec<(i32, ProcedureLeg)>> = Default::default();
        for point in route_points.into_iter().filter(|p| is_procedure(&p.route_class)) {
            let name = point.navaid.to_uppercase();
            grouped
                .entry((point.route.to_uppercase(), point.route_class.to_uppercase()))
                .or_default()
                .push((
                    point.seq,
                    ProcedureLeg {
                        fix_kind: point.latitude.and(kinds.get(&name).cloned()),
                        fix: Some(name),
                        latitude: point.latitude,
                        longitude: point.longitude,
                        ..Default::default()
                    },
                ));
        }
        let mut records: Vec<ProcedureRecord> = grouped
            .into_iter()
            .map(|((route, class), mut legs)| {
                legs.sort_by_key(|(seq, _)| *seq);
                let split = route.len().saturating_sub(4);
                let (designator, airport) = if route.len() > 4 && route.is_char_boundary(split) {
                    (route[..split].to_string(), Some(route[split..].to_string()))
                } else {
                    (route.clone(), None)
                };
                ProcedureRecord {
                    kind: if class == "DP" { SID } else { STAR }.to_string(),
                    designator,
                    airport,
                    source: LABEL.to_string(),
                    legs: legs
                        .into_iter()
                        .enumerate()
                        .map(|(i, (_, mut leg))| {
                            leg.sequence = i as u32 + 1;
                            leg
                        })
                        .collect(),
                    ..Default::default()
                }
            })
            .collect();
        crate::data::procedures::fill_database_designators(records.iter_mut());
        Ok(records)
    }

    fn layers(&self, prefix: &str) -> Result<Vec<DdrSectorLayer>, ThrustError> {
        let polygons = parse_are_bytes(self.get(&format!("{prefix}.are"))?.as_bytes())?;
        parse_sls_bytes(self.get(&format!("{prefix}.sls"))?.as_bytes(), &polygons)
    }

    /// The collapsed sectors (`.spc`), if the file is there.
    pub fn collapsed_sectors(&self) -> Result<Option<DdrSpc>, ThrustError> {
        self.files
            .get("sectors.spc")
            .map(|text| DdrSpc::from_bytes(text.as_bytes()))
            .transpose()
    }

    /// The elementary sectors (`.are`, `.sls`: type `SECTOR`, named after
    /// their polygon), then the collapsed sectors (`.spc`: their name and
    /// type, the layers of the elementary sectors they are made of, with the
    /// designator of the elementary sector as `id`), when the files are
    /// there.
    pub fn sectors(&self) -> Result<Vec<AirspaceRecord>, ThrustError> {
        let layers = self.layers("sectors")?;
        let mut out = layers_to_airspaces(&layers, "SECTOR");
        if let Some(spc) = self.collapsed_sectors()? {
            for (sector, layer) in spc.layers(&layers) {
                out.push(AirspaceRecord {
                    designator: sector.designator.to_uppercase(),
                    name: sector.name.clone().or_else(|| Some(layer.polygon_name.clone())),
                    type_: sector.sector_type.clone().or_else(|| Some("SECTOR".to_string())),
                    lower: Some(layer.lower),
                    upper: Some(layer.upper),
                    coordinates: layer.coordinates.clone(),
                    source: LABEL.to_string(),
                    id: Some(layer.designator.clone()),
                    ..Default::default()
                });
            }
        }
        Ok(out)
    }

    /// The free route areas (type `FRA`).
    pub fn free_route_areas(&self) -> Result<Vec<AirspaceRecord>, ThrustError> {
        Ok(layers_to_airspaces(&self.layers("free_route")?, "FRA"))
    }

    /// The sectors, collapsed sectors and free route areas.
    pub fn airspaces(&self) -> Result<Vec<AirspaceRecord>, ThrustError> {
        let mut out = self.sectors()?;
        out.extend(self.free_route_areas()?);
        Ok(out)
    }

    /// All the records: each table whose files are there.
    pub fn records(&self) -> Result<Records, ThrustError> {
        let has = |keys: &[&str]| keys.iter().all(|k| self.files.contains_key(*k));
        if self.files.is_empty() {
            return Err(ThrustError::MissingField("no DDR file".to_string()));
        }
        let mut records = Records::default();
        if has(&["navpoints.nnpt"]) {
            records.navaids = self.navpoints()?;
        }
        if has(&["airports.arp"]) {
            records.airports = self.airports()?;
        }
        if has(&["navpoints.nnpt", "routes.routes"]) {
            records.airways = self.airways()?;
            records.procedures = self.procedures()?;
        }
        if has(&["sectors.are", "sectors.sls"]) {
            records.airspaces = self.sectors()?;
        }
        if has(&["free_route.are", "free_route.sls"]) {
            records.airspaces.extend(self.free_route_areas()?);
        }
        Ok(records)
    }
}

/// DDR routes are grouped by airway name, which can merge distinct route
/// variants into a single sequence: a chain is split only where a
/// consecutive leg is an extreme jump. On AIRAC_484E, legs of 1000 NM or
/// more give near-zero same-name AIXM segment matches while still catching
/// obvious merges (A10: *PR13 -> SIT).
pub const DDR_AIRWAY_SPLIT_GAP_NM: f64 = 1_000.0;

fn distance_nm(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (phi1, phi2) = (lat1.to_radians(), lat2.to_radians());
    let (dphi, dlambda) = ((lat2 - lat1).to_radians(), (lon2 - lon1).to_radians());
    let a = (dphi / 2.0).sin().powi(2) + phi1.cos() * phi2.cos() * (dlambda / 2.0).sin().powi(2);
    2.0 * 3440.065 * a.sqrt().asin()
}

fn layers_to_airspaces(layers: &[DdrSectorLayer], type_name: &str) -> Vec<AirspaceRecord> {
    layers
        .iter()
        .map(|layer| AirspaceRecord {
            designator: layer.designator.clone(),
            name: Some(layer.polygon_name.clone()),
            type_: Some(type_name.to_string()),
            lower: Some(layer.lower),
            upper: Some(layer.upper),
            coordinates: layer.coordinates.clone(),
            source: LABEL.to_string(),
            ..Default::default()
        })
        .collect()
}

/// Whether a route of `.routes` is a procedure: `DP` (a SID) or `AP` (a STAR).
fn is_procedure(route_class: &str) -> bool {
    let class = route_class.trim();
    class.eq_ignore_ascii_case("DP") || class.eq_ignore_ascii_case("AP")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> DdrFiles {
        let mut texts = HashMap::new();
        let mut add = |k: &str, lines: &[&str]| texts.insert(k.to_string(), lines.join("\n"));
        add("sectors.are", &["3 P1", "0 0", "0 60", "60 60"]);
        add("sectors.sls", &["LFBBN1 X P1 195 295"]);
        add(
            "Sectors_2111_Collapse.spc",
            &[
                "#;AIRSPACE;2;484;20211104;20211201;2;EAR_P",
                "A;LFBBCTA;BORDEAUX U/ACC;AUA;1;_",
                "S;LFBBN1;ES",
                "A;LFBBBDX;BORDEAUX TOTAL;CS;1;_",
                "S;LFBBCTA;AUA",
            ],
        );
        add("free_route.are", &["3 FRA1_POLY", "120 0", "120 60", "180 60"]);
        add("free_route.sls", &["FRA1 X FRA1_POLY 245 660"]);
        add(
            "AIRAC_484E.nnpt",
            &["#;NAV_POINT", "CGN;NA;49.02;2.5;PARIS-DE-GAULLE", "*001;DB;41.1;22.6;_"],
        );
        DdrFiles::from_texts(texts)
    }

    #[test]
    fn airspaces() {
        let airspaces = files().airspaces().unwrap();
        let find = |d: &str| airspaces.iter().find(|a| a.designator == d).unwrap();
        assert_eq!(find("LFBBN1").type_.as_deref(), Some("SECTOR"));
        assert_eq!(find("FRA1").type_.as_deref(), Some("FRA"));
        let cta = find("LFBBCTA");
        assert_eq!(cta.name.as_deref(), Some("BORDEAUX U/ACC"));
        assert_eq!(cta.type_.as_deref(), Some("AUA"));
        assert_eq!((cta.lower, cta.upper), (Some(195.), Some(295.)));
        assert_eq!(cta.id.as_deref(), Some("LFBBN1"));
        // two levels of collapsed sectors
        assert_eq!(find("LFBBBDX").name.as_deref(), Some("BORDEAUX TOTAL"));
    }

    #[test]
    fn navpoints() {
        let points = files().navpoints().unwrap();
        assert_eq!(points[0].kind, "navaid");
        assert_eq!(points[0].r#type, None);
        assert_eq!(points[0].description.as_deref(), Some("PARIS-DE-GAULLE"));
        assert_eq!(
            (points[1].kind.as_str(), points[1].r#type.clone()),
            ("fix", Some(PointType::Fix))
        );
        let records = files().records().unwrap();
        assert!(records.airports.is_empty() && records.airways.is_empty());
        assert_eq!(records.airspaces.len(), 4);
    }
}
