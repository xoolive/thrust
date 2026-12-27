use crate::error::ThrustError;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
#[cfg(all(not(target_arch = "wasm32"), feature = "net"))]
use std::fs;
use std::fs::File;
#[cfg(all(not(target_arch = "wasm32"), feature = "net"))]
use std::io::Write;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use zip::read::ZipArchive;

pub use crate::data::airac::{airac_code_from_date, effective_date_from_airac_code};

const NASR_BASE_URL: &str = "https://nfdc.faa.gov/webContent/28DaySub";

/// An AIRAC cycle representing a 28-day aeronautical information publication cycle.
///
/// AIRAC cycles are standardized worldwide and used to publish navigation data,
/// airport information, and procedures.
///
/// # Fields
/// * `code` - 4-character AIRAC code in format "YYCC" (e.g., "2508" for 2025 Cycle 08)
/// * `effective_date` - The date when this cycle becomes effective
#[derive(Debug, Clone)]
pub struct AiracCycle {
    pub code: String,
    pub effective_date: chrono::NaiveDate,
}

/// Summary information about a single file in an NASR dataset.
///
/// NASR (National Airspace System Resource) data is distributed as CSV files
/// within ZIP archives, one cycle per archive.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrFileSummary {
    /// Filename within the archive
    pub name: String,
    /// Uncompressed size in bytes
    pub size_bytes: u64,
    /// Compressed size in bytes
    pub compressed_size_bytes: u64,
    /// Number of lines in the CSV file (if detected)
    pub line_count: Option<u64>,
    /// Number of header columns (if detected)
    pub header_columns: Option<usize>,
    /// CSV delimiter character (if detected)
    pub delimiter: Option<String>,
}

/// Summary of all files in an NASR AIRAC cycle.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrCycleSummary {
    /// AIRAC code (e.g., "2508")
    pub airac_code: String,
    /// Effective date in YYYY-MM-DD format
    pub effective_date: String,
    /// Path to the NASR ZIP file
    pub zip_path: String,
    /// List of files contained in the archive
    pub files: Vec<NasrFileSummary>,
}

/// A navigation point (waypoint, navaid, or fix) from FAA NASR data.
///
/// Points are referenced in routes, procedures, and airways.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrPoint {
    /// Unique identifier (e.g., "ORF", "RDBOE")
    pub identifier: String,
    /// Type of point: "NAVAID", "FIX", "AIRPORT", etc.
    pub kind: String,
    /// Latitude in decimal degrees
    pub latitude: f64,
    /// Longitude in decimal degrees
    pub longitude: f64,
    /// Name or description of the point
    pub name: Option<String>,
    /// Additional descriptive text
    pub description: Option<String>,
    /// VHF frequency (for navaids) in MHz
    pub frequency: Option<f64>,
    /// Sub-type classification
    pub point_type: Option<String>,
    /// ICAO region code
    pub region: Option<String>,
    /// The channel of a DME or a TACAN (`CHAN`)
    #[serde(default)]
    pub channel: Option<String>,
    /// The status of a navaid (`NAV_STATUS`: `OPERATIONAL IFR`, `SHUTDOWN`…)
    #[serde(default)]
    pub status: Option<String>,
    /// The hours of a navaid (`OPER_HOURS`)
    #[serde(default)]
    pub hours: Option<String>,
}

/// A segment of an ATS route (airway).
///
/// Airways consist of multiple segments, each defined by a "from" and "to" point.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrAirwaySegment {
    /// Full airway name (e.g., "J500")
    pub airway_name: String,
    /// Airway identifier number
    pub airway_id: String,
    /// Airway designation (letter prefix, e.g., "J")
    pub airway_designation: String,
    /// Location code for this segment
    pub airway_location: Option<String>,
    /// Starting point identifier
    pub from_point: String,
    /// Ending point identifier
    pub to_point: String,
}

/// An airspace boundary from FAA NASR data.
///
/// Airspaces are used for traffic management, approach control, and separation.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrAirspace {
    /// Designator (e.g., "ORF A", "CHO C")
    pub designator: String,
    /// Name of the airspace
    pub name: Option<String>,
    /// Type of special use airspace (`R`, `W`, `A`, `P`, `MOA`, `NSA`)
    pub type_: Option<String>,
    /// Lower limit in flight levels (hundreds of feet; 0 for the ground)
    pub lower: Option<f64>,
    /// Upper limit in flight levels (hundreds of feet; None if unlimited)
    pub upper: Option<f64>,
    /// Boundary polygon as (longitude, latitude) pairs
    pub coordinates: Vec<(f64, f64)>, // (lon, lat)
}

impl NasrAirspace {
    /// The record of the airspace (none for a polygon of less than 3
    /// points).
    pub fn record(&self) -> Option<crate::data::records::AirspaceRecord> {
        (self.coordinates.len() >= 3).then(|| crate::data::records::AirspaceRecord {
            designator: self.designator.clone(),
            name: self.name.clone(),
            type_: self.type_.clone(),
            lower: self.lower,
            upper: self.upper,
            coordinates: self.coordinates.clone(),
            source: "faa_nasr".to_string(),
            ..Default::default()
        })
    }
}

/// A leg (segment) of a SID or STAR procedure.
///
/// Procedures consist of multiple legs that guide aircraft along a defined path.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrProcedureLeg {
    /// Type of procedure: "SID" or "STAR"
    pub procedure_kind: String,
    /// Procedure identifier (e.g., "RCKT2")
    pub procedure_id: String,
    /// Route portion classification
    pub route_portion_type: String,
    /// Name of the route (optional)
    pub route_name: Option<String>,
    /// Body sequence number for this leg
    pub body_seq: Option<i32>,
    /// Sequence within the procedure
    pub point_seq: Option<i32>,
    /// Waypoint identifier for this leg
    pub point: String,
    /// Next waypoint (for multi-point procedures)
    pub next_point: Option<String>,
    /// The code of the transition (`ACONY3.SAPPO`), for a transition
    #[serde(default)]
    pub transition: Option<String>,
    /// The airports and runways served (`BOS/09, BOS/27`, by FAA code)
    #[serde(default)]
    pub airports: Option<String>,
}

/// Complete Field15 navigation data for a single AIRAC cycle.
///
/// This is the result of parsing all navigation-related CSV files from NASR.
/// It contains waypoints, airways, and procedures that can be used to resolve
/// and enrich flight routes encoded in ICAO Field 15 format.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrField15Data {
    /// All navigation points (waypoints, navaids, fixes)
    pub points: Vec<NasrPoint>,
    /// All ATS route segments (airways)
    pub airways: Vec<NasrAirwaySegment>,
    /// SID procedure identifiers
    pub sid_designators: Vec<String>,
    /// STAR procedure identifiers
    pub star_designators: Vec<String>,
    /// All legs for SID procedures
    pub sid_legs: Vec<NasrProcedureLeg>,
    /// All legs for STAR procedures
    pub star_legs: Vec<NasrProcedureLeg>,
}

/// An index for quick lookup of Field15 elements by name.
///
/// This is used to speed up validation and enrichment of flight routes.
#[derive(Debug, Clone, Default)]
pub struct NasrField15Index {
    /// Set of point identifiers and names (uppercase)
    pub point_names: HashSet<String>,
    /// Set of airway names (uppercase)
    pub airway_names: HashSet<String>,
    /// Set of SID identifiers (uppercase)
    pub sid_names: HashSet<String>,
    /// Set of STAR identifiers (uppercase)
    pub star_names: HashSet<String>,
}

impl NasrField15Index {
    pub fn from_data(data: &NasrField15Data) -> Self {
        let mut idx = Self::default();

        for point in &data.points {
            if !point.identifier.is_empty() {
                idx.point_names.insert(point.identifier.to_uppercase());
            }
            if let Some(name) = &point.name {
                if !name.is_empty() {
                    idx.point_names.insert(name.to_uppercase());
                }
            }
        }

        for airway in &data.airways {
            if !airway.airway_name.is_empty() {
                idx.airway_names.insert(airway.airway_name.to_uppercase());
            }
            if !airway.airway_id.is_empty() {
                idx.airway_names.insert(airway.airway_id.to_uppercase());
            }
        }

        for sid in &data.sid_designators {
            idx.sid_names.insert(sid.to_uppercase());
        }
        for star in &data.star_designators {
            idx.star_names.insert(star.to_uppercase());
        }

        idx
    }
}

pub fn cycle_from_airac_code(airac_code: &str) -> Result<AiracCycle, ThrustError> {
    let effective_date = effective_date_from_airac_code(airac_code)?;
    Ok(AiracCycle {
        code: airac_code.to_string(),
        effective_date,
    })
}

