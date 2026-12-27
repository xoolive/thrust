//! Archives written by aiploader: points, navaids, airports, ATS routes and
//! procedures extracted from national AIPs which are not published in AIXM
//! (Japan, Korea, Kazakhstan…).
//!
//! One archive per country and edition, named after its effective date:
//! `<root>/<region>/<country>/<YYYY-MM-DD>.tar.zst`, a tar archive compressed with
//! Zstandard holding one JSON file per table, each optional:
//! `manifest.json`, `points.json`, `airports.json`, `routes.json`,
//! `procedures.json`, `airspaces.json`.
//!
//! Points have a published identifier (`ident`) and an `id` unique in the
//! archive (`CUN@VOR/DME` when several points share an identifier), which
//! routes and procedures refer to.
//!
//! [`at`] selects, for each country and table, the latest edition in effect
//! at a date having this table (or the earliest one); routes and procedures
//! come with the points of their own edition. [`airspaces_at`] selects the
//! editions of the airspaces in the same way (France, from the export of
//! the SIA), which [`Airspace::to_aixm`] turns into the airspaces of the
//! AIXM sources.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::data::core::aixm51::airspace::{Airspace as AixmAirspace, AirspaceVolume};
use crate::data::core::aixm51::geometry::RingPart;
use crate::data::core::aixm51::route_segment::PointReference;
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
    /// The type of a waypoint, as published (`RNAV Way Point`, `ICAO`,
    /// `Compulsory Reporting Point`)
    #[serde(default, rename = "type")]
    pub r#type: Option<String>,
    /// The frequency of a navaid, as published (`113.45`, `332.5 kHz`,
    /// `116.1 MHz (CH 108X)`)
    #[serde(default, deserialize_with = "text_or_number")]
    pub frequency: Option<String>,
    /// The channel of a DME or a TACAN, as published (`82Y`, `CH 95X`)
    #[serde(default, deserialize_with = "text_or_number")]
    pub channel: Option<String>,
    /// The hours of service of a navaid (`H24`)
    #[serde(default)]
    pub hours: Option<String>,
    /// The declination of a navaid, in degrees (east positive)
    #[serde(default)]
    pub declination: Option<f64>,
    /// The use of a navaid (`ALL`, `ENROUTE`, `TERMINAL`)
    #[serde(default)]
    pub usage: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// A text, or a number written as a text.
fn text_or_number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<serde_json::Value>::deserialize(deserializer)? {
        Some(serde_json::Value::String(s)) => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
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
    /// `airport`, `heliport`, `landing_site`, when the source says (see
    /// [`crate::data::core::aixm51::dataset::AirportRecord::kind`]).
    #[serde(default)]
    pub kind: Option<String>,
    /// The AIXM type, as aiploader writes it: `AD`, `HP`, `LS`.
    #[serde(default, rename = "type")]
    pub r#type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Route {
    pub designator: String,
    #[serde(default)]
    pub navigation: Option<String>,
    pub points: Vec<String>,
}

/// A leg of a procedure, as published: the values as texts (`+3600`, `-250`,
/// `157 (149.6)`), read into [`crate::data::procedures::ProcedureLeg`].
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Leg {
    #[serde(default)]
    pub sequence: Option<u32>,
    #[serde(default)]
    pub path: Option<String>,
    /// The id of the point the leg ends at
    #[serde(default)]
    pub fix: Option<String>,
    #[serde(default, deserialize_with = "text_or_number")]
    pub course: Option<String>,
    /// In feet, else in `altitude_unit` (`M`): `+3600` at or above, `-5000`
    /// at or below
    #[serde(default, deserialize_with = "text_or_number")]
    pub altitude: Option<String>,
    #[serde(default)]
    pub altitude_unit: Option<String>,
    /// The upper limit of a window (at or below)
    #[serde(default, deserialize_with = "text_or_number")]
    pub altitude_upper: Option<String>,
    #[serde(default, deserialize_with = "text_or_number")]
    pub speed: Option<String>,
    #[serde(default)]
    pub turn: Option<String>,
    #[serde(default, deserialize_with = "flag")]
    pub fly_over: bool,
    #[serde(default, deserialize_with = "flag")]
    pub missed: bool,
    #[serde(default)]
    pub navigation: Option<String>,
    #[serde(default, deserialize_with = "text_or_number")]
    pub distance: Option<String>,
    /// The centre (point id) and radius (NM) of a radius to fix leg
    #[serde(default)]
    pub center: Option<String>,
    #[serde(default, deserialize_with = "text_or_number")]
    pub radius: Option<String>,
    /// The time of a holding (minutes)
    #[serde(default, deserialize_with = "text_or_number")]
    pub time: Option<String>,
    #[serde(default)]
    pub remarks: Option<String>,
}

