//! The navigation data of X-Plane: `earth_fix.dat` (fixes),
//! `earth_nav.dat` (navaids) and `earth_awy.dat` (airways), in a folder.
//!
//! The native files (X-Plane 11 and later, e.g. the AIRAC cycles of
//! Navigraph) start with a header: a line `I` (or `A`), then `1101 Version -
//! data cycle 1901, build 20181230, …`, which gives the version of the
//! format and the AIRAC cycle. The data lines follow, and a line `99` ends
//! the file.
//!
//! - `earth_fix.dat`: `lat lon ident terminal region type [name]` (format
//!   1101 and later; `terminal` is `ENRT` or the airport of a terminal
//!   fix), or `lat lon ident` (format 600, as in the files of traffic);
//! - `earth_nav.dat`: `code lat lon elevation frequency range variation
//!   ident terminal region name` (format 1100 and later), or `code lat lon
//!   elevation frequency range variation ident name` (format 810, or a file
//!   without header). The row codes are 2 (NDB), 3 (VOR), 4 (localizer of
//!   an ILS), 5 (localizer alone), 6 (glide slope), 7, 8, 9 (outer, middle
//!   and inner markers), 12 (DME of a VOR-DME, a VORTAC or an ILS) and 13
//!   (DME alone); the other codes (GLS, FPAP, thresholds) are not read;
//! - `earth_awy.dat`: segments `ident region type ident region type
//!   direction level base top names` (format 1100 and later; type 11 for a
//!   fix, 2 for an NDB, 3 for a VHF navaid; the names joined by `-`),
//!   chained into airways; or the points of the airways in order, `route
//!   order ident lat lon` (as in the files of traffic).
//!
//! The files are read in a folder, or in a zip archive (at its root or in
//! one folder), as `xplane11_native_1901.zip` of Navigraph.
//!
//! The procedures of an airport are in `CIFP/<ICAO>.dat` next to them (one
//! file per airport, read when asked for: [`XPlaneNavdata::procedures`]),
//! the fields of the ARINC 424 records separated by commas (see
//! [`crate::data::core::arinc424::xplane_record`]); their fixes are placed
//! on the fixes and navaids of `earth_fix.dat` and `earth_nav.dat` (by
//! identifier and ICAO region), the runways on the `RWY` lines of the file.
//!
//! Each line which does not match its format is skipped (the header, the
//! end of the file, empty lines).

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use zip::read::ZipArchive;

use crate::data::core::aixm51::dataset::chain;
use crate::data::core::arinc424::{self, Arinc424Data, FixReference, PlacedPoint};
use crate::data::eurocontrol::database::{AirwayDatabase, RouteFallback, Unresolved};
use crate::data::navaid::NavpointRecord;
use crate::data::procedures::{coded_designator, normalize_designator, ProcedureRecord, SID, STAR};
use crate::data::records::{AirportRecord, AirwayPointRecord, AirwayRecord, Records};
use crate::error::ThrustError;

/// The label of the records built from the data of X-Plane.
pub const LABEL: &str = "xplane";

/// The files read in a folder.
pub const FIX_FILE: &str = "earth_fix.dat";
pub const NAV_FILE: &str = "earth_nav.dat";
pub const AWY_FILE: &str = "earth_awy.dat";
/// The folder of the procedures (`CIFP/<ICAO>.dat`).
pub const CIFP_FOLDER: &str = "CIFP";

/// The header of a file: the version of its format (`1100`) and its AIRAC
/// cycle (`1901`), when given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    pub version: Option<u32>,
    pub airac: Option<String>,
}

/// The header of a file, in its first lines (`I`, then `1100 Version -
/// data cycle 1901, build …`); empty without header.
pub fn header(text: &str) -> Header {
    for line in text.lines().take(5) {
        let mut words = line.split_whitespace();
        let (Some(first), Some("Version")) = (words.next(), words.next()) else {
            continue;
        };
        return Header {
            version: first.parse().ok(),
            airac: line.split_once("cycle").and_then(|(_, rest)| airac_code(rest)),
        };
    }
    Header::default()
}

/// The AIRAC cycle at the start of a text (` 1901, build …` → `1901`):
/// four digits, the last two a cycle from 01 to 14 (not a date as
/// `2006.08` in older files).
fn airac_code(text: &str) -> Option<String> {
    let text = text.trim_start();
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    let next = text[digits.len()..].chars().next();
    let cycle: u32 = digits.get(2..)?.parse().ok()?;
    (digits.len() == 4 && (1..=14).contains(&cycle) && next != Some('.')).then_some(digits)
}

/// The first `n` fields of a line (separated by spaces), and the rest of
/// the line after them, trimmed.
fn split_fields(line: &str, n: usize) -> (Vec<&str>, &str) {
    let mut fields = Vec::with_capacity(n);
    let mut rest = line.trim_start();
    while fields.len() < n && !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    (fields, rest.trim_end())
}