pub fn nasr_zip_url_from_airac_code(airac_code: &str) -> Result<String, ThrustError> {
    let cycle = cycle_from_airac_code(airac_code)?;
    Ok(format!(
        "{NASR_BASE_URL}/28DaySubscription_Effective_{}.zip",
        cycle.effective_date.format("%Y-%m-%d")
    ))
}

/// The official name of the NASR subscription file of an effective date:
/// `28DaySubscription_Effective_<YYYY-MM-DD>.zip`.
pub fn nasr_file_name(effective_date: chrono::NaiveDate) -> String {
    format!("28DaySubscription_Effective_{}.zip", effective_date.format("%Y-%m-%d"))
}

/// The effective date in the name of a NASR subscription file
/// (`28DaySubscription_Effective_2026-11-26.zip`), if any.
pub fn nasr_effective_date(file_name: &str) -> Option<chrono::NaiveDate> {
    let stem = file_name
        .strip_suffix(".zip")
        .or_else(|| file_name.strip_suffix(".ZIP"))?;
    let date = stem.rsplit('_').next()?;
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

/// Downloads the NASR subscription file of an AIRAC cycle into a folder
/// (created if needed), under its official name
/// ([`nasr_file_name`]); a file already there is kept. Requires the
/// feature `net`.
pub fn download_nasr<P: AsRef<Path>>(folder: P, airac_code: &str) -> Result<PathBuf, ThrustError> {
    #[cfg(any(target_arch = "wasm32", not(feature = "net")))]
    {
        let _ = (airac_code, folder);
        Err("NASR download is disabled; enable feature 'net' (not on wasm: fetch in JS and pass bytes)".into())
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "net"))]
    {
        let cycle = cycle_from_airac_code(airac_code)?;
        let folder = folder.as_ref();
        fs::create_dir_all(folder)?;
        let output_path = folder.join(nasr_file_name(cycle.effective_date));
        if output_path.exists() {
            return Ok(output_path);
        }
        let url = nasr_zip_url_from_airac_code(airac_code)?;
        let bytes = reqwest::blocking::get(url)?.error_for_status()?.bytes()?;
        // written whole, then renamed: no partial file under the final name
        let partial = output_path.with_extension("zip.part");
        let mut file = File::create(&partial)?;
        file.write_all(&bytes)?;
        drop(file);
        fs::rename(&partial, &output_path)?;
        Ok(output_path)
    }
}

/// The NASR subscription files of a folder
/// (`28DaySubscription_Effective_<YYYY-MM-DD>.zip`), by effective date.
#[derive(Debug, Clone, Default)]
pub struct NasrFiles {
    files: Vec<(chrono::NaiveDate, PathBuf)>,
}

impl NasrFiles {
    /// Lists the NASR subscription files of a folder (an error if the
    /// folder does not exist).
    pub fn open<P: AsRef<Path>>(folder: P) -> Result<Self, ThrustError> {
        let folder = folder.as_ref();
        let entries =
            std::fs::read_dir(folder).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", folder.display())))?;
        let mut files: Vec<(chrono::NaiveDate, PathBuf)> = entries
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| Some((nasr_effective_date(&e.file_name().to_string_lossy())?, e.path())))
            .collect();
        files.sort();
        Ok(NasrFiles { files })
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The files, by effective date.
    pub fn list(&self) -> Vec<(chrono::NaiveDate, PathBuf)> {
        self.files.clone()
    }

    /// The file in effect at a time (see [`crate::data::airac::select`]):
    /// the latest one effective before it, or before them all the earliest
    /// one (`in_effect` false). `None` if there is no file.
    pub fn select(
        &self,
        when: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Option<crate::data::airac::Selected<'_, (chrono::NaiveDate, PathBuf)>> {
        crate::data::airac::select(&self.files, when, |(date, _)| {
            Some(crate::data::airac::day_start(*date))
        })
    }

    /// The file in effect at a time (see [`Self::select`]).
    pub fn at(&self, when: chrono::DateTime<chrono::Utc>) -> Result<PathBuf, ThrustError> {
        self.select(Some(when))
            .map(|s| s.entry.1.clone())
            .ok_or_else(|| ThrustError::FileNotFound("no NASR subscription file".to_string()))
    }

    /// The latest file.
    pub fn latest(&self) -> Result<PathBuf, ThrustError> {
        self.select(None)
            .map(|s| s.entry.1.clone())
            .ok_or_else(|| ThrustError::FileNotFound("no NASR subscription file".to_string()))
    }
}

pub fn parse_nasr_zip_file<P: AsRef<Path>>(path: P) -> Result<Vec<NasrFileSummary>, ThrustError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut summaries = Vec::new();

    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }

        let name = file.name()?.into_owned();
        let size_bytes = file.size();
        let compressed_size_bytes = file.compressed_size();

        let mut summary = NasrFileSummary {
            name: name.clone(),
            size_bytes,
            compressed_size_bytes,
            line_count: None,
            header_columns: None,
            delimiter: None,
        };

        if is_text_like(&name) {
            let (line_count, header_columns, delimiter) = inspect_delimited_content(file)?;
            summary.line_count = Some(line_count);
            summary.header_columns = header_columns;
            summary.delimiter = delimiter.map(|c| c.to_string());
        }

        summaries.push(summary);
    }

    summaries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(summaries)
}

/// A summary of a NASR subscription file: its cycle (from its name) and
/// the files it holds.
pub fn load_nasr_cycle_summary<P: AsRef<Path>>(path: P) -> Result<NasrCycleSummary, ThrustError> {
    let path = path.as_ref();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let effective = nasr_effective_date(&name);
    let files = parse_nasr_zip_file(path)?;
    Ok(NasrCycleSummary {
        airac_code: effective.map(airac_code_from_date).unwrap_or_default(),
        effective_date: effective.map(|d| d.to_string()).unwrap_or_default(),
        zip_path: path.display().to_string(),
        files,
    })
}

pub fn parse_field15_data_from_nasr_zip<P: AsRef<Path>>(path: P) -> Result<NasrField15Data, ThrustError> {
    let mut csv_zip = open_csv_bundle(path)?;
    parse_field15_data_from_csv_bundle(&mut csv_zip)
}

pub fn parse_field15_data_from_nasr_bytes(bytes: &[u8]) -> Result<NasrField15Data, ThrustError> {
    let mut csv_zip = open_csv_bundle_from_bytes(bytes)?;
    parse_field15_data_from_csv_bundle(&mut csv_zip)
}

pub fn parse_airspaces_from_nasr_bytes(bytes: &[u8]) -> Result<Vec<NasrAirspace>, ThrustError> {
    let mut outer = ZipArchive::new(Cursor::new(bytes.to_vec()))?;
    let mut saa_bytes = Vec::new();

    {
        let mut saa_zip = outer.by_name("Additional_Data/AIXM/SAA-AIXM_5_Schema/SaaSubscriberFile.zip")?;
        std::io::copy(&mut saa_zip, &mut saa_bytes)?;
    }

    let mut level1 = ZipArchive::new(Cursor::new(saa_bytes))?;
    let mut sub_bytes = Vec::new();
    {
        let mut sub = level1.by_name("Saa_Sub_File.zip")?;
        std::io::copy(&mut sub, &mut sub_bytes)?;
    }

    let mut level2 = ZipArchive::new(Cursor::new(sub_bytes))?;
    let mut all = Vec::new();
    for i in 0..level2.len() {
        let mut entry = level2.by_index(i)?;
        if !entry.name()?.to_lowercase().ends_with(".xml") {
            continue;
        }
        let mut xml = Vec::new();
        std::io::copy(&mut entry, &mut xml)?;
        all.extend(parse_saa_xml_airspaces(&xml));
    }

    Ok(all)
}

pub type NasrAirportRecord = crate::data::records::AirportRecord;

/// A navigation point of the NASR.
pub type NasrNavpointRecord = crate::data::navaid::NavpointRecord;

pub type NasrAirwayPointRecord = crate::data::records::AirwayPointRecord;

pub type NasrAirwayRecord = crate::data::records::AirwayRecord;

/// A procedure of the NASR (see [`nasr_procedures`]).
pub type NasrProcedureRecord = crate::data::procedures::ProcedureRecord;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NasrResolverData {
    pub airports: Vec<NasrAirportRecord>,
    pub navaids: Vec<NasrNavpointRecord>,
    pub airways: Vec<NasrAirwayRecord>,
    pub procedures: Vec<NasrProcedureRecord>,
    pub airspaces: Vec<NasrAirspace>,
}