/// A boolean, or nothing (false).
fn flag<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(matches!(
        Option::<serde_json::Value>::deserialize(deserializer)?,
        Some(serde_json::Value::Bool(true))
    ))
}

#[derive(Debug, Clone, Deserialize)]
pub struct Procedure {
    pub airport: String,
    /// `SID`, `STAR`, `APPROACH` or `HOLDING`
    pub kind: String,
    pub designator: String,
    /// The designator of the navigation databases, when it differs (China:
    /// `IDKE5Y` for `IDKEX5Y`; Japan: `XAC1A` for `OSHIMA1A`)
    #[serde(default)]
    pub database_designator: Option<String>,
    #[serde(default)]
    pub runways: Vec<String>,
    #[serde(default)]
    pub transition: Option<String>,
    #[serde(default)]
    pub legs: Vec<Leg>,
}

/// The first number of a text (`157 (149.6)` is 157).
fn first_number(text: &Option<String>) -> Option<f64> {
    let text = text.as_deref()?.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

impl Procedure {
    /// Whether the procedure is a SID or a STAR (not an approach or a
    /// holding).
    pub fn is_sid_or_star(&self) -> bool {
        self.kind == "SID" || self.kind == "STAR"
    }

    /// The procedure as a record, its points found with `point` (by id:
    /// identifier, kind, latitude, longitude).
    pub fn record(
        &self,
        source: &str,
        point: impl Fn(&str) -> Option<(String, String, f64, f64)>,
    ) -> crate::data::procedures::ProcedureRecord {
        use crate::data::procedures::{normalize_designator, Constraint, ProcedureLeg, ProcedureRecord};
        let legs = self
            .legs
            .iter()
            .enumerate()
            .map(|(i, leg)| {
                let found = leg.fix.as_deref().and_then(&point);
                let unit = leg.altitude_unit.as_deref().unwrap_or("FT");
                // a window: at or above the altitude, at or below the upper one
                let altitude = match (&leg.altitude, &leg.altitude_upper) {
                    (Some(low), Some(high)) => {
                        let low = low.trim();
                        let low = if low.starts_with(['+', '-']) {
                            low.to_string()
                        } else {
                            format!("+{low}")
                        };
                        Constraint::parse(&format!("{low} -{}", high.trim().trim_start_matches('-')), Some(unit))
                    }
                    (Some(text), None) => Constraint::parse(text, Some(unit)),
                    (None, Some(high)) => {
                        Constraint::parse(&format!("-{}", high.trim().trim_start_matches('-')), Some(unit))
                    }
                    (None, None) => None,
                };
                ProcedureLeg {
                    sequence: leg.sequence.unwrap_or(i as u32 + 1),
                    path_terminator: leg.path.clone().filter(|p| !p.is_empty()),
                    fix: found.as_ref().map(|p| p.0.clone()).or_else(|| leg.fix.clone()),
                    fix_kind: found.as_ref().map(|p| p.1.clone()),
                    latitude: found.as_ref().map(|p| p.2),
                    longitude: found.as_ref().map(|p| p.3),
                    altitude,
                    speed: leg.speed.as_deref().and_then(|s| Constraint::parse(s, Some("KT"))),
                    course: first_number(&leg.course),
                    turn: leg
                        .turn
                        .clone()
                        .map(|t| t.trim().to_uppercase())
                        .filter(|t| t == "L" || t == "R"),
                    fly_over: leg.fly_over,
                    missed: leg.missed,
                    navigation: leg
                        .navigation
                        .as_deref()
                        .map(|n| n.replace(' ', ""))
                        .filter(|n| !n.is_empty()),
                    distance: first_number(&leg.distance),
                    center: leg
                        .center
                        .as_deref()
                        .map(|c| point(c).map(|p| p.0).unwrap_or_else(|| c.to_string())),
                    radius: first_number(&leg.radius),
                    time: first_number(&leg.time),
                    remarks: leg.remarks.clone().filter(|r| !r.trim().is_empty()),
                    ..Default::default()
                }
            })
            .collect();
        ProcedureRecord {
            kind: self.kind.clone(),
            designator: self.designator.clone(),
            database_designator: self
                .database_designator
                .clone()
                .filter(|d| !d.trim().is_empty() && normalize_designator(d) != normalize_designator(&self.designator)),
            airport: Some(self.airport.to_uppercase()),
            runways: self
                .runways
                .iter()
                .map(|r| crate::data::procedures::normalize_runway(r))
                .collect(),
            transition: self.transition.clone().filter(|t| !t.trim().is_empty()),
            source: source.to_string(),
            legs,
        }
    }
}

/// A vertical limit: as published (`text`), and read: `unit` (`FL`, `FT`
/// or `M`) and `reference`: `STD` (a flight level), `MSL` (an altitude),
/// `SFC` (a height above the surface, `SFC` itself being 0 ft above it) or
/// `UNL` (no value). A limit which is the higher of two (`FL 065` or
/// `3000ft AMSL`) has the other one in `alternatives`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Limit {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub alternatives: Vec<Limit>,
}