/// A latitude and a longitude, when both are numbers within their range.
fn position(lat: &str, lon: &str) -> Option<(f64, f64)> {
    let (lat, lon): (f64, f64) = (lat.parse().ok()?, lon.parse().ok()?);
    ((-90. ..=90.).contains(&lat) && (-180. ..=180.).contains(&lon)).then_some((lat, lon))
}

/// A fix of `earth_fix.dat`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct XPlaneFix {
    pub ident: String,
    pub latitude: f64,
    pub longitude: f64,
    /// `ENRT` for an enroute fix, else the airport of a terminal fix
    /// (format 1101 and later)
    pub terminal: Option<String>,
    /// The ICAO region (`LF`), format 1101 and later
    pub region: Option<String>,
    /// The name, format 1200 and later
    pub name: Option<String>,
}

impl XPlaneFix {
    /// The navigation point of the fix (kind `fix`, source `xplane`).
    pub fn record(&self) -> NavpointRecord {
        NavpointRecord {
            code: self.ident.to_uppercase(),
            identifier: self.ident.clone(),
            kind: "fix".to_string(),
            name: self.name.clone(),
            latitude: self.latitude,
            longitude: self.longitude,
            region: self.region.clone(),
            source: LABEL.to_string(),
            ..Default::default()
        }
        .normalized()
    }
}

/// The fixes of `earth_fix.dat` (format 600 or 1101 and later, line by
/// line).
pub fn parse_fixes(text: &str) -> Vec<XPlaneFix> {
    let mut fixes = Vec::new();
    for line in text.lines() {
        let (fields, rest) = split_fields(line, 6);
        if fields.len() < 3 {
            continue;
        }
        let Some((latitude, longitude)) = position(fields[0], fields[1]) else {
            continue;
        };
        let native = fields.len() >= 5;
        fixes.push(XPlaneFix {
            ident: fields[2].to_string(),
            latitude,
            longitude,
            terminal: native.then(|| fields[3].to_string()),
            region: native.then(|| fields[4].to_string()),
            name: (fields.len() == 6 && !rest.is_empty()).then(|| rest.to_string()),
        });
    }
    fixes
}

/// A navaid of `earth_nav.dat`, with its fields as published.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct XPlaneNavaid {
    /// The row code: 2 (NDB), 3 (VOR), 4 (ILS), 5 (LOC), 6 (GS), 7, 8, 9
    /// (markers), 12 (DME of another navaid), 13 (DME alone)
    pub row_code: u16,
    pub latitude: f64,
    pub longitude: f64,
    /// Feet
    pub elevation: f64,
    /// kHz for an NDB, MHz otherwise (published in units of 10 kHz)
    pub frequency: f64,
    /// Nautical miles
    pub range: f64,
    /// The seventh field: the slaved variation of a VOR, the bearing of a
    /// localizer, the angle and the bearing of a glide slope (`300089.979`:
    /// 3.00° and 89.979°), the bias of a DME
    pub variation: f64,
    pub ident: String,
    /// `ENRT` for an enroute navaid, else its airport (format 1100 and
    /// later)
    pub terminal: Option<String>,
    /// The ICAO region (`LF`), format 1100 and later
    pub region: Option<String>,
    /// The rest of the line: the name and the type (`TOULOUSE BLAGNAC
    /// VOR/DME`), for an ILS the airport, the runway and the type (format
    /// 810: `ETOU 25  ILS-cat-I`)
    pub name: String,
}

/// The type of a row code: `NDB`, `VOR`, `ILS`, `LOC`, `GS`, `OM`, `MM`,
/// `IM`, `DME` (`TACAN` for a DME named so, `ILS/DME` for the DME of an
/// ILS); None for another code.
fn type_name(row_code: u16, name: &str) -> Option<&'static str> {
    Some(match row_code {
        2 => "NDB",
        3 => "VOR",
        4 => "ILS",
        5 => "LOC",
        6 => "GS",
        7 => "OM",
        8 => "MM",
        9 => "IM",
        12 | 13 if name.split_whitespace().last() == Some("TACAN") => "TACAN",
        12 | 13 if name.split_whitespace().last() == Some("DME-ILS") => "ILS/DME",
        12 | 13 => "DME",
        _ => return None,
    })
}

impl XPlaneNavaid {
    /// The type of the navaid (see [`XPlaneNavaid::row_code`]): `NDB`,
    /// `VOR`, `ILS`, `LOC`, `GS`, `OM`, `MM`, `IM`, `DME`, `TACAN` or
    /// `ILS/DME`.
    pub fn type_name(&self) -> &'static str {
        type_name(self.row_code, &self.name).unwrap_or_default()
    }

    /// The navigation point of the navaid (kind `navaid`, source `xplane`,
    /// its type as `point_type`; the frequency of a DME is the paired VHF
    /// frequency, its channel derived from it).
    pub fn record(&self) -> NavpointRecord {
        NavpointRecord {
            code: self.ident.to_uppercase(),
            identifier: self.ident.clone(),
            kind: "navaid".to_string(),
            name: Some(self.name.clone()).filter(|n| !n.is_empty()),
            latitude: self.latitude,
            longitude: self.longitude,
            frequency: Some(self.frequency).filter(|f| *f > 0.),
            point_type: Some(self.type_name().to_string()),
            region: self.region.clone(),
            source: LABEL.to_string(),
            // the slaved variation of a VOR: the declination of the station
            declination: (self.row_code == 3).then_some(self.variation),
            elevation: Some(self.elevation),
            range: Some(self.range).filter(|r| *r > 0.),
            ..Default::default()
        }
        .normalized()
    }
}