/// The fixes and navaids of the NASR (with the type, frequency, channel,
/// status and hours of the navaids), sorted by code, once each (code, type
/// and position).
pub fn nasr_navpoints(points: &[NasrPoint]) -> Vec<NasrNavpointRecord> {
    let fixes: Vec<NasrNavpointRecord> = points
        .iter()
        .filter(|p| p.kind == "FIX")
        .map(|p| {
            NasrNavpointRecord {
                code: normalize_point_code(&p.identifier),
                identifier: p.identifier.to_uppercase(),
                kind: "fix".to_string(),
                name: p.name.clone(),
                latitude: p.latitude,
                longitude: p.longitude,
                description: p.description.clone(),
                frequency: p.frequency,
                point_type: p.point_type.clone(),
                region: p.region.clone(),
                channel: p.channel.clone(),
                status: p.status.clone(),
                hours: p.hours.clone(),
                source: "faa_nasr".to_string(),
                ..Default::default()
            }
            .normalized()
        })
        .collect();

    let mut navaids: Vec<NasrNavpointRecord> = points
        .iter()
        .filter(|p| p.kind == "NAVAID")
        .map(|p| {
            NasrNavpointRecord {
                code: normalize_point_code(&p.identifier),
                identifier: p.identifier.to_uppercase(),
                kind: "navaid".to_string(),
                name: p.name.clone(),
                latitude: p.latitude,
                longitude: p.longitude,
                description: p.description.clone(),
                frequency: p.frequency,
                point_type: p.point_type.clone(),
                region: p.region.clone(),
                channel: p.channel.clone(),
                status: p.status.clone(),
                hours: p.hours.clone(),
                source: "faa_nasr".to_string(),
                ..Default::default()
            }
            .normalized()
        })
        .collect();

    navaids.extend(fixes.iter().cloned());
    navaids.sort_by(|a, b| a.code.cmp(&b.code).then(a.point_type.cmp(&b.point_type)));
    navaids.dedup_by(|a, b| {
        a.code == b.code && a.point_type == b.point_type && a.latitude == b.latitude && a.longitude == b.longitude
    });

    navaids
}

/// The points of the NASR by identifier (`BAF:VOR/DME`) and by code
/// (`BAF`): the first point of a code wins (the fixes, then the navaids,
/// then the airports).
pub fn nasr_point_index(points: &[NasrPoint]) -> HashMap<String, NasrAirwayPointRecord> {
    let mut point_index: HashMap<String, NasrAirwayPointRecord> = HashMap::new();
    for p in points {
        let normalized = normalize_point_code(&p.identifier);
        let record = NasrAirwayPointRecord {
            code: normalized.clone(),
            raw_code: p.identifier.to_uppercase(),
            kind: point_kind(&p.kind),
            latitude: p.latitude,
            longitude: p.longitude,
        };
        point_index.entry(p.identifier.to_uppercase()).or_insert(record.clone());
        point_index.entry(normalized).or_insert(record);
    }

    point_index
}

/// The airways of the NASR: the segments of each airway put end to end,
/// with the points of `point_index` (a point not found is of kind `point`,
/// at (0, 0)).
pub fn nasr_airways(
    point_index: &HashMap<String, NasrAirwayPointRecord>,
    airway_segments: Vec<NasrAirwaySegment>,
) -> Vec<NasrAirwayRecord> {
    let mut grouped: HashMap<String, Vec<NasrAirwayPointRecord>> = HashMap::new();
    for seg in airway_segments {
        let route_name = if seg.airway_id.trim().is_empty() {
            seg.airway_name.clone()
        } else {
            seg.airway_id.clone()
        };
        let entry = grouped.entry(route_name).or_default();

        let from_key = seg.from_point.to_uppercase();
        let to_key = seg.to_point.to_uppercase();
        let from = point_index.get(&from_key).cloned().unwrap_or(NasrAirwayPointRecord {
            code: normalize_point_code(&from_key),
            raw_code: from_key.clone(),
            kind: "point".to_string(),
            latitude: 0.0,
            longitude: 0.0,
        });
        let to = point_index.get(&to_key).cloned().unwrap_or(NasrAirwayPointRecord {
            code: normalize_point_code(&to_key),
            raw_code: to_key.clone(),
            kind: "point".to_string(),
            latitude: 0.0,
            longitude: 0.0,
        });

        if entry.last().map(|x| &x.code) != Some(&from.code) {
            entry.push(from);
        }
        if entry.last().map(|x| &x.code) != Some(&to.code) {
            entry.push(to);
        }
    }

    grouped
        .into_iter()
        .map(|(name, points)| NasrAirwayRecord {
            name,
            source: "faa_nasr".to_string(),
            route_class: None,
            points,
        })
        .collect()
}

pub fn parse_resolver_data_from_nasr_bytes(bytes: &[u8]) -> Result<NasrResolverData, ThrustError> {
    let data = parse_field15_data_from_nasr_bytes(bytes)?;
    let nasr_airspaces = parse_airspaces_from_nasr_bytes(bytes)?;

    let NasrField15Data {
        points,
        airways: airway_segments,
        sid_legs,
        star_legs,
        ..
    } = data;

    let airports: Vec<NasrAirportRecord> = points
        .iter()
        .filter(|p| p.kind == "AIRPORT")
        .map(|p| {
            let code = p.identifier.to_uppercase();
            let iata = if code.len() == 3 { Some(code.clone()) } else { None };
            let icao = if code.len() == 4 { Some(code.clone()) } else { None };

            NasrAirportRecord {
                code,
                iata,
                icao,
                name: p.name.clone(),
                latitude: p.latitude,
                longitude: p.longitude,
                region: p.region.clone(),
                source: "faa_nasr".to_string(),
                kind: None,
            }
        })
        .collect();

    let navaids = nasr_navpoints(&points);

    let point_index = nasr_point_index(&points);
    let airways = nasr_airways(&point_index, airway_segments);

    let procedures = nasr_procedure_records(&points, &point_index, &sid_legs, &star_legs);

    Ok(NasrResolverData {
        airports,
        navaids,
        airways,
        procedures,
        airspaces: nasr_airspaces,
    })
}

/// The SIDs and STARs of a NASR subscription file (see [`nasr_procedures`]),
/// with the ICAO codes of their airports and the positions of their points.
pub fn parse_procedures_from_nasr_zip<P: AsRef<Path>>(path: P) -> Result<Vec<NasrProcedureRecord>, ThrustError> {
    let data = parse_field15_data_from_nasr_zip(path)?;
    let index = nasr_point_index(&data.points);
    Ok(nasr_procedure_records(
        &data.points,
        &index,
        &data.sid_legs,
        &data.star_legs,
    ))
}

fn nasr_procedure_records(
    points: &[NasrPoint],
    point_index: &HashMap<String, NasrAirwayPointRecord>,
    sid_legs: &[NasrProcedureLeg],
    star_legs: &[NasrProcedureLeg],
) -> Vec<NasrProcedureRecord> {
    let icao = nasr_airport_icao(points);
    // the points of each code: several points have the same one (`GWYNN`
    // near San Diego and in Pennsylvania)
    let mut namesakes: HashMap<String, Vec<&NasrPoint>> = HashMap::new();
    for p in points {
        namesakes
            .entry(normalize_point_code(&p.identifier))
            .or_default()
            .push(p);
    }
    nasr_procedures(sid_legs, star_legs)
        .into_iter()
        .map(|(mut record, airport, idents)| {
            // the position of the airport, to choose among namesakes
            let mut last = airport
                .as_ref()
                .and_then(|a| icao.get(a))
                .map(|(_, j)| (points[*j].latitude, points[*j].longitude));
            // the FAA code of the airports without ICAO code (`57C`)
            record.airport = airport.map(|a| icao.get(&a).map(|(code, _)| code.clone()).unwrap_or(a));
            for (leg, ident) in record.legs.iter_mut().zip(&idents) {
                let mut found = point_index
                    .get(ident)
                    .or_else(|| point_index.get(&normalize_point_code(ident)))
                    .cloned();
                // a point more than 2° away from the previous point (or
                // from the airport): the closest namesake, not an airport
                // (the first point of a code is a fix, then a navaid)
                if let (Some(point), Some((lat, lon))) = (found.as_mut(), last) {
                    let distance = |a: f64, b: f64| (a - lat).powi(2) + ((b - lon) * lat.to_radians().cos()).powi(2);
                    let candidates = namesakes
                        .get(&point.code)
                        .filter(|_| distance(point.latitude, point.longitude) > 4.);
                    if let Some(closest) = candidates.and_then(|c| {
                        c.iter().filter(|p| p.kind != "AIRPORT").min_by(|p, q| {
                            distance(p.latitude, p.longitude).total_cmp(&distance(q.latitude, q.longitude))
                        })
                    }) {
                        if distance(closest.latitude, closest.longitude) < distance(point.latitude, point.longitude) {
                            point.kind = point_kind(&closest.kind);
                            point.latitude = closest.latitude;
                            point.longitude = closest.longitude;
                        }
                    }
                }
                if let Some(point) = found {
                    last = Some((point.latitude, point.longitude));
                    leg.fix = Some(point.code.clone());
                    leg.fix_kind = Some(point.kind.clone());
                    leg.latitude = Some(point.latitude);
                    leg.longitude = Some(point.longitude);
                }
            }
            record
        })
        .collect()
}