impl Limit {
    fn is(&self, reference: &str) -> bool {
        self.reference
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(reference))
    }

    /// The limit in flight levels (hundreds of feet), as the limits of the
    /// AIXM sources ([`AirspaceVolume::flight_level`]): a flight level as
    /// it is, an altitude in feet or metres converted; a height above the
    /// surface as if the surface were at the sea level (an approximation:
    /// too low over high ground), the surface itself being 0; `None` for
    /// `UNL` (as in the AIXM sources) or a limit not read.
    pub fn flight_level(&self) -> Option<f64> {
        if self.is("UNL") {
            return None;
        }
        let value = self.value?;
        match self.unit.as_deref().map(|u| u.to_uppercase()).as_deref() {
            Some("FT") => Some(value / 100.0),
            Some("M") => Some(value / 0.3048 / 100.0),
            Some("FL") => Some(value),
            None if self.is("STD") => Some(value),
            _ => None,
        }
    }

    /// The limit to use: the highest of the limit and its alternatives (in
    /// flight levels, `UNL` above all), for a limit which is the higher of
    /// two.
    pub fn highest(&self) -> &Limit {
        let level = |l: &Limit| {
            if l.is("UNL") {
                Some(f64::INFINITY)
            } else {
                l.flight_level()
            }
        };
        let mut best = self;
        for alternative in &self.alternatives {
            if let (Some(a), Some(b)) = (level(alternative), level(best)) {
                if a > b {
                    best = alternative;
                }
            }
        }
        best
    }

    /// The value, unit and reference of the limit as in AIXM 5.1 (as in the
    /// data sets of EUROCONTROL): `UNL` (unit `OTHER`, reference `STD`),
    /// `GND` (unit `OTHER`, reference `SFC`) for the surface, else the value
    /// with its unit (`FL`, `FT`, `M`) and reference (`STD`, `MSL`, `SFC`).
    fn aixm(&self) -> (Option<String>, Option<String>, Option<String>) {
        let text = |s: &str| Some(s.to_string());
        if self.is("UNL") {
            return (text("UNL"), text("OTHER"), text("STD"));
        }
        if self.is("SFC") && self.value == Some(0.0) {
            return (text("GND"), text("OTHER"), text("SFC"));
        }
        let value = self.value.map(|v| {
            if v.fract() == 0.0 {
                format!("{}", v as i64)
            } else {
                v.to_string()
            }
        });
        let unit = self.unit.clone().or_else(|| self.is("STD").then(|| "FL".to_string()));
        (value, unit, self.reference.clone())
    }
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(!matches!(
        value,
        serde_json::Value::Null | serde_json::Value::Bool(false)
    ))
}

/// A volume of an airspace (a part, or a layer), with its own class and
/// limits. The lateral limits as published (`boundary`) are not read: the
/// polygon is; or for an airspace defined by one point only (model flying,
/// parachuting… in France), the `point`, with its `radius` if published,
/// and no polygon.
#[derive(Debug, Clone, Deserialize)]
pub struct Volume {
    #[serde(default)]
    pub part: Option<String>,
    #[serde(default)]
    pub designator: Option<String>,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub lower: Option<Limit>,
    #[serde(default)]
    pub upper: Option<Limit>,
    /// The closed ring of the lateral limits, as `[longitude, latitude]`
    /// (empty for an airspace defined by a point)
    #[serde(default)]
    pub polygon: Vec<[f64; 2]>,
    /// The point defining the airspace, as `[longitude, latitude]`, for an
    /// airspace published without lateral limits
    #[serde(default)]
    pub point: Option<[f64; 2]>,
    /// The radius around `point`, if published, in `radius_unit` (see
    /// [`Volume::radius_metres`])
    #[serde(default)]
    pub radius: Option<f64>,
    /// The unit of `radius` (`NM`, `KM`, `M`, `FT`; metres if `None`), as
    /// `unit` in the archives of aiploader
    #[serde(default, rename = "unit")]
    pub radius_unit: Option<String>,
    #[serde(default)]
    pub hours: Option<String>,
    #[serde(default)]
    pub remarks: Option<String>,
    /// The borders followed as straight lines (a source without their
    /// geometry)
    #[serde(default, deserialize_with = "present")]
    pub approximate: bool,
    /// The polygon crosses itself, or has less than 3 points (as published:
    /// to be made valid by the user, e.g. with `shapely.make_valid`)
    #[serde(default)]
    pub self_intersecting: bool,
}