/// The navaids of `earth_nav.dat`: in the layout of format 1100 and later
/// when its header says so, else in the layout of format 810.
pub fn parse_navaids(text: &str) -> Vec<XPlaneNavaid> {
    let native = header(text).version.is_some_and(|v| v >= 1100);
    let n = if native { 10 } else { 8 };
    let mut navaids = Vec::new();
    for line in text.lines() {
        let (fields, rest) = split_fields(line, n);
        if fields.len() < n {
            continue;
        }
        let Ok(row_code) = fields[0].parse::<u16>() else {
            continue;
        };
        if type_name(row_code, rest).is_none() {
            continue;
        }
        let Some((latitude, longitude)) = position(fields[1], fields[2]) else {
            continue;
        };
        // `0-0010` in some files: -10 ft
        let elevation = fields[3]
            .strip_prefix("0-")
            .map_or(fields[3].to_string(), |e| format!("-{e}"));
        let numbers = (
            elevation.parse::<f64>(),
            fields[4].parse::<f64>(),
            fields[5].parse::<f64>(),
            fields[6].parse::<f64>(),
        );
        let (Ok(elevation), Ok(frequency), Ok(range), Ok(variation)) = numbers else {
            continue;
        };
        navaids.push(XPlaneNavaid {
            row_code,
            latitude,
            longitude,
            elevation,
            frequency: if row_code == 2 { frequency } else { frequency / 100. },
            range,
            variation,
            ident: fields[7].to_string(),
            terminal: native.then(|| fields[8].to_string()),
            region: native.then(|| fields[9].to_string()),
            name: rest.to_string(),
        });
    }
    navaids
}

/// Whether a navaid is a point of the airways (an NDB, a VOR, a DME).
fn enroute(navaid: &XPlaneNavaid) -> bool {
    matches!(navaid.row_code, 2 | 3 | 12 | 13)
}

/// The points of airways by ident, region and type (11 fix, 2 NDB, 3 VHF
/// navaid), the enroute ones first.
struct PointIndex<'a> {
    points: HashMap<(&'a str, &'a str, u8), AirwayPointRecord>,
    /// The positions of the navaids, by ident (for the points of the
    /// airways of traffic, without type)
    navaids: HashMap<&'a str, Vec<(f64, f64)>>,
}

impl<'a> PointIndex<'a> {
    fn new(fixes: &'a [XPlaneFix], navaids: &'a [XPlaneNavaid]) -> Self {
        let mut points = HashMap::new();
        let mut insert = |key, enrt: bool, point: AirwayPointRecord| {
            if enrt {
                points.insert(key, point); // the enroute one wins
            } else {
                points.entry(key).or_insert(point);
            }
        };
        let point = |ident: &str, kind: &str, latitude, longitude| AirwayPointRecord {
            code: ident.to_uppercase(),
            raw_code: ident.to_string(),
            kind: kind.to_string(),
            latitude,
            longitude,
        };
        for fix in fixes {
            if let Some(region) = &fix.region {
                let enrt = fix.terminal.as_deref() == Some("ENRT");
                let p = point(&fix.ident, "fix", fix.latitude, fix.longitude);
                insert((fix.ident.as_str(), region.as_str(), 11), enrt, p);
            }
        }
        // the DME after the VOR: the VOR wins
        let mut sorted: Vec<&XPlaneNavaid> = navaids.iter().filter(|n| enroute(n)).collect();
        sorted.sort_by_key(|n| std::cmp::Reverse(n.row_code));
        for navaid in &sorted {
            if let Some(region) = &navaid.region {
                let enrt = navaid.terminal.as_deref() == Some("ENRT");
                let kind = if navaid.row_code == 2 { 2 } else { 3 };
                let p = point(&navaid.ident, "navaid", navaid.latitude, navaid.longitude);
                insert((navaid.ident.as_str(), region.as_str(), kind), enrt, p);
            }
        }
        let mut positions: HashMap<&str, Vec<(f64, f64)>> = HashMap::new();
        for navaid in sorted {
            positions
                .entry(navaid.ident.as_str())
                .or_default()
                .push((navaid.latitude, navaid.longitude));
        }
        PointIndex {
            points,
            navaids: positions,
        }
    }

    /// The kind of a point given by its ident and position: `navaid` for a
    /// navaid of this ident at this position, else `fix`.
    fn kind(&self, ident: &str, latitude: f64, longitude: f64) -> &'static str {
        let near = |(lat, lon): &(f64, f64)| (lat - latitude).abs() < 0.01 && (lon - longitude).abs() < 0.01;
        match self.navaids.get(ident) {
            Some(positions) if positions.iter().any(near) => "navaid",
            _ => "fix",
        }
    }
}