/// The ICAO codes of the airports of the NASR, by FAA code (`BOS` is
/// `KBOS`), with the index of the airport in the points: the airports of
/// the same position, one of them with a code of four letters.
pub fn nasr_airport_icao(points: &[NasrPoint]) -> HashMap<String, (String, usize)> {
    points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == "AIRPORT")
        .fold(
            HashMap::new(),
            |mut acc: HashMap<(u64, u64), Vec<(usize, String)>>, (i, p)| {
                acc.entry((p.latitude.to_bits(), p.longitude.to_bits()))
                    .or_default()
                    .push((i, p.identifier.trim().to_uppercase()));
                acc
            },
        )
        .into_values()
        .flat_map(|group| {
            let four = group.iter().find(|(_, id)| id.len() == 4).cloned();
            group
                .into_iter()
                .filter_map(move |(_, id)| four.as_ref().map(|(j, four)| (id, (four.clone(), *j))))
        })
        .collect()
}

/// The SIDs and STARs of the NASR (`DP_RTE.csv`, `STAR_RTE.csv`): one record
/// per part and airport, with the FAA code of the airport and the
/// identifier of the point of each leg (the names and positions are left
/// to the caller). A part is a body of the procedure, for the runways it
/// serves (`ARPT_RWY_ASSOC`: `BOS/09`), or a transition (`ACONY3.SAPPO`,
/// for the airports of the bodies); its points in the order of flight
/// (`NEXT_POINT`). The designator is `LBSTA8` for the code `LBSTA8.LBSTA`
/// of a SID, `ROBUC3` for the code `ROBUC.ROBUC3` of a STAR.
pub fn nasr_procedures(
    sid_legs: &[NasrProcedureLeg],
    star_legs: &[NasrProcedureLeg],
) -> Vec<(NasrProcedureRecord, Option<String>, Vec<String>)> {
    use crate::data::procedures::{normalize_runway, ProcedureLeg, SID, STAR};
    type Key = (String, String, String, String, String, String);
    let mut groups: std::collections::BTreeMap<Key, Vec<&NasrProcedureLeg>> = Default::default();
    for leg in sid_legs.iter().chain(star_legs) {
        let field = |v: &Option<String>| v.as_deref().unwrap_or("").trim().to_uppercase();
        let key = (
            leg.procedure_kind.trim().to_uppercase(),
            leg.procedure_id.trim().to_uppercase(),
            leg.route_portion_type.trim().to_uppercase(),
            field(&leg.route_name),
            leg.body_seq.unwrap_or(0).to_string(),
            field(&leg.transition),
        );
        groups.entry(key).or_default().push(leg);
    }
    let parse_airports = |text: &str| -> Vec<(String, Option<String>)> {
        text.split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|a| {
                let mut parts = a.split('/');
                let airport = parts.next().unwrap_or("").trim().to_uppercase();
                (airport, parts.next().map(normalize_runway).filter(|r| !r.is_empty()))
            })
            .collect()
    };
    // the airports of the bodies of each procedure, for its transitions
    let mut served: HashMap<(String, String), Vec<String>> = HashMap::new();
    for ((kind, code, portion, ..), legs) in &groups {
        if portion == "TRANSITION" {
            continue;
        }
        let list = served.entry((kind.clone(), code.clone())).or_default();
        for leg in legs {
            for (airport, _) in parse_airports(leg.airports.as_deref().unwrap_or("")) {
                if !list.contains(&airport) {
                    list.push(airport);
                }
            }
        }
    }
    let mut out = vec![];
    for ((kind, code, portion, route_name, _, transition), mut legs) in groups {
        let sid = kind == SID;
        legs.sort_by_key(|leg| leg.point_seq.unwrap_or(0));
        // the points in the order of flight
        let reversed = legs.len() > 1
            && legs[1].next_point.as_deref().map(str::trim) == Some(legs[0].point.trim())
            && legs[0].next_point.as_deref().map(str::trim) != Some(legs[1].point.trim());
        // a body named from its first point to its last (`CLAWW-LBSTA`)
        // listed the other way: the SIDs of the CSV files until 2026-08
        // (LBSTA, SHAUN, CLMPP, CLAWW), in the order of flight since
        let named_backwards = route_name.split_once('-').is_some_and(|(first, last)| {
            let (first, last) = (first.trim(), last.trim());
            first != last
                && legs.first().is_some_and(|l| l.point.trim().eq_ignore_ascii_case(last))
                && legs.last().is_some_and(|l| l.point.trim().eq_ignore_ascii_case(first))
        });
        if reversed || named_backwards {
            legs.reverse();
        }
        let idents: Vec<String> = legs.iter().map(|l| l.point.trim().to_uppercase()).collect();
        let parts: Vec<&str> = code.split('.').collect();
        let designator = if sid {
            parts[0]
        } else {
            parts.get(1).unwrap_or(&parts[0])
        }
        .to_string();
        let transition_name = (portion == "TRANSITION").then(|| {
            let name = transition
                .split('.')
                .find(|p| !p.is_empty() && *p != designator)
                .map(String::from);
            name.unwrap_or_else(|| route_name.split_whitespace().next().unwrap_or(&route_name).to_string())
        });
        // a transition the other way (the CSV files until 2026-08): that of
        // a SID ends at its point (ACONY3, SAPPO), that of a STAR starts
        // there
        let mut idents = idents;
        if let Some(name) = &transition_name {
            let at = |i: Option<&String>| i.is_some_and(|i| i.eq_ignore_ascii_case(name));
            let (start, end) = (at(idents.first()), at(idents.last()));
            if (sid && start && !end) || (!sid && end && !start) {
                idents.reverse();
            }
        }
        let mut airports: Vec<(String, Vec<String>)> = vec![];
        if transition_name.is_some() {
            for airport in served.get(&(kind.clone(), code.clone())).cloned().unwrap_or_default() {
                airports.push((airport, vec![]));
            }
        } else {
            for leg in &legs {
                for (airport, runway) in parse_airports(leg.airports.as_deref().unwrap_or("")) {
                    let i = match airports.iter().position(|(a, _)| *a == airport) {
                        Some(i) => i,
                        None => {
                            airports.push((airport, vec![]));
                            airports.len() - 1
                        }
                    };
                    if let Some(runway) = runway {
                        if !airports[i].1.contains(&runway) {
                            airports[i].1.push(runway);
                        }
                    }
                }
            }
        }
        let record = NasrProcedureRecord {
            kind: if sid { SID } else { STAR }.to_string(),
            designator,
            database_designator: None,
            airport: None,
            runways: vec![],
            transition: transition_name,
            source: "faa_nasr".to_string(),
            legs: idents
                .iter()
                .enumerate()
                .map(|(i, ident)| ProcedureLeg {
                    sequence: i as u32 + 1,
                    fix: Some(ident.clone()),
                    ..Default::default()
                })
                .collect(),
        };
        if airports.is_empty() {
            out.push((record, None, idents));
            continue;
        }
        for (airport, runways) in airports {
            let mut record = record.clone();
            record.runways = runways;
            out.push((record, Some(airport), idents.clone()));
        }
    }
    out
}

fn normalize_point_code(value: &str) -> String {
    value.split(':').next().unwrap_or(value).to_uppercase()
}

fn point_kind(kind: &str) -> String {
    match kind {
        "FIX" => "fix".to_string(),
        "NAVAID" => "navaid".to_string(),
        "AIRPORT" => "airport".to_string(),
        _ => "point".to_string(),
    }
}

fn parse_field15_data_from_csv_bundle(
    csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>,
) -> Result<NasrField15Data, ThrustError> {
    let points = parse_points(csv_zip)?;
    let airways = parse_airways(csv_zip)?;
    let sid_designators = parse_designators(csv_zip, "DP_BASE.csv", &["DP_NAME", "DP_COMPUTER_CODE"])?;
    let star_designators = parse_designators(csv_zip, "STAR_BASE.csv", &["ARRIVAL_NAME", "STAR_COMPUTER_CODE"])?;
    let sid_legs = parse_procedure_legs(csv_zip, "DP_RTE.csv", "SID")?;
    let star_legs = parse_procedure_legs(csv_zip, "STAR_RTE.csv", "STAR")?;

    Ok(NasrField15Data {
        points,
        airways,
        sid_designators,
        star_designators,
        sid_legs,
        star_legs,
    })
}