impl Volume {
    /// The radius around `point`, in metres.
    pub fn radius_metres(&self) -> Option<f64> {
        let factor = match self.radius_unit.as_deref().map(str::to_uppercase).as_deref() {
            Some("NM") => 1852.0,
            Some("KM") => 1000.0,
            Some("FT") => 0.3048,
            _ => 1.0,
        };
        self.radius.map(|r| r * factor)
    }

    /// The lower limit in flight levels (see [`Limit::flight_level`]).
    pub fn lower_flight_level(&self) -> Option<f64> {
        self.lower.as_ref().and_then(|l| l.highest().flight_level())
    }

    /// The upper limit in flight levels (see [`Limit::flight_level`]).
    pub fn upper_flight_level(&self) -> Option<f64> {
        self.upper.as_ref().and_then(|l| l.highest().flight_level())
    }
}

/// An airspace: its volumes, the parts of a TMA or its layers. `id` is
/// unique in the archive.
#[derive(Debug, Clone, Deserialize)]
pub struct Airspace {
    pub id: String,
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub designator: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    pub volumes: Vec<Volume>,
}

impl Airspace {
    /// The airspace as the ones of the AIXM sources: `id` as identifier,
    /// the limits as in AIXM 5.1 (the highest of a limit and its
    /// alternatives), the polygon as (latitude, longitude).
    pub fn to_aixm(&self) -> AixmAirspace {
        let volumes = self
            .volumes
            .iter()
            .map(|volume| {
                let limit = |l: &Option<Limit>| l.as_ref().map(|l| l.highest().aixm()).unwrap_or_default();
                let (lower_limit, lower_limit_uom, lower_limit_reference) = limit(&volume.lower);
                let (upper_limit, upper_limit_uom, upper_limit_reference) = limit(&volume.upper);
                let polygon: Vec<(f64, f64)> = volume.polygon.iter().map(|[lon, lat]| (*lat, *lon)).collect();
                AirspaceVolume {
                    upper_limit,
                    upper_limit_uom,
                    upper_limit_reference,
                    lower_limit,
                    lower_limit_uom,
                    lower_limit_reference,
                    parts: polygon
                        .iter()
                        .map(|(lat, lon)| RingPart::Position(*lat, *lon))
                        .collect(),
                    polygon,
                    point_refs: vec![],
                    component_airspace: None,
                }
            })
            .collect();
        AixmAirspace {
            identifier: self.id.clone(),
            designator: self.designator.clone(),
            type_: Some(self.type_.clone()),
            name: Some(self.name.clone()).filter(|n| !n.is_empty()),
            volumes,
        }
    }
}

/// The tables of an edition (all, or the ones read).
#[derive(Debug, Clone)]
pub struct Edition {
    pub manifest: Manifest,
    pub points: Vec<Point>,
    pub airports: Vec<Airport>,
    pub routes: Vec<Route>,
    pub procedures: Vec<Procedure>,
    pub airspaces: Vec<Airspace>,
}

fn error(path: &Path, e: impl std::fmt::Display) -> ThrustError {
    ThrustError::InvalidData(format!("{}: {e}", path.display()))
}

/// Read an archive: the manifest, and the tables named (all if `None`).
pub fn read(path: &Path, tables: Option<&[&str]>) -> Result<Edition, ThrustError> {
    let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
    read_from(BufReader::new(file), path, tables)
}

/// Read an archive in memory (as [`read`]).
pub fn read_bytes(bytes: &[u8], tables: Option<&[&str]>) -> Result<Edition, ThrustError> {
    read_from(bytes, Path::new("archive"), tables)
}