/// The airways of `earth_awy.dat`, their points found among the fixes and
/// navaids (format 1100 and later): one record per name and part of the
/// airway (the segments chained), after the airways given point by point
/// (as in the files of traffic), in order.
pub fn parse_airways(text: &str, fixes: &[XPlaneFix], navaids: &[XPlaneNavaid]) -> Vec<AirwayRecord> {
    let index = PointIndex::new(fixes, navaids);
    let mut airways: Vec<AirwayRecord> = Vec::new();
    let mut last_order = 0;
    let mut names: Vec<String> = Vec::new();
    let mut segments: HashMap<String, Vec<(AirwayPointRecord, AirwayPointRecord)>> = HashMap::new();
    for line in text.lines() {
        let (fields, rest) = split_fields(line, 10);
        match fields.len() {
            // route order ident lat lon
            5 => {
                let Ok(order) = fields[1].parse::<u32>() else {
                    continue;
                };
                let Some((latitude, longitude)) = position(fields[3], fields[4]) else {
                    continue;
                };
                let ident = fields[2];
                let point = AirwayPointRecord {
                    code: ident.to_uppercase(),
                    raw_code: ident.to_string(),
                    kind: index.kind(ident, latitude, longitude).to_string(),
                    latitude,
                    longitude,
                };
                match airways.last_mut() {
                    Some(airway) if airway.name == fields[0] && order > last_order => airway.points.push(point),
                    _ => airways.push(AirwayRecord {
                        name: fields[0].to_string(),
                        source: LABEL.to_string(),
                        route_class: None,
                        points: vec![point],
                    }),
                }
                last_order = order;
            }
            // ident region type ident region type direction level base top names
            10 if !rest.is_empty() => {
                let point = |i: usize| {
                    let kind: u8 = fields[i + 2].parse().ok()?;
                    let mut point = index.points.get(&(fields[i], fields[i + 1], kind))?.clone();
                    // unique while chained (the same ident elsewhere)
                    point.code = format!("{} {} {kind}", point.code, fields[i + 1]);
                    Some(point)
                };
                let (Some(start), Some(end)) = (point(0), point(3)) else {
                    continue;
                };
                for name in rest.split('-').filter(|n| !n.is_empty()) {
                    let entry = segments.entry(name.to_string()).or_insert_with(|| {
                        names.push(name.to_string());
                        Vec::new()
                    });
                    entry.push((start.clone(), end.clone()));
                }
            }
            _ => continue,
        }
    }
    for name in names {
        for mut points in chain(segments.remove(&name).unwrap_or_default()) {
            for point in &mut points {
                point.code = point.raw_code.to_uppercase();
            }
            airways.push(AirwayRecord {
                name: name.clone(),
                source: LABEL.to_string(),
                route_class: None,
                points,
            });
        }
    }
    airways
}

/// The airport of the name of a file of procedures in a zip archive
/// (`CIFP/LFBO.dat`, `1901/CIFP/LFBO.dat`: `LFBO`).
fn cifp_airport(name: &str) -> Option<&str> {
    let parts: Vec<&str> = name.split('/').collect();
    match parts[..] {
        [.., folder, file] if folder == CIFP_FOLDER && parts.len() <= 3 => file.strip_suffix(".dat"),
        _ => None,
    }
}