fn open_csv_bundle_from_bytes(bytes: &[u8]) -> Result<ZipArchive<Cursor<Vec<u8>>>, ThrustError> {
    let mut outer = ZipArchive::new(Cursor::new(bytes.to_vec()))?;

    for i in 0..outer.len() {
        let mut entry = outer.by_index(i)?;
        let name = entry.name()?.into_owned();
        if name.starts_with("CSV_Data/") && name.ends_with("_CSV.zip") {
            let mut inner_bytes = Vec::new();
            std::io::copy(&mut entry, &mut inner_bytes)?;
            return Ok(ZipArchive::new(Cursor::new(inner_bytes))?);
        }
    }

    Err("CSV bundle not found in NASR zip".into())
}

fn open_csv_bundle<P: AsRef<Path>>(path: P) -> Result<ZipArchive<Cursor<Vec<u8>>>, ThrustError> {
    let file = File::open(path)?;
    let mut outer = ZipArchive::new(file)?;

    for i in 0..outer.len() {
        let mut entry = outer.by_index(i)?;
        let name = entry.name()?.into_owned();
        if name.starts_with("CSV_Data/") && name.ends_with("_CSV.zip") {
            let mut bytes = Vec::new();
            std::io::copy(&mut entry, &mut bytes)?;
            return Ok(ZipArchive::new(Cursor::new(bytes))?);
        }
    }

    Err("CSV bundle not found in NASR zip".into())
}

/// A vertical limit of a special use airspace in flight levels (hundreds of
/// feet): `GND` (or `SFC`) is 0, a value in feet or metres is converted
/// (heights above the surface as altitudes), `UNL` (or a limit not read) is
/// `None`.
pub fn saa_flight_level(value: &str, uom: Option<&str>) -> Option<f64> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("GND") || value.eq_ignore_ascii_case("SFC") {
        return Some(0.0);
    }
    let number = value.parse::<f64>().ok()?;
    match uom.map(|u| u.trim().to_uppercase()).as_deref() {
        Some("FL") => Some(number),
        Some("FT") => Some(number / 100.0),
        Some("M") => Some(number / 0.3048 / 100.0),
        _ => None,
    }
}

/// The type of a special use airspace, as the prefix of its designator
/// (and as in the open data of the FAA): `R`, `W`, `A`, `P`, `MOA`, `NSA`.
fn sua_type(code: &str) -> String {
    match code {
        "RA" => "R",
        "WA" => "W",
        "AA" => "A",
        "PA" => "P",
        other => other,
    }
    .to_string()
}

/// The points of an arc of the SAA files: around a center (longitude,
/// latitude), a radius in metres, from the start angle to the end angle,
/// angles counterclockwise from the east (as in GML, not bearings).
fn saa_arc(center: (f64, f64), radius: f64, start: f64, end: f64) -> Vec<(f64, f64)> {
    use crate::data::core::aixm51::geometry::destination;
    let steps = ((end - start).abs() / 5.0).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|i| {
            let angle = start + (end - start) * i as f64 / steps as f64;
            let (lat, lon) = destination(center.1, center.0, 90.0 - angle, radius);
            (lon, lat)
        })
        .collect()
}

fn saa_metres(value: f64, uom: Option<&str>) -> f64 {
    match uom.map(|u| u.to_uppercase()).as_deref() {
        Some("NM") | Some("[NMI_I]") => value * 1852.0,
        Some("KM") => value * 1000.0,
        Some("FT") => value * 0.3048,
        Some("MI") => value * 1609.344,
        _ => value,
    }
}

