//! Archives written by aiploader: points, navaids, airports, ATS routes and
//! procedures extracted from national AIPs which are not published in AIXM
//! (Japan, Korea, Kazakhstan…).
//!
//! One archive per country and edition, named after its effective date:
//! `<root>/<country>/<YYYY-MM-DD>.tar.zst`, a tar archive compressed with
//! Zstandard holding one JSON file per table, each optional:
//! `manifest.json`, `points.json`, `airports.json`, `routes.json`,
//! `procedures.json`.
//!
//! Points have a published identifier (`ident`) and an `id` unique in the
//! archive (`CUN@VOR/DME` when several points share an identifier), which
//! routes and procedures refer to.
//!
//! [`at`] selects, for each country and table, the latest edition in effect
//! at a date having this table (or the earliest one); routes and procedures
//! come with the points of their own edition.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::data::core::aixm::route_segment::PointReference;
use crate::data::eurocontrol::database::AirwayDatabase;
use crate::error::ThrustError;

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub country: String,
    pub effective: String,
    #[serde(default)]
    pub airac: Option<String>,
    #[serde(default)]
    pub tables: HashMap<String, usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Point {
    pub id: String,
    pub ident: String,
    pub kind: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Airport {
    pub icao: String,
    #[serde(default)]
    pub iata: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Route {
    pub designator: String,
    #[serde(default)]
    pub navigation: Option<String>,
    pub points: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Leg {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Procedure {
    pub airport: String,
    pub kind: String,
    pub designator: String,
    #[serde(default)]
    pub runways: Vec<String>,
    #[serde(default)]
    pub legs: Vec<Leg>,
}

/// The tables of an edition (all, or the ones read).
#[derive(Debug, Clone)]
pub struct Edition {
    pub manifest: Manifest,
    pub points: Vec<Point>,
    pub airports: Vec<Airport>,
    pub routes: Vec<Route>,
    pub procedures: Vec<Procedure>,
}

fn error(path: &Path, e: impl std::fmt::Display) -> ThrustError {
    ThrustError::InvalidData(format!("{}: {e}", path.display()))
}

/// Read an archive: the manifest, and the tables named (all if `None`).
pub fn read(path: &Path, tables: Option<&[&str]>) -> Result<Edition, ThrustError> {
    let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
    let decoder = ruzstd::decoding::StreamingDecoder::new(BufReader::new(file)).map_err(|e| error(path, e))?;
    let mut archive = tar::Archive::new(decoder);
    let mut manifest = None;
    let (mut points, mut airports, mut routes, mut procedures) = (vec![], vec![], vec![], vec![]);
    for entry in archive.entries().map_err(|e| error(path, e))? {
        let mut entry = entry.map_err(|e| error(path, e))?;
        let name = entry.path().map_err(|e| error(path, e))?.to_string_lossy().to_string();
        let table = name.trim_end_matches(".json").to_string();
        if table != "manifest" && tables.is_some_and(|t| !t.contains(&table.as_str())) {
            continue;
        }
        let mut content = String::new();
        entry.read_to_string(&mut content).map_err(|e| error(path, e))?;
        let parse = |e: serde_json::Error| error(path, format!("{name}: {e}"));
        match table.as_str() {
            "manifest" => manifest = Some(serde_json::from_str(&content).map_err(parse)?),
            "points" => points = serde_json::from_str(&content).map_err(parse)?,
            "airports" => airports = serde_json::from_str(&content).map_err(parse)?,
            "routes" => routes = serde_json::from_str(&content).map_err(parse)?,
            "procedures" => procedures = serde_json::from_str(&content).map_err(parse)?,
            _ => {}
        }
    }
    Ok(Edition {
        manifest: manifest.ok_or_else(|| error(path, "no manifest.json"))?,
        points,
        airports,
        routes,
        procedures,
    })
}

/// The editions in a folder, by country: effective date and path, in order,
/// from the names of the files only.
pub fn editions(root: &Path) -> BTreeMap<String, Vec<(String, PathBuf)>> {
    let mut found: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    let Ok(countries) = std::fs::read_dir(root) else {
        return found;
    };
    for country in countries.flatten().filter(|e| e.path().is_dir()) {
        let Ok(files) = std::fs::read_dir(country.path()) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().to_string();
            if let Some(date) = name.strip_suffix(".tar.zst") {
                if chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok() {
                    found
                        .entry(country.file_name().to_string_lossy().to_string())
                        .or_default()
                        .push((date.to_string(), file.path()));
                }
            }
        }
    }
    for list in found.values_mut() {
        list.sort();
    }
    found
}

/// The editions to use at a date (YYYY-MM-DD, today if `None`): for each
/// country and table, the latest edition in effect having this table, or
/// the earliest edition; with the points of each edition used.
pub fn at(root: &Path, when: Option<&str>) -> Result<Vec<Edition>, ThrustError> {
    at_country(root, when, None)
}

/// As [`at`], for one country only (the name of its folder) if given.
pub fn at_country(root: &Path, when: Option<&str>, country: Option<&str>) -> Result<Vec<Edition>, ThrustError> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default();
    let today = chrono::DateTime::from_timestamp(seconds, 0)
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let day = when.map(|w| w.get(..10).unwrap_or(w).to_string()).unwrap_or(today);
    let mut result = vec![];
    for (name, available) in editions(root) {
        if country.is_some_and(|c| c != name) {
            continue;
        }
        let mut order: Vec<&(String, PathBuf)> = available.iter().filter(|(d, _)| *d <= day).rev().collect();
        order.extend(available.iter().filter(|(d, _)| *d > day));
        let mut manifests: HashMap<PathBuf, Manifest> = HashMap::new();
        let mut chosen: BTreeMap<PathBuf, BTreeSet<&str>> = BTreeMap::new();
        for table in ["airports", "routes", "procedures", "points"] {
            if table == "points" && !chosen.is_empty() {
                break;
            }
            for (_, path) in &order {
                if !manifests.contains_key(path) {
                    manifests.insert(path.clone(), read(path, Some(&[]))?.manifest);
                }
                if manifests[path].tables.get(table).is_some_and(|n| *n > 0) {
                    chosen.entry(path.clone()).or_default().insert(table);
                    break;
                }
            }
        }
        for (path, mut tables) in chosen {
            tables.insert("points");
            let tables: Vec<&str> = tables.into_iter().collect();
            result.push(read(&path, Some(&tables))?);
        }
    }
    Ok(result)
}

impl AirwayDatabase {
    /// The database of the archives of aiploader in a folder, in effect at a
    /// date (YYYY-MM-DD, today if `None`).
    pub fn from_aiploader(root: &Path, when: Option<&str>) -> Result<Self, ThrustError> {
        // one database per edition, merged: the points of the same name at
        // the borders (OTBOR in Turkmenistan and Uzbekistan) are one point
        let mut database = AirwayDatabase::default();
        for edition in at(root, when)? {
            let mut other = AirwayDatabase::default();
            other.add_edition(&edition);
            database.merge(other);
        }
        Ok(database)
    }

    /// Add the tables of an edition of aiploader.
    pub fn add_edition(&mut self, edition: &Edition) {
        let prefix = format!("aiploader/{}/{}/", edition.manifest.country, edition.manifest.effective);
        let mut references: HashMap<&str, PointReference> = HashMap::new();
        let mut airports: HashMap<String, String> = HashMap::new();
        for airport in &edition.airports {
            let id = format!("{prefix}airport/{}", airport.icao);
            self.add_airport(
                &id,
                &airport.icao,
                airport.iata.clone(),
                airport.name.clone(),
                airport.latitude,
                airport.longitude,
            );
            airports.insert(airport.icao.clone(), id);
        }
        for point in &edition.points {
            let id = format!("{prefix}{}", point.id);
            let reference = match point.kind.as_str() {
                "waypoint" => {
                    self.add_designated_point(&id, &point.ident, point.latitude, point.longitude);
                    PointReference::DesignatedPoint(id)
                }
                "airport" => match airports.get(&point.ident) {
                    Some(airport) => PointReference::AirportHeliport(airport.clone()),
                    None => {
                        self.add_airport(&id, &point.ident, None, None, point.latitude, point.longitude);
                        airports.insert(point.ident.clone(), id.clone());
                        PointReference::AirportHeliport(id)
                    }
                },
                kind => {
                    self.add_navaid(
                        &id,
                        &point.ident,
                        kind,
                        point.latitude,
                        point.longitude,
                        point.name.clone(),
                    );
                    PointReference::Navaid(id)
                }
            };
            references.insert(point.id.as_str(), reference);
        }
        let resolve = |ids: &mut dyn Iterator<Item = &String>| -> Vec<PointReference> {
            ids.filter_map(|id| references.get(id.as_str()).cloned()).collect()
        };
        for (i, route) in edition.routes.iter().enumerate() {
            let points = resolve(&mut route.points.iter());
            self.add_route(
                &format!("{prefix}route/{}/{i}", route.designator),
                &route.designator,
                &points,
            );
        }
        for (i, procedure) in edition.procedures.iter().enumerate() {
            let fixes = resolve(&mut procedure.legs.iter().filter_map(|leg| leg.fix.as_ref()));
            let mut points: Vec<PointReference> = vec![];
            for fix in fixes {
                if points.last().map(|p| format!("{p:?}")) != Some(format!("{fix:?}")) {
                    points.push(fix);
                }
            }
            self.add_procedure(
                &format!("{prefix}{}/{}/{i}", procedure.airport, procedure.designator),
                procedure.kind == "SID",
                &procedure.designator,
                airports.get(&procedure.airport).cloned(),
                &points,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::field15::Field15Parser;

    fn archive(folder: &Path, country: &str, effective: &str, tables: &[(&str, &str)]) {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, content) in tables {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("{name}.json"), content.as_bytes())
                .unwrap();
        }
        let data = builder.into_inner().unwrap();
        let compressed = ruzstd::encoding::compress_to_vec(&data[..], ruzstd::encoding::CompressionLevel::Fastest);
        std::fs::create_dir_all(folder.join(country)).unwrap();
        std::fs::write(folder.join(country).join(format!("{effective}.tar.zst")), compressed).unwrap();
    }

    fn manifest(country: &str, effective: &str, tables: &str) -> String {
        format!(r#"{{"format": 1, "country": "{country}", "effective": "{effective}", "tables": {tables}}}"#)
    }

    #[test]
    fn editions_and_routes() {
        let folder = std::env::temp_dir().join(format!("thrust-aiploader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let points = r#"[
            {"id": "OTBOR", "ident": "OTBOR", "kind": "waypoint", "latitude": 41.47, "longitude": 60.2},
            {"id": "PIDWO", "ident": "PIDWO", "kind": "waypoint", "latitude": 41.58, "longitude": 60.65},
            {"id": "BORIS", "ident": "BORIS", "kind": "waypoint", "latitude": 42.86, "longitude": 66.09}
        ]"#;
        let routes = r#"[{"designator": "N147", "points": ["OTBOR", "PIDWO", "BORIS"]}]"#;
        archive(
            &folder,
            "uzbekistan",
            "2025-10-02",
            &[
                (
                    "manifest",
                    &manifest("uzbekistan", "2025-10-02", r#"{"points": 3, "routes": 1}"#),
                ),
                ("points", points),
                ("routes", routes),
            ],
        );
        // a later edition, without routes: the routes of the earlier one
        archive(
            &folder,
            "uzbekistan",
            "2026-01-22",
            &[
                (
                    "manifest",
                    &manifest("uzbekistan", "2026-01-22", r#"{"airports": 1, "points": 1}"#),
                ),
                (
                    "points",
                    r#"[{"id": "UTTT", "ident": "UTTT", "kind": "airport", "latitude": 41.26, "longitude": 69.28}]"#,
                ),
                (
                    "airports",
                    r#"[{"icao": "UTTT", "latitude": 41.26, "longitude": 69.28}]"#,
                ),
            ],
        );
        std::fs::write(folder.join("uzbekistan").join("notes.txt"), "ignored").unwrap();

        assert_eq!(editions(&folder)["uzbekistan"].len(), 2);
        let used = at(&folder, Some("2026-12-01")).unwrap();
        let dates: Vec<_> = used
            .iter()
            .map(|e| (e.manifest.effective.as_str(), e.routes.len(), e.airports.len()))
            .collect();
        assert_eq!(dates, vec![("2025-10-02", 1, 0), ("2026-01-22", 0, 1)]);

        let database = AirwayDatabase::from_aiploader(&folder, Some("2026-12-01")).unwrap();
        let segments = database.enrich_route(Field15Parser::parse("OTBOR N147 BORIS"));
        assert_eq!(segments.len(), 2);
        assert!(segments.iter().all(|s| s.name.as_deref() == Some("N147")));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