fn read_from(reader: impl Read, path: &Path, tables: Option<&[&str]>) -> Result<Edition, ThrustError> {
    let decoder = ruzstd::decoding::StreamingDecoder::new(reader).map_err(|e| error(path, e))?;
    let mut archive = tar::Archive::new(decoder);
    let mut manifest = None;
    let (mut points, mut airports, mut routes, mut procedures) = (vec![], vec![], vec![], vec![]);
    let mut airspaces = vec![];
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
            "airspaces" => airspaces = serde_json::from_str(&content).map_err(parse)?,
            _ => {}
        }
    }
    Ok(Edition {
        manifest: manifest.ok_or_else(|| error(path, "no manifest.json"))?,
        points,
        airports,
        routes,
        procedures,
        airspaces,
    })
}

/// The editions in a folder, by country: effective date and path, in order,
/// from the names of the files only. The first level of folders, the regions
/// (`asia`, `eurocontrol`), is not part of the name of the country; a country
/// right under the root (the former layout) is read too.
pub fn editions(root: &Path) -> BTreeMap<String, Vec<(String, PathBuf)>> {
    let mut found: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    let mut add = |country: &Path| -> bool {
        let archives = archives(country);
        let Some(name) = country.file_name().filter(|_| !archives.is_empty()) else {
            return false;
        };
        found
            .entry(name.to_string_lossy().to_string())
            .or_default()
            .extend(archives);
        true
    };
    for region in folders(root) {
        if !add(&region) {
            for country in folders(&region) {
                add(&country);
            }
        }
    }
    for list in found.values_mut() {
        list.sort();
        list.dedup_by(|a, b| a.0 == b.0); // a country in both layouts
    }
    found
}

/// The folders in a folder.
fn folders(path: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(path) else {
        return vec![];
    };
    entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// The archives in the folder of a country: effective date and path.
fn archives(country: &Path) -> Vec<(String, PathBuf)> {
    let Ok(files) = std::fs::read_dir(country) else {
        return vec![];
    };
    files
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().to_string_lossy().to_string();
            let date = name.strip_suffix(".tar.zst")?;
            chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
            Some((date.to_string(), file.path()))
        })
        .collect()
}

/// The editions to use at a time (now if `None`): for each country and
/// table, the latest edition in effect having this table, or the earliest
/// edition (the rule of [`crate::data::airac::select`]); with the points of
/// each edition used.
pub fn at(root: &Path, when: Option<DateTime<Utc>>) -> Result<Vec<Edition>, ThrustError> {
    at_country(root, when, None)
}

/// As [`at`], without the countries named (the names of their folders).
pub fn at_without(
    root: &Path,
    when: Option<DateTime<Utc>>,
    excluded: &BTreeSet<String>,
) -> Result<Vec<Edition>, ThrustError> {
    at_tables_without(root, when, None, &["airports", "routes", "procedures"], excluded)
}

/// As [`at`], for one country only (the name of its folder) if given.
pub fn at_country(
    root: &Path,
    when: Option<DateTime<Utc>>,
    country: Option<&str>,
) -> Result<Vec<Edition>, ThrustError> {
    at_tables(root, when, country, &["airports", "routes", "procedures"])
}

/// The editions of the airspaces to use at a date (as [`at`]), for one
/// country only if given; the countries without airspaces are left aside.
pub fn airspaces_at(
    root: &Path,
    when: Option<DateTime<Utc>>,
    country: Option<&str>,
) -> Result<Vec<Edition>, ThrustError> {
    at_tables(root, when, country, &["airspaces"])
}

/// The editions to use at a date for the tables named (as [`at`]): with
/// airports, routes or procedures, the points of each edition used (or the
/// points alone, when a country has none of these).
pub fn at_tables(
    root: &Path,
    when: Option<DateTime<Utc>>,
    country: Option<&str>,
    tables: &[&str],
) -> Result<Vec<Edition>, ThrustError> {
    at_tables_without(root, when, country, tables, &BTreeSet::new())
}