/// The special use airspaces of a file of the SAA subscription (AIXM 5.0):
/// one record per volume, with its limits in flight levels (see
/// [`saa_flight_level`]) and its boundary as (longitude, latitude), arcs
/// and circles drawn. The volumes subtracted from an airspace (`SUBTR`)
/// are left aside: its other volumes cover a bit more than the airspace.
fn parse_saa_xml_airspaces(xml: &[u8]) -> Vec<NasrAirspace> {
    fn local(name: &str) -> String {
        name.rsplit(':').next().unwrap_or_default().to_string()
    }
    fn attribute(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
        e.attributes()
            .flatten()
            .find(|a| local(a.key.as_ref()) == key)
            .map(|a| a.value.to_string())
    }
    fn positions(text: &str) -> Vec<(f64, f64)> {
        let numbers: Vec<f64> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        numbers.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b)).collect()
    }

    #[derive(Default)]
    struct Volume {
        lower: Option<f64>,
        upper: Option<f64>,
        ring: Vec<(f64, f64)>,
        subtracted: bool,
    }
    #[derive(Default)]
    struct Arc {
        center: Option<(f64, f64)>,
        radius: f64,
        start: f64,
        end: f64,
        circle: bool,
    }

    let mut reader = Reader::from_reader(Cursor::new(xml));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();

    // the element being read, its attributes of interest
    let mut stack: Vec<String> = Vec::new();
    let mut uom: Option<String> = None;
    let mut in_airspace = false;
    let (mut designator, mut name, mut type_): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    let mut operation = String::new();
    let mut volumes: Vec<Volume> = Vec::new();
    let mut volume: Option<Volume> = None;
    let mut arc: Option<Arc> = None;
    // a limit as read: its value and unit
    type Read = Option<(String, Option<String>)>;
    let (mut lower, mut upper): (Read, Read) = (None, None);

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = local(e.name().as_ref());
                match tag.as_str() {
                    "Airspace" => {
                        in_airspace = true;
                        (designator, name, type_) = (None, None, None);
                        volumes.clear();
                    }
                    "AirspaceGeometryComponent" => operation.clear(),
                    "AirspaceVolume" if in_airspace => {
                        volume = Some(Volume {
                            subtracted: operation.eq_ignore_ascii_case("SUBTR"),
                            ..Default::default()
                        });
                        (lower, upper) = (None, None);
                    }
                    "ArcByCenterPoint" | "CircleByCenterPoint" => {
                        arc = Some(Arc {
                            circle: tag == "CircleByCenterPoint",
                            end: 360.0,
                            ..Default::default()
                        })
                    }
                    _ => {}
                }
                uom = attribute(&e, "uom");
                stack.push(tag);
            }
            Ok(Event::Text(t)) if in_airspace => {
                let text: String = AsRef::<str>::as_ref(&t).to_string();
                let parent = stack.get(stack.len().wrapping_sub(2)).map(String::as_str);
                match stack.last().map(String::as_str) {
                    Some("designator") if parent == Some("AirspaceTimeSlice") => designator = Some(text),
                    Some("name") if parent == Some("AirspaceTimeSlice") => name = Some(text),
                    Some("suaType") => type_ = Some(sua_type(text.trim())),
                    Some("operation") => operation = text.trim().to_string(),
                    Some("lowerLimit") if volume.is_some() => lower = Some((text, uom.clone())),
                    Some("upperLimit") if volume.is_some() => upper = Some((text, uom.clone())),
                    Some("radius") => {
                        if let Some(a) = arc.as_mut() {
                            a.radius = saa_metres(text.trim().parse().unwrap_or(0.0), uom.as_deref());
                        }
                    }
                    Some("startAngle") => {
                        if let Some(a) = arc.as_mut() {
                            a.start = text.trim().parse().unwrap_or(0.0);
                        }
                    }
                    Some("endAngle") => {
                        if let Some(a) = arc.as_mut() {
                            a.end = text.trim().parse().unwrap_or(360.0);
                        }
                    }
                    Some("pos") | Some("posList") => {
                        // only the exterior ring of the volume
                        let exterior = stack.iter().any(|t| t == "exterior");
                        if let (Some(v), true) = (volume.as_mut(), exterior) {
                            match arc.as_mut() {
                                Some(a) => a.center = positions(&text).first().copied(),
                                None => v.ring.extend(positions(&text)),
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let tag = local(e.name().as_ref());
                stack.pop();
                match tag.as_str() {
                    "ArcByCenterPoint" | "CircleByCenterPoint" => {
                        if let (Some(a), Some(v)) = (arc.take(), volume.as_mut()) {
                            if let Some(center) = a.center {
                                let (start, end) = if a.circle { (0.0, 360.0) } else { (a.start, a.end) };
                                v.ring.extend(saa_arc(center, a.radius, start, end));
                            }
                        }
                    }
                    "AirspaceVolume" => {
                        if let Some(mut v) = volume.take() {
                            let level = |l: &Option<(String, Option<String>)>| {
                                l.as_ref()
                                    .and_then(|(value, uom)| saa_flight_level(value, uom.as_deref()))
                            };
                            v.lower = level(&lower);
                            v.upper = level(&upper);
                            volumes.push(v);
                        }
                    }
                    "Airspace" if in_airspace => {
                        if let Some(des) = designator.clone().or_else(|| name.clone()) {
                            for v in volumes.drain(..) {
                                if v.subtracted || v.ring.len() < 3 {
                                    continue;
                                }
                                let mut ring = v.ring;
                                if ring.first() != ring.last() {
                                    ring.push(ring[0]);
                                }
                                out.push(NasrAirspace {
                                    designator: des.clone(),
                                    name: name.clone(),
                                    type_: type_.clone(),
                                    lower: v.lower,
                                    upper: v.upper,
                                    coordinates: ring,
                                });
                            }
                        }
                        in_airspace = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    out
}

fn parse_points(csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>) -> Result<Vec<NasrPoint>, ThrustError> {
    let mut points = Vec::new();

    for row in read_csv_rows(csv_zip, "FIX_BASE.csv")? {
        if let (Some(id), Some(lat), Some(lon)) = (
            row.get("FIX_ID").map(|x| x.trim()).filter(|x| !x.is_empty()),
            parse_f64(row.get("LAT_DECIMAL")),
            parse_f64(row.get("LONG_DECIMAL")),
        ) {
            points.push(NasrPoint {
                identifier: id.to_string(),
                kind: "FIX".to_string(),
                latitude: lat,
                longitude: lon,
                name: Some(id.to_string()),
                description: None,
                frequency: None,
                point_type: row
                    .get("FIX_USE_CODE")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                region: row
                    .get("ICAO_REGION_CODE")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                ..Default::default()
            });
        }
    }

    for row in read_csv_rows(csv_zip, "NAV_BASE.csv")? {
        if let (Some(id), Some(lat), Some(lon)) = (
            row.get("NAV_ID").map(|x| x.trim()).filter(|x| !x.is_empty()),
            parse_f64(row.get("LAT_DECIMAL")),
            parse_f64(row.get("LONG_DECIMAL")),
        ) {
            let nav_type = row.get("NAV_TYPE").map(|x| x.trim()).unwrap_or("");
            let base_name = row.get("NAME").map(|x| x.trim()).filter(|x| !x.is_empty());
            let city = row.get("CITY").map(|x| x.trim()).filter(|x| !x.is_empty());
            let description = match (base_name, city) {
                (Some(name), Some(city_name)) => {
                    Some(format!("{} {} {}", name, city_name, nav_type).trim().to_string())
                }
                (Some(name), None) => Some(format!("{} {}", name, nav_type).trim().to_string()),
                _ => None,
            };
            points.push(NasrPoint {
                identifier: format!("{}:{}", id, nav_type),
                kind: "NAVAID".to_string(),
                latitude: lat,
                longitude: lon,
                name: row.get("NAME").map(|x| x.trim().to_string()).filter(|x| !x.is_empty()),
                description,
                frequency: parse_f64(row.get("FREQ")),
                point_type: Some(nav_type.to_string()),
                region: row
                    .get("REGION_CODE")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                channel: text(row.get("CHAN")),
                status: text(row.get("NAV_STATUS")),
                hours: text(row.get("OPER_HOURS")),
            });
        }
    }

    for row in read_csv_rows(csv_zip, "APT_BASE.csv")? {
        let lat = parse_f64(row.get("LAT_DECIMAL"));
        let lon = parse_f64(row.get("LONG_DECIMAL"));
        if let (Some(lat), Some(lon)) = (lat, lon) {
            for id in [row.get("ARPT_ID"), row.get("ICAO_ID")]
                .into_iter()
                .flatten()
                .map(|x| x.trim())
                .filter(|x| !x.is_empty())
            {
                points.push(NasrPoint {
                    identifier: id.to_string(),
                    kind: "AIRPORT".to_string(),
                    latitude: lat,
                    longitude: lon,
                    name: row
                        .get("ARPT_NAME")
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty()),
                    description: None,
                    frequency: None,
                    point_type: None,
                    region: row
                        .get("REGION_CODE")
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty()),
                    ..Default::default()
                });
            }
        }
    }

    Ok(points)
}

/// A field of a CSV row, trimmed, if not empty.
fn text(value: Option<&String>) -> Option<String> {
    value.map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

fn parse_airways(csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>) -> Result<Vec<NasrAirwaySegment>, ThrustError> {
    let mut segments = Vec::new();

    for row in read_csv_rows(csv_zip, "AWY_BASE.csv")? {
        let airway_id = row.get("AWY_ID").map(|x| x.trim()).unwrap_or("");
        let airway_designation = row.get("AWY_DESIGNATION").map(|x| x.trim()).unwrap_or("");
        let airway_string = row.get("AIRWAY_STRING").map(|x| x.trim()).unwrap_or("");
        if airway_id.is_empty() || airway_string.is_empty() {
            continue;
        }

        let points = airway_string
            .split_whitespace()
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>();

        for window in points.windows(2) {
            if let [from, to] = window {
                segments.push(NasrAirwaySegment {
                    airway_name: build_airway_name(airway_designation, airway_id),
                    airway_id: airway_id.to_string(),
                    airway_designation: airway_designation.to_string(),
                    airway_location: row
                        .get("AWY_LOCATION")
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty()),
                    from_point: (*from).to_string(),
                    to_point: (*to).to_string(),
                });
            }
        }
    }

    Ok(segments)
}

fn parse_designators(
    csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>,
    filename: &str,
    fields: &[&str],
) -> Result<Vec<String>, ThrustError> {
    let mut set = HashSet::new();
    for row in read_csv_rows(csv_zip, filename)? {
        for field in fields {
            if let Some(value) = row.get(*field).map(|x| x.trim()).filter(|x| !x.is_empty()) {
                for token in normalize_designator_candidates(value) {
                    set.insert(token);
                }
            }
        }
    }
    let mut out = set.into_iter().collect::<Vec<_>>();
    out.sort();
    Ok(out)
}

fn normalize_designator_candidates(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return out;
    }

    out.push(trimmed.to_string());

    let before_dot = trimmed.split('.').next().unwrap_or(trimmed).trim();
    if !before_dot.is_empty() {
        out.push(before_dot.to_string());
    }

    let compact = before_dot
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>();
    if !compact.is_empty() {
        out.push(compact);
    }

    out.sort();
    out.dedup();
    out
}

fn build_airway_name(designation: &str, airway_id: &str) -> String {
    if designation.is_empty() {
        return airway_id.to_string();
    }
    if airway_id.starts_with(designation) {
        airway_id.to_string()
    } else {
        format!("{}{}", designation, airway_id)
    }
}

fn parse_procedure_legs(
    csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>,
    filename: &str,
    kind: &str,
) -> Result<Vec<NasrProcedureLeg>, ThrustError> {
    let rows = read_csv_rows(csv_zip, filename)?;
    let mut legs = rows
        .into_iter()
        .filter_map(|row| {
            let point = row.get("POINT").map(|x| x.trim().to_string()).unwrap_or_default();
            if point.is_empty() {
                return None;
            }

            let procedure_id = row
                .get("DP_COMPUTER_CODE")
                .or_else(|| row.get("STAR_COMPUTER_CODE"))
                .map(|x| x.trim().to_string())
                .unwrap_or_default();

            if procedure_id.is_empty() {
                return None;
            }

            Some(NasrProcedureLeg {
                procedure_kind: kind.to_string(),
                procedure_id,
                route_portion_type: row
                    .get("ROUTE_PORTION_TYPE")
                    .map(|x| x.trim().to_string())
                    .unwrap_or_default(),
                route_name: row
                    .get("ROUTE_NAME")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                body_seq: parse_i32(row.get("BODY_SEQ")),
                point_seq: parse_i32(row.get("POINT_SEQ")),
                point,
                next_point: row
                    .get("NEXT_POINT")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                transition: row
                    .get("TRANSITION_COMPUTER_CODE")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
                airports: row
                    .get("ARPT_RWY_ASSOC")
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()),
            })
        })
        .collect::<Vec<_>>();

    legs.sort_by_key(|leg| {
        (
            leg.procedure_id.clone(),
            leg.body_seq.unwrap_or(0),
            leg.point_seq.unwrap_or(0),
        )
    });
    Ok(legs)
}

fn read_csv_rows(
    csv_zip: &mut ZipArchive<Cursor<Vec<u8>>>,
    filename: &str,
) -> Result<Vec<HashMap<String, String>>, ThrustError> {
    let file = csv_zip.by_name(filename)?;
    let mut rdr = csv::ReaderBuilder::new().has_headers(true).from_reader(file);
    let mut rows = Vec::new();

    let headers = rdr
        .byte_headers()?
        .iter()
        .map(|h| String::from_utf8_lossy(h).trim().to_string())
        .collect::<Vec<_>>();

    for record in rdr.byte_records() {
        let record = record?;
        let mut row = HashMap::new();

        for (idx, key) in headers.iter().enumerate() {
            let value = record
                .get(idx)
                .map(|v| String::from_utf8_lossy(v).trim().to_string())
                .unwrap_or_default();
            row.insert(key.clone(), value);
        }

        rows.push(row);
    }

    Ok(rows)
}

fn parse_f64(value: Option<&String>) -> Option<f64> {
    value.and_then(|x| x.trim().parse::<f64>().ok())
}

fn parse_i32(value: Option<&String>) -> Option<i32> {
    value.and_then(|x| x.trim().parse::<i32>().ok())
}

fn is_text_like(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".csv")
        || lower.ends_with(".txt")
        || lower.ends_with(".dat")
        || lower.ends_with(".xml")
        || lower.ends_with(".json")
}

fn detect_delimiter(header: &str) -> Option<char> {
    let candidates = [',', '|', '\t', ';'];
    candidates
        .into_iter()
        .max_by_key(|c| header.matches(*c).count())
        .filter(|c| header.matches(*c).count() > 0)
}

type DelimitedContentInfo = (u64, Option<usize>, Option<char>);

fn inspect_delimited_content<R: std::io::Read>(file: R) -> Result<DelimitedContentInfo, ThrustError> {
    let mut reader = BufReader::new(file);
    let mut first_line_bytes = Vec::new();
    let mut line_count = 0u64;

    if reader.read_until(b'\n', &mut first_line_bytes)? > 0 {
        line_count = 1;
    }

    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let bytes = reader.read_until(b'\n', &mut buffer)?;
        if bytes == 0 {
            break;
        }
        line_count += 1;
    }

    let first_line = String::from_utf8_lossy(&first_line_bytes).trim_end().to_string();
    let delimiter = detect_delimiter(&first_line);
    let header_columns = delimiter.map(|d| first_line.split(d).count());
    Ok((line_count, header_columns, delimiter))
}