/// The content of `earth_fix.dat`, `earth_nav.dat` and `earth_awy.dat` in
/// a zip archive, at its root or in one folder (`1901/earth_nav.dat`), and
/// the names of the files of procedures (`CIFP/<ICAO>.dat`), by airport.
#[allow(clippy::type_complexity)]
fn read_zip(path: &Path) -> Result<([Option<String>; 3], HashMap<String, String>), ThrustError> {
    let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
    let mut archive = ZipArchive::new(BufReader::new(file))?;
    let mut found: [Option<usize>; 3] = [None; 3];
    let mut procedures = HashMap::new();
    for i in 0..archive.len() {
        let name = archive.by_index(i)?.name()?.to_string();
        if let Some(airport) = cifp_airport(&name) {
            procedures.insert(airport.to_string(), name.clone());
            continue;
        }
        let parts: Vec<&str> = name.split('/').collect();
        let Some(slot) = [FIX_FILE, NAV_FILE, AWY_FILE]
            .iter()
            .position(|f| parts.len() <= 2 && parts.last() == Some(f))
        else {
            continue;
        };
        // the one at the root first
        if found[slot].is_none() || parts.len() == 1 {
            found[slot] = Some(i);
        }
    }
    let mut texts: [Option<String>; 3] = Default::default();
    for (slot, index) in found.iter().enumerate() {
        if let Some(index) = index {
            let mut bytes = Vec::new();
            archive.by_index(*index)?.read_to_end(&mut bytes)?;
            texts[slot] = Some(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    Ok((texts, procedures))
}

/// Where the files of procedures are.
#[derive(Debug, Clone, Default)]
enum CifpFiles {
    #[default]
    None,
    /// The folder `CIFP`
    Folder(PathBuf),
    /// A zip archive, the name of the file of each airport in it, and the
    /// archive once opened (its directory is read once)
    Zip(PathBuf, Arc<HashMap<String, String>>, OpenZip),
}

/// A zip archive opened on first use, shared by the clones of the data.
type OpenZip = Arc<Mutex<Option<ZipArchive<BufReader<File>>>>>;

/// The fixes and navaids by identifier and region, to place the legs of
/// the procedures: their class (`F` fix, `V` VHF navaid, `N` NDB, `L`
/// localizer), their airport (`ENRT` when enroute) and their position.
type FixIndex = HashMap<(String, String), Vec<(char, String, f64, f64)>>;

fn fix_index(fixes: &[XPlaneFix], navaids: &[XPlaneNavaid]) -> FixIndex {
    let mut index: FixIndex = HashMap::new();
    for fix in fixes {
        let (Some(region), Some(terminal)) = (&fix.region, &fix.terminal) else {
            continue;
        };
        let key = (fix.ident.clone(), region.clone());
        let entry = ('F', terminal.clone(), fix.latitude, fix.longitude);
        index.entry(key).or_default().push(entry);
    }
    for navaid in navaids {
        let class = match navaid.row_code {
            2 => 'N',
            3 | 12 | 13 => 'V',
            4 | 5 => 'L',
            _ => continue,
        };
        let (Some(region), Some(terminal)) = (&navaid.region, &navaid.terminal) else {
            continue;
        };
        let key = (navaid.ident.clone(), region.clone());
        let entry = (class, terminal.clone(), navaid.latitude, navaid.longitude);
        index.entry(key).or_default().push(entry);
    }
    index
}

/// The point a leg refers to among the fixes and navaids (`index`) and the
/// runways of the file (`runways`, `RW14L`), at an airport: of the class
/// of its section (`EA`, `PC` a fix; `D ` a VHF navaid; `DB`, `PN` an NDB;
/// `PI` a localizer), of the airport for a terminal point (`ENRT`
/// otherwise) if there is one, else of any airport.
fn locate(
    index: &FixIndex,
    runways: &HashMap<String, (f64, f64)>,
    position: Option<(f64, f64)>,
    fix: &FixReference,
    airport: &str,
) -> Option<PlacedPoint> {
    let (class, terminal) = match (fix.section, fix.subsection) {
        ('P', 'A') => {
            let (latitude, longitude) = position.filter(|_| fix.ident == airport)?;
            return Some(PlacedPoint {
                code: fix.ident.clone(),
                kind: "airport",
                latitude,
                longitude,
            });
        }
        ('P', 'G') => {
            let (latitude, longitude) = runways.get(&fix.ident)?;
            return Some(PlacedPoint {
                code: fix.ident.clone(),
                kind: "runway",
                latitude: *latitude,
                longitude: *longitude,
            });
        }
        ('P', 'C') => ('F', airport),
        ('P', 'N') => ('N', airport),
        ('P', 'I') => ('L', airport),
        ('D', 'B') => ('N', "ENRT"),
        ('D', _) => ('V', "ENRT"),
        _ => ('F', "ENRT"),
    };
    let candidates = index.get(&(fix.ident.clone(), fix.icao_code.clone()))?;
    let of_class = || candidates.iter().filter(|c| c.0 == class);
    let (found_class, _, latitude, longitude) = of_class()
        .find(|c| c.1 == terminal)
        .or_else(|| of_class().next())
        .or_else(|| candidates.first())?;
    Some(PlacedPoint {
        code: fix.ident.clone(),
        kind: if *found_class == 'F' { "fix" } else { "navaid" },
        latitude: *latitude,
        longitude: *longitude,
    })
}

/// The navigation data of X-Plane: fixes, navaids and airways, and the
/// procedures of the airports, read when asked for.
#[derive(Debug, Clone, Default)]
pub struct XPlaneNavdata {
    /// The AIRAC cycle, from the header of a file (`1901`), if any
    pub airac: Option<String>,
    pub fixes: Vec<XPlaneFix>,
    pub navaids: Vec<XPlaneNavaid>,
    pub airways: Vec<AirwayRecord>,
    cifp: CifpFiles,
    /// The content of files of procedures given (see [`Self::add_cifp`])
    cifp_texts: HashMap<String, String>,
    /// The procedures read, by airport
    procedures: Arc<Mutex<HashMap<String, Arc<Vec<ProcedureRecord>>>>>,
    index: OnceLock<Arc<FixIndex>>,
    /// The airports of each designator of procedure (normalized), from the
    /// files of procedures, read once
    designators: OnceLock<Arc<HashMap<String, Vec<String>>>>,
}

/// The position of an airport from the thresholds of its runways (lines
/// `RWY`), their centroid: near the reference point of the airport, which
/// the files of X-Plane do not give.
fn runway_centroid(runways: &[arinc424::Arinc424Runway]) -> Option<(f64, f64)> {
    if runways.is_empty() {
        return None;
    }
    let n = runways.len() as f64;
    let latitude = runways.iter().map(|r| r.latitude).sum::<f64>() / n;
    let longitude = runways.iter().map(|r| r.longitude).sum::<f64>() / n;
    Some((latitude, longitude))
}

/// The identifier of the procedure of a line of a file of procedures
/// (`SID:010,2,NARA1A,…`), with its kind.
fn line_designator(line: &str) -> Option<&str> {
    let (kind, rest) = line.split_once(':')?;
    if !matches!(kind, "SID" | "STAR" | "APPCH") {
        return None;
    }
    rest.split(',').nth(2).map(str::trim).filter(|d| !d.is_empty())
}

impl XPlaneNavdata {
    /// The data of the content of the files, each when given.
    pub fn from_texts(fix: Option<&str>, nav: Option<&str>, awy: Option<&str>) -> Self {
        let fixes = fix.map(parse_fixes).unwrap_or_default();
        let navaids = nav.map(parse_navaids).unwrap_or_default();
        let airways = awy
            .map(|text| parse_airways(text, &fixes, &navaids))
            .unwrap_or_default();
        let airac = [nav, fix, awy]
            .into_iter()
            .flatten()
            .find_map(|text| header(text).airac);
        XPlaneNavdata {
            airac,
            fixes,
            navaids,
            airways,
            ..Default::default()
        }
    }

    /// The data of the files (`earth_fix.dat`, `earth_nav.dat`,
    /// `earth_awy.dat`: those there, at least one) of a folder, or of a zip
    /// archive (at its root or in one folder, as
    /// `xplane11_native_1901.zip`), and the files of procedures next to
    /// them (`CIFP/<ICAO>.dat`), read when asked for.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        let path = path.as_ref();
        let ([fix, nav, awy], cifp) = if path.is_file() {
            let (texts, procedures) = read_zip(path)?;
            (
                texts,
                CifpFiles::Zip(path.to_path_buf(), Arc::new(procedures), OpenZip::default()),
            )
        } else {
            let read = |name: &str| -> Result<Option<String>, ThrustError> {
                let file = path.join(name);
                if !file.is_file() {
                    return Ok(None);
                }
                Ok(Some(String::from_utf8_lossy(&std::fs::read(&file)?).into_owned()))
            };
            let folder = path.join(CIFP_FOLDER);
            let cifp = if folder.is_dir() {
                CifpFiles::Folder(folder)
            } else {
                CifpFiles::None
            };
            ([read(FIX_FILE)?, read(NAV_FILE)?, read(AWY_FILE)?], cifp)
        };
        if fix.is_none() && nav.is_none() && awy.is_none() {
            return Err(ThrustError::FileNotFound(format!(
                "{}: no {FIX_FILE}, {NAV_FILE} or {AWY_FILE}",
                path.display()
            )));
        }
        let mut data = Self::from_texts(fix.as_deref(), nav.as_deref(), awy.as_deref());
        data.cifp = cifp;
        Ok(data)
    }

    /// Adds the content of the file of procedures of an airport
    /// (`CIFP/<ICAO>.dat`), read instead of the file.
    pub fn add_cifp(&mut self, airport: &str, text: &str) {
        let airport = airport.trim().to_uppercase();
        self.procedures.lock().expect("lock").remove(&airport);
        self.designators = OnceLock::new();
        self.cifp_texts.insert(airport, text.to_string());
    }

    /// The airports with a file of procedures.
    pub fn cifp_airports(&self) -> Vec<String> {
        let mut airports: Vec<String> = self.cifp_texts.keys().cloned().collect();
        match &self.cifp {
            CifpFiles::None => {}
            CifpFiles::Zip(_, names, _) => airports.extend(names.keys().cloned()),
            CifpFiles::Folder(folder) => {
                let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
                airports.extend(entries.filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.strip_suffix(".dat").map(str::to_string)
                }));
            }
        }
        airports.sort();
        airports.dedup();
        airports
    }

    /// The content of the file of procedures of an airport, if any.
    fn cifp_text(&self, airport: &str) -> Result<Option<String>, ThrustError> {
        if let Some(text) = self.cifp_texts.get(airport) {
            return Ok(Some(text.clone()));
        }
        let bytes = match &self.cifp {
            CifpFiles::None => return Ok(None),
            CifpFiles::Folder(folder) => {
                let file = folder.join(format!("{airport}.dat"));
                if !file.is_file() {
                    return Ok(None);
                }
                std::fs::read(file)?
            }
            CifpFiles::Zip(path, names, open) => {
                let Some(name) = names.get(airport) else {
                    return Ok(None);
                };
                let mut open = open.lock().expect("lock");
                if open.is_none() {
                    *open = Some(ZipArchive::new(BufReader::new(File::open(path)?))?);
                }
                let archive = open.as_mut().expect("opened");
                let mut bytes = Vec::new();
                archive.by_name(name)?.read_to_end(&mut bytes)?;
                bytes
            }
        };
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// The SIDs, STARs and approaches of an airport (ICAO code), from its
    /// file of procedures (see [`arinc424::procedure_records`]): their legs
    /// placed on the fixes and navaids of the data, the runways of the file,
    /// and the airport itself at the centroid of the thresholds of its
    /// runways (the file has no reference point). None without file for
    /// this airport.
    pub fn procedures(&self, airport: &str) -> Result<Arc<Vec<ProcedureRecord>>, ThrustError> {
        let airport = airport.trim().to_uppercase();
        if let Some(found) = self.procedures.lock().expect("lock").get(&airport) {
            return Ok(found.clone());
        }
        let records = self.read_procedures(&airport)?;
        let records = Arc::new(records);
        self.procedures.lock().expect("lock").insert(airport, records.clone());
        Ok(records)
    }

    /// The procedures of an airport, read from its file (not kept).
    fn read_procedures(&self, airport: &str) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let Some(text) = self.cifp_text(airport)? else {
            return Ok(vec![]);
        };
        let data = Arinc424Data::from_records(arinc424::parse_xplane(airport, &text));
        let index = self
            .index
            .get_or_init(|| Arc::new(fix_index(&self.fixes, &self.navaids)))
            .clone();
        let runways: HashMap<String, (f64, f64)> = data
            .runways
            .iter()
            .map(|r| (format!("RW{}", r.ident), (r.latitude, r.longitude)))
            .collect();
        let position = runway_centroid(&data.runways);
        let idents: Vec<String> = data.runways.iter().map(|r| r.ident.clone()).collect();
        Ok(arinc424::procedure_records(
            &data.legs,
            &|_| idents.clone(),
            &|fix, airport| locate(&index, &runways, position, fix, airport),
            LABEL,
        ))
    }

    /// The position of an airport with a file of procedures: the centroid
    /// of the thresholds of its runways (lines `RWY`), if any.
    pub fn airport_position(&self, airport: &str) -> Result<Option<(f64, f64)>, ThrustError> {
        let airport = airport.trim().to_uppercase();
        let Some(text) = self.cifp_text(&airport)? else {
            return Ok(None);
        };
        let records = text.lines().filter(|l| l.starts_with("RWY:"));
        let data = Arinc424Data::from_records(arinc424::parse_xplane(
            &airport,
            &records.collect::<Vec<_>>().join("\n"),
        ));
        Ok(runway_centroid(&data.runways))
    }

    /// The airports with a procedure of a designator (`AFRI5A`, or the
    /// published designator `AFRIC5A`, coded as `AFRI5A`): from an index of
    /// the identifiers of the procedures of all the files, built on first
    /// use (all the files are read once, about a second for the whole
    /// world).
    pub fn procedure_airports(&self, designator: &str) -> Result<Vec<String>, ThrustError> {
        let index = match self.designators.get() {
            Some(index) => index.clone(),
            None => {
                let mut index: HashMap<String, Vec<String>> = HashMap::new();
                for airport in self.cifp_airports() {
                    let Some(text) = self.cifp_text(&airport)? else {
                        continue;
                    };
                    for ident in text.lines().filter_map(line_designator) {
                        let airports = index.entry(normalize_designator(ident)).or_default();
                        if airports.last() != Some(&airport) {
                            airports.push(airport.clone());
                        }
                    }
                }
                self.designators.get_or_init(|| Arc::new(index)).clone()
            }
        };
        let wanted = normalize_designator(designator);
        let mut found: Vec<String> = [Some(wanted.clone()), coded_designator(&wanted)]
            .into_iter()
            .flatten()
            .filter_map(|key| index.get(&key))
            .flatten()
            .cloned()
            .collect();
        found.sort();
        found.dedup();
        Ok(found)
    }

    /// The procedures of the airports with a procedure of a designator (see
    /// [`Self::procedure_airports`]): all of them, the query selects among
    /// them (see [`crate::data::procedures::resolve_procedures`]).
    pub fn procedures_named(&self, designator: &str) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let mut out = vec![];
        for airport in self.procedure_airports(designator)? {
            out.extend(self.procedures(&airport)?.iter().cloned());
        }
        Ok(out)
    }

    /// The procedures of all the airports, of the kinds given (all of them
    /// if empty): read from the files, not kept (about a second and a half
    /// and several hundred megabytes for the whole world).
    pub fn all_procedures(&self, kinds: &[&str]) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let mut out = vec![];
        for airport in self.cifp_airports() {
            let records = match self.procedures.lock().expect("lock").get(&airport) {
                Some(found) => found.as_ref().clone(),
                None => self.read_procedures(&airport)?,
            };
            out.extend(
                records
                    .into_iter()
                    .filter(|p| kinds.is_empty() || kinds.iter().any(|k| p.kind.eq_ignore_ascii_case(k))),
            );
        }
        Ok(out)
    }

    /// The airports with a file of procedures, placed at the centroid of
    /// the thresholds of their runways (see [`Self::airport_position`]).
    pub fn airports(&self) -> Result<Vec<AirportRecord>, ThrustError> {
        let mut out = vec![];
        for airport in self.cifp_airports() {
            if let Some((latitude, longitude)) = self.airport_position(&airport)? {
                out.push(AirportRecord {
                    code: airport.clone(),
                    icao: Some(airport.clone()),
                    latitude,
                    longitude,
                    source: LABEL.to_string(),
                    ..Default::default()
                });
            }
        }
        Ok(out)
    }

    /// The fixes, then the navaids, as navigation points.
    pub fn navpoints(&self) -> Vec<NavpointRecord> {
        let fixes = self.fixes.iter().map(XPlaneFix::record);
        fixes.chain(self.navaids.iter().map(XPlaneNavaid::record)).collect()
    }

    /// A database of the features of routes asked for (see
    /// [`crate::data::eurocontrol::database::AirwayDatabase::from_records`]):
    /// the fixes and navaids of the names asked for (in all the regions),
    /// the airways of the names asked for (with their points), the SIDs
    /// and STARs of the designators asked for (at their airport if given,
    /// else at the airports having one, see [`Self::procedure_airports`]),
    /// with the positions of their airports.
    pub fn route_database(&self, unresolved: &Unresolved) -> Result<AirwayDatabase, ThrustError> {
        let mut records = Records::default();
        let wanted = |ident: &str| unresolved.points.iter().any(|p| p.eq_ignore_ascii_case(ident));
        records
            .navaids
            .extend(self.fixes.iter().filter(|f| wanted(&f.ident)).map(XPlaneFix::record));
        records.navaids.extend(
            self.navaids
                .iter()
                .filter(|n| wanted(&n.ident))
                .map(XPlaneNavaid::record),
        );
        records.airways.extend(
            self.airways
                .iter()
                .filter(|a| unresolved.airways.iter().any(|w| w.eq_ignore_ascii_case(&a.name)))
                .cloned(),
        );
        let asked = unresolved
            .sids
            .iter()
            .map(|p| (SID, p))
            .chain(unresolved.stars.iter().map(|p| (STAR, p)));
        let mut airports: Vec<String> = vec![];
        for (kind, (designator, airport)) in asked {
            let found = match airport {
                Some(airport) => self.procedures(airport)?.as_ref().clone(),
                None => self.procedures_named(designator)?,
            };
            let wanted = normalize_designator(designator);
            for record in found {
                if record.kind == kind && record.is_named(&wanted) {
                    if let Some(airport) = &record.airport {
                        if !airports.contains(airport) {
                            airports.push(airport.clone());
                        }
                    }
                    records.procedures.push(record);
                }
            }
        }
        for airport in airports {
            if let Some((latitude, longitude)) = self.airport_position(&airport)? {
                records.airports.push(AirportRecord {
                    code: airport.clone(),
                    icao: Some(airport),
                    latitude,
                    longitude,
                    source: LABEL.to_string(),
                    ..Default::default()
                });
            }
        }
        let prefix = format!("{LABEL}/{}", self.airac.as_deref().unwrap_or(""));
        Ok(AirwayDatabase::from_records(records, &prefix))
    }

    /// The records of the data: navigation points and airways.
    pub fn records(&self) -> Records {
        Records {
            navaids: self.navpoints(),
            airways: self.airways.clone(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests;

/// The navigation data of X-Plane as the source of last resort of the
/// routes of field 15 (see
/// [`crate::data::eurocontrol::database::RouteFallback`]): read at the first
/// feature asked for (a folder or a zip archive), then kept; only the
/// features asked for are added to the database.
#[derive(Debug)]
pub struct XPlaneFallback {
    path: PathBuf,
    data: OnceLock<Result<Arc<XPlaneNavdata>, String>>,
    asked: std::sync::atomic::AtomicUsize,
}

impl XPlaneFallback {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        XPlaneFallback {
            path: path.into(),
            data: OnceLock::new(),
            asked: Default::default(),
        }
    }

    /// The fallback of data already read.
    pub fn from_data(data: Arc<XPlaneNavdata>) -> Self {
        let fallback = Self::new(PathBuf::new());
        let _ = fallback.data.set(Ok(data));
        fallback
    }

    fn data(&self) -> Result<Arc<XPlaneNavdata>, ThrustError> {
        self.data
            .get_or_init(|| XPlaneNavdata::open(&self.path).map(Arc::new).map_err(|e| e.to_string()))
            .clone()
            .map_err(ThrustError::InvalidData)
    }
}

impl RouteFallback for XPlaneFallback {
    fn database(&self, unresolved: &Unresolved) -> Result<AirwayDatabase, ThrustError> {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.data()?.route_database(unresolved)
    }

    fn stats(&self) -> (usize, bool) {
        (
            self.asked.load(std::sync::atomic::Ordering::Relaxed),
            self.data.get().is_some(),
        )
    }
}