/// As [`at_tables`], without the countries named.
fn at_tables_without(
    root: &Path,
    when: Option<DateTime<Utc>>,
    country: Option<&str>,
    tables: &[&str],
    excluded: &BTreeSet<String>,
) -> Result<Vec<Edition>, ThrustError> {
    let navigation = tables
        .iter()
        .any(|t| ["airports", "routes", "procedures", "points"].contains(t));
    // the editions are named after their effective date (YYYY-MM-DD)
    let now = || {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default();
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    };
    let day = when.unwrap_or_else(now).format("%Y-%m-%d").to_string();
    let mut result = vec![];
    for (name, available) in editions(root) {
        if country.is_some_and(|c| c != name) || excluded.contains(&name) {
            continue;
        }
        let mut order: Vec<&(String, PathBuf)> = available.iter().filter(|(d, _)| *d <= day).rev().collect();
        order.extend(available.iter().filter(|(d, _)| *d > day));
        let mut manifests: HashMap<PathBuf, Manifest> = HashMap::new();
        let mut chosen: BTreeMap<PathBuf, BTreeSet<&str>> = BTreeMap::new();
        let mut wanted: Vec<&str> = tables.iter().copied().filter(|t| *t != "points").collect();
        if navigation {
            wanted.push("points");
        }
        for table in wanted {
            // the points alone, for a country without the other tables
            if table == "points" && chosen.values().flatten().any(|t| *t != "airspaces") {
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
            if tables.iter().any(|t| *t != "airspaces") {
                tables.insert("points");
            }
            let tables: Vec<&str> = tables.into_iter().collect();
            result.push(read(&path, Some(&tables))?);
        }
    }
    Ok(result)
}

impl AirwayDatabase {
    /// The database of the archives of aiploader in a folder, in effect at a
    /// time (now if `None`).
    pub fn from_aiploader(root: &Path, when: Option<DateTime<Utc>>) -> Result<Self, ThrustError> {
        Self::from_aiploader_without(root, when, &BTreeSet::new())
    }

    /// As [`Self::from_aiploader`], without the countries named (the names
    /// of their folders).
    pub fn from_aiploader_without(
        root: &Path,
        when: Option<DateTime<Utc>>,
        excluded: &BTreeSet<String>,
    ) -> Result<Self, ThrustError> {
        // one database per edition, merged: the points of the same name at
        // the borders (OTBOR in Turkmenistan and Uzbekistan) are one point
        let mut database = AirwayDatabase::default();
        for edition in at_without(root, when, excluded)? {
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
        let points: HashMap<&str, &Point> = edition.points.iter().map(|p| (p.id.as_str(), p)).collect();
        let point = |id: &str| {
            points.get(id).map(|p| {
                (
                    p.ident.clone(),
                    records_kind(&p.kind).to_string(),
                    p.latitude,
                    p.longitude,
                )
            })
        };
        for (i, procedure) in edition.procedures.iter().enumerate() {
            if !procedure.is_sid_or_star() {
                continue;
            }
            let fixes = procedure
                .legs
                .iter()
                .map(|leg| leg.fix.as_ref().and_then(|id| references.get(id.as_str()).cloned()))
                .collect();
            self.add_procedure(
                &format!("{prefix}{}/{}/{i}", procedure.airport, procedure.designator),
                procedure.record("aiploader", point),
                airports.get(&procedure.airport).cloned(),
                fixes,
            );
        }
        self.fill_database_designators();
    }
}

/// The kind of the record of a point: `fix`, `airport` or `navaid`.
pub(crate) fn records_kind(kind: &str) -> &'static str {
    match kind {
        "waypoint" => "fix",
        "airport" => "airport",
        _ => "navaid",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::eurocontrol::database::ResolvedPoint;
    use crate::data::field15::Field15Parser;

    fn day(d: &str) -> DateTime<Utc> {
        crate::data::airac::day_start(chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap())
    }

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
    fn editions_by_region() {
        let folder = std::env::temp_dir().join(format!("thrust-aiploader-regions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let content = |country: &str, day: &str| manifest(country, day, "{}");
        for (path, country, day) in [
            ("asia/korea", "korea", "2026-12-10"),
            ("asia/korea", "korea", "2026-12-23"),
            ("asia/korea/old", "korea", "2026-11-26"), // not a country
            ("eurocontrol/latvia", "latvia", "2026-11-26"),
            ("japan", "japan", "2026-11-26"), // the former layout
        ] {
            archive(&folder, path, day, &[("manifest", &content(country, day))]);
        }
        let found: Vec<_> = editions(&folder)
            .into_iter()
            .map(|(country, list)| (country, list.len()))
            .collect();
        let expected = [("japan", 1), ("korea", 2), ("latvia", 1)];
        assert_eq!(found, expected.map(|(c, n)| (c.to_string(), n)));
        assert!(editions(&folder)["korea"][1]
            .1
            .ends_with("asia/korea/2026-12-23.tar.zst"));
        std::fs::remove_dir_all(&folder).unwrap();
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
        let used = at(&folder, Some(day("2026-12-01"))).unwrap();
        let dates: Vec<_> = used
            .iter()
            .map(|e| (e.manifest.effective.as_str(), e.routes.len(), e.airports.len()))
            .collect();
        assert_eq!(dates, vec![("2025-10-02", 1, 0), ("2026-01-22", 0, 1)]);

        let database = AirwayDatabase::from_aiploader(&folder, Some(day("2026-12-01"))).unwrap();
        let segments = database.enrich_route(Field15Parser::parse("OTBOR N147 BORIS"));
        assert_eq!(segments.len(), 2);
        assert!(segments.iter().all(|s| s.name.as_deref() == Some("N147")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn short_and_long_designators() {
        let folder = std::env::temp_dir().join(format!("thrust-aiploader-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let points = r#"[
            {"id": "XAC", "ident": "XAC", "kind": "VORTAC", "latitude": 34.72, "longitude": 139.39},
            {"id": "ANZAC", "ident": "ANZAC", "kind": "waypoint", "latitude": 35.0, "longitude": 139.6},
            {"id": "RJTT", "ident": "RJTT", "kind": "airport", "latitude": 35.55, "longitude": 139.78},
            {"id": "IDKEX", "ident": "IDKEX", "kind": "waypoint", "latitude": 34.9, "longitude": 139.9}
        ]"#;
        let legs = |fixes: &[&str]| {
            fixes
                .iter()
                .enumerate()
                .map(|(i, f)| format!(r#"{{"sequence": {}, "path": "TF", "fix": "{f}"}}"#, i + 1))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let procedures = format!(
            r#"[
            {{"airport": "RJTT", "kind": "STAR", "designator": "OSHIMA1A", "database_designator": "XAC1A",
              "name": "OSHIMA 1A ARRIVAL", "runways": ["34L"], "legs": [{}]}},
            {{"airport": "RJTT", "kind": "SID", "designator": "IDKEX5Y", "runways": ["34R"], "legs": [{}]}}
        ]"#,
            legs(&["XAC", "ANZAC"]),
            legs(&["ANZAC", "IDKEX"])
        );
        archive(
            &folder,
            "japan",
            "2026-12-24",
            &[
                (
                    "manifest",
                    &manifest("japan", "2026-12-24", r#"{"points": 4, "procedures": 2}"#),
                ),
                ("points", points),
                (
                    "airports",
                    r#"[{"icao": "RJTT", "latitude": 35.55, "longitude": 139.78}]"#,
                ),
                ("procedures", &procedures),
            ],
        );
        let used = at(&folder, Some(day("2026-12-24"))).unwrap();
        let records = crate::data::records::edition_records(&used.iter().collect::<Vec<_>>(), "aiploader");
        let names: Vec<_> = records
            .procedures
            .iter()
            .map(|p| (p.designator.as_str(), p.database_designator.as_deref()))
            .collect();
        // given by the source, derived (ARINC 424)
        assert_eq!(names, [("OSHIMA1A", Some("XAC1A")), ("IDKEX5Y", Some("IDKE5Y"))]);

        // a route of field 15 with either name
        let name = |p: &ResolvedPoint| match p {
            ResolvedPoint::Navaid(n) => n.name.clone(),
            ResolvedPoint::DesignatedPoint(d) => Some(d.designator.clone()),
            ResolvedPoint::AirportHeliport(a) => Some(a.icao.clone()),
            _ => None,
        };
        let database = AirwayDatabase::from_aiploader(&folder, Some(day("2026-12-24"))).unwrap();
        for route in ["ANZAC XAC XAC1A", "ANZAC XAC OSHIMA1A"] {
            let segments = database.enrich_route(Field15Parser::parse(route));
            let last = segments.last().unwrap();
            assert_eq!(name(&last.end).as_deref(), Some("ANZAC"), "{route}");
            assert!(segments.iter().any(|s| name(&s.start).as_deref() == Some("XAC")));
        }
        for route in ["IDKE5Y IDKEX", "IDKEX5Y IDKEX"] {
            let segments = database.enrich_route_with_airports(Field15Parser::parse(route), Some("RJTT"), None);
            let points: Vec<_> = segments.iter().flat_map(|s| [name(&s.start), name(&s.end)]).collect();
            assert_eq!(
                points,
                [Some("ANZAC".to_string()), Some("IDKEX".to_string())],
                "{route}"
            );
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn airspaces() {
        let folder = std::env::temp_dir().join(format!("thrust-aiploader-airspaces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let ring = "[[1.0, 43.0], [2.0, 43.0], [2.0, 44.0], [1.0, 43.0]]";
        let airspaces = format!(
            r#"[
            {{"id": "SIV TOULOUSE", "type": "SIV", "name": "TOULOUSE", "designator": "LFBOFS1",
              "volumes": [{{"lower": {{"text": "SFC", "value": 0, "unit": "FT", "reference": "SFC"}},
                           "upper": {{"text": "FL 115", "value": 115, "unit": "FL", "reference": "STD"}},
                           "boundary": [], "polygon": {ring}, "hours": "H24"}}]}},
            {{"id": "TMA TOULOUSE", "type": "TMA", "name": "TOULOUSE", "designator": "LFBO",
              "volumes": [{{"part": "1.1", "designator": "LFBO1.1", "class": "D",
                           "lower": {{"text": "1500ft ASFC", "value": 1500, "unit": "FT", "reference": "SFC"}},
                           "upper": {{"text": "3000ft AMSL", "value": 3000, "unit": "FT", "reference": "MSL",
                                      "alternatives": [{{"text": "FL 065", "value": 65, "unit": "FL", "reference": "STD"}}]}},
                           "boundary": [], "polygon": {ring}, "approximate": "borders as straight lines"}},
                          {{"part": "2", "lower": {{"text": "FL 065", "value": 65, "unit": "FL", "reference": "STD"}},
                           "upper": {{"text": "UNL", "reference": "UNL"}},
                           "boundary": [], "polygon": {ring}}}]}},
            {{"id": "AER 9013", "type": "AER", "name": "9013", "designator": "LF9013",
              "volumes": [{{"point": [2.0269444, 47.0777778], "radius": 0.5, "unit": "NM"}}]}}
        ]"#
        );
        archive(
            &folder,
            "france",
            "2026-11-26",
            &[
                ("manifest", &manifest("france", "2026-11-26", r#"{"airspaces": 2}"#)),
                ("airspaces", &airspaces),
            ],
        );
        // a country without airspaces
        archive(
            &folder,
            "korea",
            "2026-12-10",
            &[
                ("manifest", &manifest("korea", "2026-12-10", r#"{"points": 1}"#)),
                (
                    "points",
                    r#"[{"id": "BOPTA", "ident": "BOPTA", "kind": "waypoint", "latitude": 37.0, "longitude": 127.0}]"#,
                ),
            ],
        );

        let used = airspaces_at(&folder, Some(day("2026-12-01")), None).unwrap();
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].manifest.country, "france");
        assert!(used[0].points.is_empty());
        let [siv, tma, model] = &used[0].airspaces[..] else {
            panic!("three airspaces expected");
        };
        // an airspace defined by a point
        let point = &model.volumes[0];
        assert!(point.polygon.is_empty());
        assert_eq!(point.point, Some([2.0269444, 47.0777778]));
        assert_eq!(point.radius_metres(), Some(926.0));
        assert_eq!(siv.designator.as_deref(), Some("LFBOFS1"));
        assert_eq!(siv.volumes[0].lower_flight_level(), Some(0.0));
        assert_eq!(siv.volumes[0].upper_flight_level(), Some(115.0));
        // the higher of 3000ft AMSL and FL 065; a height as an altitude
        let (part, layer) = (&tma.volumes[0], &tma.volumes[1]);
        assert_eq!(part.lower_flight_level(), Some(15.0));
        assert_eq!(part.upper_flight_level(), Some(65.0));
        assert!(part.approximate && !layer.approximate);
        assert_eq!(layer.upper_flight_level(), None);

        let aixm = tma.to_aixm();
        assert_eq!(aixm.identifier, "TMA TOULOUSE");
        assert_eq!(aixm.designator.as_deref(), Some("LFBO"));
        assert_eq!(aixm.volumes[0].polygon[0], (43.0, 1.0));
        let limit = |v: &AirspaceVolume| {
            (
                v.upper_limit.clone(),
                v.upper_limit_uom.clone(),
                v.upper_limit_reference.clone(),
            )
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(limit(&aixm.volumes[0]), (some("65"), some("FL"), some("STD")));
        assert_eq!(limit(&aixm.volumes[1]), (some("UNL"), some("OTHER"), some("STD")));
        let lower = &siv.to_aixm().volumes[0];
        assert_eq!(lower.lower_limit.as_deref(), Some("GND"));
        let level = AirspaceVolume::flight_level(
            aixm.volumes[0].lower_limit.as_deref(),
            aixm.volumes[0].lower_limit_uom.as_deref(),
        );
        assert_eq!(level, Some(15.0));

        // the navigation data of the folder: the points of Korea only
        let used = at(&folder, Some(day("2026-12-01"))).unwrap();
        assert_eq!(used.len(), 1);
        assert_eq!((used[0].points.len(), used[0].airspaces.len()), (1, 0));
        // the archive in memory
        let bytes = std::fs::read(folder.join("france").join("2026-11-26.tar.zst")).unwrap();
        assert_eq!(read_bytes(&bytes, None).unwrap().airspaces.len(), 3);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