impl crate::data::eurocontrol::database::AirwayDatabase {
    /// The database of a NASR subscription file (28-day zip of the FAA):
    /// airports, navaids, fixes and airways (e.g. `R338` in Alaska), to be
    /// merged with other databases to resolve routes in field 15.
    ///
    /// A point is referred to by its identifier only in an airway: of the
    /// points with this identifier, the closest to the previous point of the
    /// airway is taken.
    pub fn from_nasr<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        use crate::data::core::aixm51::route_segment::PointReference;

        let mut bundle = open_csv_bundle(&path)?;
        let data = parse_field15_data_from_csv_bundle(&mut bundle)?;
        // the North American Routes (NAR) between an inland fix and an
        // oceanic entry or exit: N431B is ALLEX DCT ELSIR
        let nars = read_csv_rows(&mut bundle, "PFR_BASE.csv").unwrap_or_default();
        let mut database = Self::default();
        let mut by_ident: HashMap<String, Vec<(PointReference, f64, f64)>> = HashMap::new();
        for (i, point) in data.points.iter().enumerate() {
            // navaids are identified as OME:VOR/DME
            let ident = point.identifier.split(':').next().unwrap_or("").trim().to_uppercase();
            if ident.is_empty() {
                continue;
            }
            let id = format!("faa_nasr/{}/{}/{i}", point.kind, point.identifier.trim().to_uppercase());
            let reference = match point.kind.as_str() {
                "AIRPORT" => {
                    database.add_airport(&id, &ident, None, point.name.clone(), point.latitude, point.longitude);
                    PointReference::AirportHeliport(id)
                }
                "NAVAID" => {
                    let kind = point.point_type.clone().unwrap_or_default();
                    database.add_navaid(&id, &ident, &kind, point.latitude, point.longitude, point.name.clone());
                    PointReference::Navaid(id)
                }
                _ => {
                    database.add_designated_point(&id, &ident, point.latitude, point.longitude);
                    PointReference::DesignatedPoint(id)
                }
            };
            by_ident
                .entry(ident)
                .or_default()
                .push((reference, point.latitude, point.longitude));
        }

        // consecutive segments of the same airway (one row of AWY_BASE.csv)
        let mut chains: Vec<(String, Vec<String>)> = vec![];
        let mut previous: Option<(String, Option<String>)> = None;
        for segment in &data.airways {
            let key = (segment.airway_id.clone(), segment.airway_location.clone());
            let follows = previous.as_ref() == Some(&key)
                && chains.last().and_then(|(_, p)| p.last()) == Some(&segment.from_point);
            if !follows {
                chains.push((segment.airway_id.clone(), vec![segment.from_point.clone()]));
            }
            if let Some((_, points)) = chains.last_mut() {
                points.push(segment.to_point.clone());
            }
            previous = Some(key);
        }
        for row in &nars {
            let field = |k: &str| row.get(k).map(|v| v.trim().to_uppercase()).unwrap_or_default();
            let designator = field("DESIGNATOR");
            if field("PFR_TYPE_CODE") != "NAR" || designator.is_empty() {
                continue;
            }
            let (inland, coastal) = (field("INLAND_FAC_FIX"), field("COASTAL_FIX"));
            if inland.is_empty() || coastal.is_empty() {
                continue;
            }
            let mut idents = vec![inland];
            idents.extend(
                field("ROUTE_STRING")
                    .split_whitespace()
                    .filter(|t| *t != "DIRECT" && *t != designator && by_ident.contains_key(*t))
                    .map(String::from),
            );
            idents.push(coastal);
            if !chains.iter().any(|(d, p)| *d == designator && *p == idents) {
                chains.push((designator, idents));
            }
        }
        let resolve_each = |idents: &[String]| -> Vec<Option<PointReference>> {
            let mut points: Vec<Option<PointReference>> = vec![];
            let mut last: Option<(f64, f64)> = None;
            for (j, ident) in idents.iter().enumerate() {
                let Some(candidates) = by_ident.get(&ident.trim().to_uppercase()) else {
                    points.push(None);
                    continue;
                };
                // the first point: the closest to the next one
                let anchor = last.or_else(|| {
                    idents
                        .get(j + 1)
                        .and_then(|next| by_ident.get(&next.trim().to_uppercase()))
                        .and_then(|c| c.first())
                        .map(|(_, lat, lon)| (*lat, *lon))
                });
                // the closest, then navaids before fixes before airports
                // (Nome: the airport OME and the VOR/DME OME), within 0.5°
                let distance = |p: &(PointReference, f64, f64)| {
                    anchor.map_or(0., |(lat, lon)| ((p.1 - lat).powi(2) + (p.2 - lon).powi(2)).sqrt())
                };
                let rank = |p: &(PointReference, f64, f64)| match p.0 {
                    PointReference::Navaid(_) => 0,
                    PointReference::DesignatedPoint(_) => 1,
                    _ => 2,
                };
                let closest = candidates.iter().map(distance).fold(f64::INFINITY, f64::min);
                let best = candidates
                    .iter()
                    .filter(|p| distance(p) < closest + 0.5)
                    .min_by(|a, b| rank(a).cmp(&rank(b)).then(distance(a).total_cmp(&distance(b))));
                points.push(best.map(|(reference, _, _)| reference.clone()));
                if let Some((_, lat, lon)) = best {
                    last = Some((*lat, *lon));
                }
            }
            points
        };
        for (i, (designator, idents)) in chains.iter().enumerate() {
            let points: Vec<PointReference> = resolve_each(idents).into_iter().flatten().collect();
            database.add_route(&format!("faa_nasr/route/{designator}/{i}"), designator, &points);
        }

        // SIDs and STARs: bodies with the airports and runways they serve,
        // and transitions
        let icao = nasr_airport_icao(&data.points);
        for (i, (mut record, airport, idents)) in
            nasr_procedures(&data.sid_legs, &data.star_legs).into_iter().enumerate()
        {
            let resolved = resolve_each(&idents);
            if resolved.iter().flatten().count() < 2 {
                continue;
            }
            // the FAA code of the airports without ICAO code (`57C`)
            record.airport = airport.clone().filter(|a| !icao.contains_key(a));
            let airport = airport
                .and_then(|a| icao.get(&a))
                .map(|(four, j)| format!("faa_nasr/AIRPORT/{four}/{j}"));
            database.add_procedure(
                &format!("faa_nasr/{}/{}/{i}", record.kind, record.designator),
                record,
                airport,
                resolved,
            );
        }
        Ok(database)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saa_airspaces() {
        use super::{parse_saa_xml_airspaces, saa_flight_level};
        assert_eq!(saa_flight_level("GND", Some("FT")), Some(0.0));
        assert_eq!(saa_flight_level("15000", Some("FT")), Some(150.0));
        assert_eq!(saa_flight_level("270", Some("FL")), Some(270.0));
        assert_eq!(saa_flight_level("UNL", Some("OTHER")), None);
        let volume = |op: &str, lower: &str, upper: &str, ring: &str| {
            format!(
                "<AirspaceGeometryComponent><operation>{op}</operation><theAirspaceVolume><AirspaceVolume>\
                 {upper}{lower}<horizontalProjection><Surface><patches><PolygonPatch><exterior>{ring}\
                 </exterior></PolygonPatch></patches></Surface></horizontalProjection></AirspaceVolume>\
                 </theAirspaceVolume></AirspaceGeometryComponent>"
            )
        };
        let square = "<LinearRing><pos>-117.0 33.0</pos><pos>-116.0 33.0</pos><pos>-116.0 34.0</pos>\
                      <pos>-117.0 33.0</pos></LinearRing>";
        let circle = "<Ring><curveMember><Curve><segments><CircleByCenterPoint><pointProperty><Point>\
                      <pos>-116.5 33.5</pos></Point></pointProperty><radius uom=\"NM\">5</radius>\
                      </CircleByCenterPoint></segments></Curve></curveMember></Ring>";
        let xml = format!(
            "<SaaMessage><hasMember><Airspace><timeSlice><AirspaceTimeSlice><designator>R9999</designator>\
             <name>R-9999 TEST, CA</name><geometryComponent>{}</geometryComponent>\
             <geometryComponent>{}</geometryComponent><extension><AirspaceExtension><suaType>RA</suaType>\
             </AirspaceExtension></extension></AirspaceTimeSlice></timeSlice></Airspace></hasMember></SaaMessage>",
            volume(
                "BASE",
                "<lowerLimit uom=\"FT\">GND</lowerLimit>",
                "<upperLimit uom=\"FL\">270</upperLimit>",
                square
            ) + &volume("SUBTR", "", "", circle),
            volume(
                "UNION",
                "<lowerLimit uom=\"FT\">15000</lowerLimit>",
                "<upperLimit uom=\"OTHER\">UNL</upperLimit>",
                circle
            ),
        );
        let airspaces = parse_saa_xml_airspaces(xml.as_bytes());
        // the subtracted volume is left aside
        assert_eq!(airspaces.len(), 2);
        let (base, union) = (&airspaces[0], &airspaces[1]);
        assert_eq!(base.designator, "R9999");
        assert_eq!(base.type_.as_deref(), Some("R"));
        assert_eq!((base.lower, base.upper), (Some(0.0), Some(270.0)));
        // (longitude, latitude), closed
        assert_eq!(base.coordinates[1], (-116.0, 33.0));
        assert_eq!(base.coordinates.first(), base.coordinates.last());
        assert_eq!((union.lower, union.upper), (Some(150.0), None));
        // a circle of 5 NM around its center
        assert!(union.coordinates.len() > 60);
        assert!(union.coordinates.iter().all(|(lon, lat)| {
            let (dx, dy) = ((lon + 116.5) * 33.5f64.to_radians().cos() * 60.0, (lat - 33.5) * 60.0);
            ((dx * dx + dy * dy).sqrt() - 5.0).abs() < 0.05
        }));
    }

    use super::{nasr_procedures, open_csv_bundle_from_bytes, read_csv_rows, NasrProcedureLeg};
    use crate::data::field15::{Connector, Field15Element, Field15Parser};
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn zip_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn finds_nested_csv_bundle_with_unicode_name() {
        let inner = zip_entries(&[("APT_BASE.csv", b"ICAO_ID,ARPT_ID\nKLAX,LAX\n")]);
        let outer = zip_entries(&[("readme.txt", b"ignored"), ("CSV_Data/résumé_CSV.zip", &inner)]);
        let mut bundle = open_csv_bundle_from_bytes(&outer).unwrap();
        let rows = read_csv_rows(&mut bundle, "APT_BASE.csv").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("ICAO_ID").map(String::as_str), Some("KLAX"));
    }

    #[test]
    fn reports_missing_csv_bundle() {
        let outer = zip_entries(&[("readme.txt", b"ignored")]);
        let error = open_csv_bundle_from_bytes(&outer).unwrap_err();
        assert!(error.to_string().contains("CSV bundle not found"));
    }

    #[test]
    fn read_csv_rows_tolerates_invalid_utf8() {
        let mut inner_buf = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut inner_buf);
            writer
                .start_file("APT_BASE.csv", SimpleFileOptions::default())
                .expect("cannot start csv entry");
            writer
                .write_all(b"ICAO_ID,ARPT_ID,LAT_DECIMAL,LONG_DECIMAL,ARPT_NAME,REGION_CODE\n")
                .expect("cannot write header");
            writer
                .write_all(b"KLAX,LAX,33.94,-118.40,LOS\xFFANGELES,US\n")
                .expect("cannot write row");
            writer.finish().expect("cannot finish zip");
        }

        let mut archive =
            zip::read::ZipArchive::new(Cursor::new(inner_buf.into_inner())).expect("cannot open in-memory zip");
        let rows = read_csv_rows(&mut archive, "APT_BASE.csv").expect("csv parse failed");

        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.get("ICAO_ID").map(String::as_str), Some("KLAX"));
        assert_eq!(row.get("ARPT_ID").map(String::as_str), Some("LAX"));
        let name = row.get("ARPT_NAME").expect("missing airport name");
        assert!(name.starts_with("LOS"));
        assert!(name.contains('�'));
    }

    #[allow(clippy::too_many_arguments)]
    fn leg(
        kind: &str,
        code: &str,
        portion: &str,
        seq: i32,
        point: &str,
        next: &str,
        transition: &str,
        airports: &str,
    ) -> NasrProcedureLeg {
        let text = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
        NasrProcedureLeg {
            procedure_kind: kind.to_string(),
            procedure_id: code.to_string(),
            route_portion_type: portion.to_string(),
            route_name: None,
            body_seq: Some(1),
            point_seq: Some(seq),
            point: point.to_string(),
            next_point: text(next),
            transition: text(transition),
            airports: text(airports),
        }
    }

    #[test]
    fn procedures_with_runways_and_transitions() {
        let sid_legs = vec![
            leg("SID", "LBSTA8.LBSTA", "BODY", 10, "CLAWW", "SHAUN", "", "BOS/09"),
            leg("SID", "LBSTA8.LBSTA", "BODY", 20, "SHAUN", "LBSTA", "", "BOS/09"),
            leg("SID", "LBSTA8.LBSTA", "BODY", 30, "LBSTA", "", "", "BOS/09"),
            leg(
                "SID",
                "LBSTA8.LBSTA",
                "TRANSITION",
                10,
                "LBSTA",
                "SAPPO",
                "LBSTA8.SAPPO",
                "",
            ),
            leg("SID", "LBSTA8.LBSTA", "TRANSITION", 20, "SAPPO", "", "LBSTA8.SAPPO", ""),
        ];
        // points listed from the end
        let star_legs = vec![
            leg("STAR", "ROBUC.ROBUC3", "BODY", 10, "BBOGG", "", "", "BOS/32, BOS/33L"),
            leg(
                "STAR",
                "ROBUC.ROBUC3",
                "BODY",
                20,
                "ROBUC",
                "BBOGG",
                "",
                "BOS/32, BOS/33L",
            ),
        ];
        let procedures = nasr_procedures(&sid_legs, &star_legs);
        assert_eq!(procedures.len(), 3);
        let (body, airport, idents) = &procedures[0];
        assert_eq!((body.kind.as_str(), body.designator.as_str()), ("SID", "LBSTA8"));
        assert_eq!(
            (airport.as_deref(), body.runways.clone()),
            (Some("BOS"), vec!["09".to_string()])
        );
        assert_eq!(idents, &["CLAWW", "SHAUN", "LBSTA"]);
        let (transition, airport, idents) = &procedures[1];
        assert_eq!(transition.transition.as_deref(), Some("SAPPO"));
        assert_eq!((airport.as_deref(), idents.len()), (Some("BOS"), 2));
        let (star, _, idents) = &procedures[2];
        assert_eq!(star.designator, "ROBUC3");
        assert_eq!(star.runways, ["32", "33L"]);
        assert_eq!(idents, &["ROBUC", "BBOGG"]);
    }

    #[test]
    fn field15_parser_detects_sid_and_star_for_notebook_route() {
        let field15 = "N0430F300 FISTO6B FISTO DCT POI DCT PEPAX UT182 NIMER/N0401F240 UT182 KEPER KEPER9E";
        let elements = Field15Parser::parse(field15);

        let has_sid = elements
            .iter()
            .any(|e| matches!(e, Field15Element::Connector(Connector::Sid(name)) if name == "FISTO6B"));
        let has_star = elements
            .iter()
            .any(|e| matches!(e, Field15Element::Connector(Connector::Star(name)) if name == "KEPER9E"));

        assert!(has_sid, "expected SID FISTO6B in parsed elements");
        assert!(has_star, "expected STAR KEPER9E in parsed elements");
    }
}
