//! ARINC 424 records: the fixed-width lines of 132 characters of the
//! navigation databases (ARINC 424-18, as in the Coded Instrument Flight
//! Procedures of the FAA, `FAACIFP18`), and the same fields separated by
//! commas in the files `CIFP/<ICAO>.dat` of X-Plane ([`xplane_record`]).
//!
//! The records read are those needed to place the legs of the procedures:
//!
//! - section P (airport), subsections D (SID), E (STAR) and F (approach):
//!   one leg per primary record ([`Arinc424Leg`]); the continuation
//!   records (column 39 other than `0` or `1`) are skipped;
//! - section D, subsection blank (VHF navaids) and B (NDB), section E,
//!   subsection A (enroute waypoints), section P, subsections C (terminal
//!   waypoints) and N (terminal NDB): the points ([`Arinc424Point`]);
//! - section P, subsection A (airport reference points,
//!   [`Arinc424Airport`]) and G (runways, [`Arinc424Runway`]).
//!
//! The columns are those of ARINC 424-18, chapter 4 (counted from 1, both
//! ends included), cited for each field: 4.1.9.1 for the legs of the
//! procedures, 4.1.2.1 for the VHF navaids, 4.1.3.1 for the NDB (and the
//! terminal NDB, 4.1.11.1), 4.1.4.1 for the waypoints (enroute and
//! terminal), 4.1.7.1 for the airports, 4.1.10.1 for the runways. In every
//! record, column 1 is the record type (`S` standard, `T` tailored), 2-4
//! the customer/area code (`USA`), 5 the section code, and 6 the subsection
//! code of the sections D and E; in section P, 7-10 is the airport, 11-12
//! its ICAO code and 13 the subsection code.
//!
//! The legs of a SID or a STAR are put together into
//! [`ProcedureRecord`]s by [`procedure_records`], the same way for both
//! formats: a record per runway transition joined with the common route
//! (the body of the procedure, for its runways), and a record per enroute
//! transition. The approaches are read, but not made into records.

use std::collections::HashMap;

use crate::data::procedures::{
    coded_designator, fill_database_designators, join_legs, normalize_runway, Constraint, ProcedureLeg,
    ProcedureRecord, APPROACH, SID, STAR,
};

/// The point a field refers to: its identifier, its ICAO code (region) and
/// the section and subsection of its record (`EA` enroute waypoint, `PC`
/// terminal waypoint, `D ` VHF navaid, `DB` NDB, `PN` terminal NDB, `PG`
/// runway, `PA` airport, `PI` localizer).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct FixReference {
    pub ident: String,
    pub icao_code: String,
    pub section: char,
    pub subsection: char,
}

impl FixReference {
    fn new(ident: &str, icao_code: &str, section: &str, subsection: &str) -> Option<Self> {
        let ident = ident.trim();
        if ident.is_empty() {
            return None;
        }
        Some(FixReference {
            ident: ident.to_string(),
            icao_code: icao_code.trim().to_string(),
            section: section.chars().next().unwrap_or(' '),
            subsection: subsection.chars().next().unwrap_or(' '),
        })
    }

    /// The section and the subsection: `EA`, `PC`, `D `, `DB`…
    pub fn kind(&self) -> String {
        format!("{}{}", self.section, self.subsection)
    }
}

/// A leg of a procedure (section P, subsection D, E or F: ARINC 424-18,
/// 4.1.9.1), with its fields as coded (numbers in their unit).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arinc424Leg {
    /// Columns 7-10
    pub airport: String,
    /// Columns 11-12, the ICAO code of the airport
    pub airport_icao_code: String,
    /// Column 13: `D` (SID), `E` (STAR), `F` (approach)
    pub subsection: char,
    /// Columns 14-19, the identifier of the procedure (`AFRI5A`,
    /// `CHATY5`, `I25L`)
    pub procedure: String,
    /// Column 20, the route type (5.7): for a SID, `1`, `4`, `F`, `T` a
    /// runway transition, `2`, `5`, `M` the common route, `3`, `6`, `S`, `V`
    /// an enroute transition; for a STAR, `1`, `4`, `7`, `F` an enroute
    /// transition, `2`, `5`, `8`, `M` the common route, `3`, `6`, `9`, `S` a
    /// runway transition; for an approach, `A` a transition
    pub route_type: char,
    /// Columns 21-25, the transition identifier (5.11): `RW06B` (runways
    /// 06L, 06C and 06R: `B` for both), `RW06L`, `ALL`, the name of an
    /// enroute transition; empty for the common route
    pub transition: String,
    /// Columns 27-29
    pub sequence: u32,
    /// Columns 30-34 (identifier), 35-36 (ICAO code), 37 (section), 38
    /// (subsection)
    pub fix: Option<FixReference>,
    /// Columns 40-43, the waypoint description code (5.17): column 41 `B`
    /// or `Y` for a fly-over point, column 42 `M` for the first leg of the
    /// missed approach
    pub description: String,
    /// Column 44: `L`, `R` or `E` (either)
    pub turn: Option<char>,
    /// Columns 45-47, the RNP (NM: two digits and a negative exponent,
    /// `010` is 1.0, `003` 0.3)
    pub rnp: Option<f64>,
    /// Columns 48-49 (`IF`, `TF`, `CF`, `RF`, `VA`…)
    pub path_terminator: String,
    /// Column 50, `Y` when the turn direction is valid
    pub turn_valid: bool,
    /// Columns 51-54 (identifier), 55-56 (ICAO code), 79 (section), 80
    /// (subsection): the recommended navaid
    pub navaid: Option<FixReference>,
    /// Columns 57-62, the radius of an arc (NM, coded in thousandths)
    pub arc_radius: Option<f64>,
    /// Columns 63-66, the bearing from the recommended navaid (degrees,
    /// coded in tenths)
    pub theta: Option<f64>,
    /// Columns 67-70, the distance from the recommended navaid (NM, coded
    /// in tenths)
    pub rho: Option<f64>,
    /// Columns 71-74, the course (degrees, coded in tenths; true when the
    /// last character is `T`, in whole degrees)
    pub course: Option<f64>,
    pub true_course: bool,
    /// Columns 75-78, the route distance (NM, coded in tenths)…
    pub distance: Option<f64>,
    /// …or the holding time when it starts with `T` (minutes, in tenths)
    pub time: Option<f64>,
    /// Column 83, the altitude description (5.29): ` ` or `@` at, `+` at or
    /// above, `-` at or below altitude 1; `B` between altitude 2 (lower)
    /// and altitude 1 (upper); `C` at or above altitude 2; `G`, `I` at
    /// altitude 1 (glide slope at altitude 2); `H`, `J`, `V` at or above
    /// altitude 1
    pub altitude_description: Option<char>,
    /// Columns 85-89, in feet (`05400`) or as a flight level (`FL240`)
    pub altitude1: Option<String>,
    /// Columns 90-94
    pub altitude2: Option<String>,
    /// Columns 95-99, the transition altitude (feet)
    pub transition_altitude: Option<f64>,
    /// Columns 100-102 (kt)
    pub speed_limit: Option<f64>,
    /// Column 118, the speed limit description (5.261): ` ` or `@` at, `+`
    /// at or above, `-` at or below
    pub speed_description: Option<char>,
    /// Columns 103-106, the vertical angle (degrees, coded in hundredths,
    /// `-300` for -3.00°)
    pub vertical_angle: Option<f64>,
    /// Columns 107-111 (identifier), 113-114 (ICAO code), 115 (section),
    /// 116 (subsection): the centre of an arc (`RF`)
    pub center_fix: Option<FixReference>,
    /// Columns 119 and 120, the route qualifiers
    pub route_qualifiers: (Option<char>, Option<char>),
}

/// A navaid or a waypoint: a VHF navaid (section D, 4.1.2.1), an NDB
/// (section D, subsection B, or a terminal NDB, section P, subsection N:
/// 4.1.3.1), an enroute waypoint (section E, subsection A) or a terminal
/// waypoint (section P, subsection C): 4.1.4.1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arinc424Point {
    /// Columns 14-17 (navaids), 14-18 (waypoints)
    pub ident: String,
    /// Columns 20-21
    pub icao_code: String,
    pub section: char,
    pub subsection: char,
    /// Columns 7-10: the airport of a terminal point (or of a navaid of an
    /// airport), `ENRT` or blank otherwise
    pub airport: Option<String>,
    /// Columns 33-41 and 42-51 (the position of the DME, 56-64 and 65-74,
    /// for a DME alone)
    pub latitude: f64,
    pub longitude: f64,
    /// Columns 94-123 (navaids), 99-123 (waypoints)
    pub name: Option<String>,
    /// Columns 23-27: MHz for a VHF navaid (coded in hundredths), kHz for
    /// an NDB (coded in tenths)
    pub frequency: Option<f64>,
    /// Columns 28-32, the navaid class (5.35: `VD` VOR/DME, `VT` VORTAC,
    /// ` D` DME, ` T` TACAN, ` I` the DME of an ILS, `H` an NDB), or
    /// columns 27-29 the waypoint type (5.42: `W` RNAV waypoint, `R` named
    /// intersection, `C` both, `V` VFR)
    pub class: String,
}

impl Arinc424Point {
    /// Whether it is a navaid (not a waypoint).
    pub fn is_navaid(&self) -> bool {
        self.section == 'D' || (self.section == 'P' && self.subsection == 'N')
    }

    /// The type of the point: `VOR`, `VOR/DME`, `VORTAC`, `DME`, `TACAN`,
    /// `ILS/DME`, `NDB`; `WAYPOINT`, `FIX` (a named intersection), `VFR`.
    pub fn point_type(&self) -> &'static str {
        let mut class = self.class.chars();
        let (first, second) = (class.next().unwrap_or(' '), class.next().unwrap_or(' '));
        if self.is_navaid() {
            if self.subsection == 'B' || self.subsection == 'N' {
                return "NDB";
            }
            return match (first, second) {
                ('V', 'D') => "VOR/DME",
                ('V', 'T' | 'M') => "VORTAC",
                ('V', _) => "VOR",
                (_, 'T' | 'M') => "TACAN",
                (_, 'I') => "ILS/DME",
                _ => "DME",
            };
        }
        match first {
            'W' | 'C' => "WAYPOINT",
            'V' => "VFR",
            _ => "FIX",
        }
    }

    /// The navigation point of the record (kind `navaid` or `fix`).
    pub fn record(&self, source: &str) -> crate::data::navaid::NavpointRecord {
        crate::data::navaid::NavpointRecord {
            code: self.ident.to_uppercase(),
            identifier: self.ident.clone(),
            kind: if self.is_navaid() { "navaid" } else { "fix" }.to_string(),
            name: self.name.clone(),
            latitude: self.latitude,
            longitude: self.longitude,
            frequency: self.frequency,
            point_type: Some(self.point_type().to_string()),
            region: Some(self.icao_code.clone()).filter(|r| !r.is_empty()),
            source: source.to_string(),
            ..Default::default()
        }
        .normalized()
    }
}

/// An airport reference point (section P, subsection A: 4.1.7.1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arinc424Airport {
    /// Columns 7-10, the ICAO code (or the FAA identifier of an airport
    /// without ICAO code, in the CIFP)
    pub ident: String,
    /// Columns 11-12
    pub icao_code: String,
    /// Columns 14-16, the ATA/IATA designator (the FAA identifier in the
    /// CIFP)
    pub iata: Option<String>,
    /// Columns 33-41, 42-51
    pub latitude: f64,
    pub longitude: f64,
    /// Columns 57-61 (ft)
    pub elevation: Option<f64>,
    /// Columns 28-30, the longest runway (hundreds of feet)
    pub longest_runway: Option<f64>,
    /// Column 31, `Y` when the airport has instrument procedures
    pub ifr: bool,
    /// Columns 71-75 (ft)
    pub transition_altitude: Option<f64>,
    /// Columns 76-80 (ft)
    pub transition_level: Option<f64>,
    /// Column 81: `C` civil, `M` military, `P` private, `J` joint
    pub usage: Option<char>,
    /// Columns 94-123
    pub name: Option<String>,
}

/// A runway (section P, subsection G: 4.1.10.1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arinc424Runway {
    /// Columns 7-10
    pub airport: String,
    /// Columns 14-18, without `RW` (`06L`)
    pub ident: String,
    /// Columns 33-41, 42-51: the threshold
    pub latitude: f64,
    pub longitude: f64,
    /// Columns 23-27 (ft)
    pub length: Option<f64>,
    /// Columns 28-31, the magnetic bearing (degrees, coded in tenths)
    pub bearing: Option<f64>,
    /// Columns 67-71, the elevation of the threshold (ft)
    pub elevation: Option<f64>,
    /// Columns 72-75, the displaced threshold distance (ft)
    pub displaced_threshold: Option<f64>,
}

/// A record read.
#[derive(Debug, Clone, PartialEq)]
pub enum Arinc424Record {
    Leg(Box<Arinc424Leg>),
    Point(Arinc424Point),
    Airport(Arinc424Airport),
    Runway(Arinc424Runway),
}

/// The characters of a record from column `start` to column `end` (from 1,
/// both included), empty past its end.
fn columns(line: &str, start: usize, end: usize) -> &str {
    line.get(start - 1..end.min(line.len())).unwrap_or("")
}

/// A field without its blanks, `None` when blank.
fn text(line: &str, start: usize, end: usize) -> Option<String> {
    Some(columns(line, start, end).trim().to_string()).filter(|t| !t.is_empty())
}

/// A number coded in a field (`0710`, `-300`, `+00008`), divided by
/// `scale`.
fn number(line: &str, start: usize, end: usize, scale: f64) -> Option<f64> {
    let field = columns(line, start, end).trim();
    let value: f64 = field.strip_prefix('+').unwrap_or(field).parse().ok()?;
    Some(value / scale)
}

fn char_at(line: &str, column: usize) -> Option<char> {
    columns(line, column, column).chars().next().filter(|c| *c != ' ')
}

/// A latitude (`N33562133`: degrees, minutes, seconds and hundredths) or a
/// longitude (`W118242898`) as coded (5.36, 5.37), in degrees.
pub fn coordinate(field: &str) -> Option<f64> {
    let field = field.trim();
    let hemisphere = field.chars().next()?;
    let digits = &field[1..];
    let degrees_len = match hemisphere {
        'N' | 'S' => 2,
        'E' | 'W' => 3,
        _ => return None,
    };
    if digits.len() != degrees_len + 6 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let degrees: f64 = digits[..degrees_len].parse().ok()?;
    let minutes: f64 = digits[degrees_len..degrees_len + 2].parse().ok()?;
    let seconds: f64 = digits[degrees_len + 2..].parse::<f64>().ok()? / 100.;
    let value = degrees + minutes / 60. + seconds / 3600.;
    Some(if matches!(hemisphere, 'S' | 'W') { -value } else { value })
}

fn position(line: &str, lat: (usize, usize), lon: (usize, usize)) -> Option<(f64, f64)> {
    Some((
        coordinate(columns(line, lat.0, lat.1))?,
        coordinate(columns(line, lon.0, lon.1))?,
    ))
}

/// The leg of a procedure record (4.1.9.1).
fn parse_leg(line: &str) -> Option<Arinc424Leg> {
    let route_distance = columns(line, 75, 78).trim();
    let (distance, time) = match route_distance.strip_prefix('T') {
        Some(time) => (None, time.parse::<f64>().ok().map(|t| t / 10.)),
        None => (route_distance.parse::<f64>().ok().map(|d| d / 10.), None),
    };
    let course = columns(line, 71, 74).trim();
    let (course, true_course) = match course.strip_suffix('T') {
        Some(degrees) => (degrees.parse::<f64>().ok(), true),
        None => (course.parse::<f64>().ok().map(|c| c / 10.), false),
    };
    let rnp = columns(line, 45, 47).trim();
    let rnp = (rnp.len() == 3)
        .then(|| {
            let value: f64 = rnp[..2].parse().ok()?;
            let exponent: i32 = rnp[2..].parse().ok()?;
            Some(value * 10f64.powi(-exponent))
        })
        .flatten();
    Some(Arinc424Leg {
        airport: columns(line, 7, 10).trim().to_string(),
        airport_icao_code: columns(line, 11, 12).trim().to_string(),
        subsection: char_at(line, 13)?,
        procedure: text(line, 14, 19)?,
        route_type: char_at(line, 20).unwrap_or(' '),
        transition: columns(line, 21, 25).trim().to_string(),
        sequence: columns(line, 27, 29).trim().parse().ok()?,
        fix: FixReference::new(
            columns(line, 30, 34),
            columns(line, 35, 36),
            columns(line, 37, 37),
            columns(line, 38, 38),
        ),
        description: columns(line, 40, 43).to_string(),
        turn: char_at(line, 44),
        rnp,
        path_terminator: columns(line, 48, 49).trim().to_string(),
        turn_valid: char_at(line, 50) == Some('Y'),
        navaid: FixReference::new(
            columns(line, 51, 54),
            columns(line, 55, 56),
            columns(line, 79, 79),
            columns(line, 80, 80),
        ),
        arc_radius: number(line, 57, 62, 1000.),
        theta: number(line, 63, 66, 10.),
        rho: number(line, 67, 70, 10.),
        course,
        true_course,
        distance,
        time,
        altitude_description: char_at(line, 83),
        altitude1: text(line, 85, 89),
        altitude2: text(line, 90, 94),
        transition_altitude: number(line, 95, 99, 1.),
        speed_limit: number(line, 100, 102, 1.),
        speed_description: char_at(line, 118),
        vertical_angle: number(line, 103, 106, 100.),
        center_fix: FixReference::new(
            columns(line, 107, 111),
            columns(line, 113, 114),
            columns(line, 115, 115),
            columns(line, 116, 116),
        ),
        route_qualifiers: (char_at(line, 119), char_at(line, 120)),
    })
}

/// A navaid record: VHF (4.1.2.1) or NDB (4.1.3.1, 4.1.11.1).
fn parse_navaid(line: &str, section: char, subsection: char) -> Option<Arinc424Point> {
    let ndb = subsection == 'B' || subsection == 'N';
    // a DME alone has no position of VOR: the position of the DME
    let (latitude, longitude) =
        position(line, (33, 41), (42, 51)).or_else(|| (!ndb).then(|| position(line, (56, 64), (65, 74))).flatten())?;
    let frequency = number(line, 23, 27, if ndb { 10. } else { 100. }).filter(|f| *f > 0.);
    Some(Arinc424Point {
        ident: text(line, 14, 17)?,
        icao_code: columns(line, 20, 21).trim().to_string(),
        section,
        subsection,
        airport: text(line, 7, 10),
        latitude,
        longitude,
        name: text(line, 94, 123),
        frequency,
        class: columns(line, 28, 32).to_string(),
    })
}

/// A waypoint record, enroute or terminal (4.1.4.1).
fn parse_waypoint(line: &str, section: char, subsection: char) -> Option<Arinc424Point> {
    let (latitude, longitude) = position(line, (33, 41), (42, 51))?;
    Some(Arinc424Point {
        ident: text(line, 14, 18)?,
        icao_code: columns(line, 20, 21).trim().to_string(),
        section,
        subsection,
        airport: text(line, 7, 10),
        latitude,
        longitude,
        name: text(line, 99, 123),
        frequency: None,
        class: columns(line, 27, 29).to_string(),
    })
}

/// An airport record (4.1.7.1).
fn parse_airport(line: &str) -> Option<Arinc424Airport> {
    let (latitude, longitude) = position(line, (33, 41), (42, 51))?;
    Some(Arinc424Airport {
        ident: text(line, 7, 10)?,
        icao_code: columns(line, 11, 12).trim().to_string(),
        iata: text(line, 14, 16),
        latitude,
        longitude,
        elevation: number(line, 57, 61, 1.),
        longest_runway: number(line, 28, 30, 1.),
        ifr: char_at(line, 31) == Some('Y'),
        transition_altitude: number(line, 71, 75, 1.),
        transition_level: number(line, 76, 80, 1.),
        usage: char_at(line, 81),
        name: text(line, 94, 123),
    })
}

/// A runway record (4.1.10.1).
fn parse_runway(line: &str) -> Option<Arinc424Runway> {
    let (latitude, longitude) = position(line, (33, 41), (42, 51))?;
    let ident = text(line, 14, 18)?;
    Some(Arinc424Runway {
        airport: columns(line, 7, 10).trim().to_string(),
        ident: ident.strip_prefix("RW").unwrap_or(&ident).to_string(),
        latitude,
        longitude,
        length: number(line, 23, 27, 1.),
        bearing: number(line, 28, 31, 10.),
        elevation: number(line, 67, 71, 1.),
        displaced_threshold: number(line, 72, 75, 1.),
    })
}

/// The record of a line, if it is a primary record of a kind read (see the
/// module); `None` for the other lines (headers, other sections,
/// continuation records).
pub fn parse_record(line: &str) -> Option<Arinc424Record> {
    if !matches!(line.chars().next(), Some('S' | 'T')) || line.len() < 40 {
        return None;
    }
    let section = char_at(line, 5)?;
    // the subsection: column 13 in the airport section, but column 6 for
    // the terminal NDBs (PN, 4.1.3)
    let subsection = if section == 'P' && char_at(line, 6) == Some('N') {
        'N'
    } else if section == 'P' {
        char_at(line, 13)?
    } else {
        columns(line, 6, 6).chars().next().unwrap_or(' ')
    };
    // the continuation number: column 39 for the legs, 22 for the others
    let continuation = if section == 'P' && matches!(subsection, 'D' | 'E' | 'F') {
        char_at(line, 39)
    } else {
        char_at(line, 22)
    };
    if !matches!(continuation, None | Some('0' | '1')) {
        return None;
    }
    match (section, subsection) {
        ('P', 'D' | 'E' | 'F') => parse_leg(line).map(|leg| Arinc424Record::Leg(Box::new(leg))),
        ('P', 'A') => parse_airport(line).map(Arinc424Record::Airport),
        ('P', 'G') => parse_runway(line).map(Arinc424Record::Runway),
        ('P', 'C') | ('E', 'A') => parse_waypoint(line, section, subsection).map(Arinc424Record::Point),
        ('P', 'N') | ('D', ' ' | 'B') => parse_navaid(line, section, subsection).map(Arinc424Record::Point),
        _ => None,
    }
}

/// The AIRAC cycle of a file, in its first header record (`HDR01`, columns
/// 36-39: `2612`), else in the volume of a header line (`HDR04 … VOLUME
/// 2612`).
pub fn header_cycle(text: &str) -> Option<String> {
    let is_cycle = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit());
    for line in text.lines().take(10) {
        if !line.starts_with("HDR") {
            break;
        }
        if line.starts_with("HDR01") && is_cycle(columns(line, 36, 39)) {
            return Some(columns(line, 36, 39).to_string());
        }
        if let Some((_, rest)) = line.split_once("VOLUME") {
            let cycle = rest.split_whitespace().next().unwrap_or_default();
            if is_cycle(cycle) {
                return Some(cycle.to_string());
            }
        }
    }
    None
}

/// The records of a file (or of a part of it), line by line.
pub fn parse_records(text: &str) -> impl Iterator<Item = Arinc424Record> + '_ {
    text.lines().filter_map(parse_record)
}

/// The columns of the fields of a line `SID`, `STAR` or `APPCH` of X-Plane,
/// in their order (the X-Plane CIFP specification, XP-CIFP1101/1102, gives
/// for each field its columns in the record 4.1.9.1).
const XPLANE_LEG_COLUMNS: [(usize, usize); 38] = [
    (27, 29),   // 1 sequence number
    (20, 20),   // 2 route type
    (14, 19),   // 3 procedure identifier
    (21, 25),   // 4 transition identifier
    (30, 34),   // 5 fix identifier
    (35, 36),   // 6 ICAO code
    (37, 37),   // 7 section code
    (38, 38),   // 8 subsection code
    (40, 43),   // 9 waypoint description code
    (44, 44),   // 10 turn direction
    (45, 47),   // 11 RNP
    (48, 49),   // 12 path and terminator
    (50, 50),   // 13 turn direction valid
    (51, 54),   // 14 recommended navaid
    (55, 56),   // 15 ICAO code
    (79, 79),   // 16 section code
    (80, 80),   // 17 subsection code
    (57, 62),   // 18 arc radius
    (63, 66),   // 19 theta
    (67, 70),   // 20 rho
    (71, 74),   // 21 magnetic course
    (75, 78),   // 22 route distance, holding distance or time
    (83, 83),   // 23 altitude description
    (85, 89),   // 24 altitude 1
    (90, 94),   // 25 altitude 2
    (95, 99),   // 26 transition altitude
    (118, 118), // 27 speed limit description
    (100, 102), // 28 speed limit
    (103, 106), // 29 vertical angle
    (121, 123), // 30 (5.293)
    (107, 111), // 31 centre fix
    (113, 114), // 32 ICAO code
    (115, 115), // 33 section code
    (116, 116), // 34 subsection code
    (112, 112), // 35 multiple code
    (117, 117), // 36 GNSS/FMS indication
    (119, 119), // 37 route qualifier 1
    (120, 120), // 38 route qualifier 2
];

/// The columns of the fields of a line `RWY` of X-Plane (record 4.1.10.1).
const XPLANE_RUNWAY_COLUMNS: [(usize, usize); 11] = [
    (14, 18), // 1 runway identifier
    (52, 56), // 2 gradient
    (61, 66), // 3 ellipsoid height
    (67, 71), // 4 landing threshold elevation
    (81, 81), // 5 TCH value indicator
    (82, 85), // 6 localizer identifier
    (86, 86), // 7 category
    (96, 98), // 8 threshold crossing height
    (33, 41), // 9 latitude
    (42, 51), // 10 longitude
    (72, 75), // 11 displaced threshold distance
];

/// A line of a file `CIFP/<ICAO>.dat` of X-Plane (`SID:010,2,AFRI5A,…;`,
/// `RWY:RW14L,…;`) as the record of 132 columns it stands for, at an
/// airport (the name of the file); `None` for another line (`PRDAT`).
pub fn xplane_record_line(airport: &str, line: &str) -> Option<String> {
    let (row, payload) = line.split_once(':')?;
    let (subsection, layout): (char, &[(usize, usize)]) = match row.trim() {
        "SID" => ('D', &XPLANE_LEG_COLUMNS),
        "STAR" => ('E', &XPLANE_LEG_COLUMNS),
        "APPCH" => ('F', &XPLANE_LEG_COLUMNS),
        "RWY" => ('G', &XPLANE_RUNWAY_COLUMNS),
        _ => return None,
    };
    let mut record = vec![b' '; 132];
    record[0] = b'S';
    record[4] = b'P';
    for (i, byte) in airport.bytes().take(4).enumerate() {
        record[6 + i] = byte;
    }
    record[12] = subsection as u8;
    let payload = payload.trim_end().trim_end_matches(';');
    for (field, &(start, end)) in payload.split([',', ';']).zip(layout) {
        for (i, byte) in field.bytes().take(end - start + 1).enumerate() {
            record[start - 1 + i] = byte;
        }
    }
    String::from_utf8(record).ok()
}

/// The record of a line of a file `CIFP/<ICAO>.dat` of X-Plane (see
/// [`xplane_record_line`]): a leg or a runway.
pub fn xplane_record(airport: &str, line: &str) -> Option<Arinc424Record> {
    parse_record(&xplane_record_line(airport, line)?)
}

/// The records of a file `CIFP/<ICAO>.dat` of X-Plane.
pub fn parse_xplane(airport: &str, text: &str) -> Vec<Arinc424Record> {
    text.lines().filter_map(|line| xplane_record(airport, line)).collect()
}

/// The records of a file, by kind.
#[derive(Debug, Clone, Default)]
pub struct Arinc424Data {
    pub airports: Vec<Arinc424Airport>,
    pub runways: Vec<Arinc424Runway>,
    pub points: Vec<Arinc424Point>,
    pub legs: Vec<Arinc424Leg>,
}

impl Arinc424Data {
    pub fn from_records(records: impl IntoIterator<Item = Arinc424Record>) -> Self {
        let mut data = Arinc424Data::default();
        for record in records {
            match record {
                Arinc424Record::Leg(leg) => data.legs.push(*leg),
                Arinc424Record::Point(point) => data.points.push(point),
                Arinc424Record::Airport(airport) => data.airports.push(airport),
                Arinc424Record::Runway(runway) => data.runways.push(runway),
            }
        }
        data
    }

    /// The runways of each airport (`06L`), in their order.
    pub fn runways_by_airport(&self) -> HashMap<String, Vec<String>> {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for runway in &self.runways {
            out.entry(runway.airport.clone())
                .or_default()
                .push(runway.ident.clone());
        }
        out
    }
}

/// A point placed: its name, its kind (`fix`, `navaid`, `airport`,
/// `runway`) and its position.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedPoint {
    pub code: String,
    pub kind: &'static str,
    pub latitude: f64,
    pub longitude: f64,
}

/// The points of a file, to place the legs of its procedures: the
/// waypoints, navaids, airports and runways, by identifier and ICAO code
/// (the terminal points, runways and airports by airport).
#[derive(Debug, Clone, Default)]
pub struct PointIndex {
    /// By kind (`EA`, `D `, `DB`), identifier and ICAO code
    points: HashMap<(String, String, String), PlacedPoint>,
    /// By kind (`PC`, `PN`, `PG`, `PA`), airport and identifier
    terminal: HashMap<(String, String, String), PlacedPoint>,
}

impl PointIndex {
    pub fn new(data: &Arinc424Data) -> Self {
        let mut index = PointIndex::default();
        for point in &data.points {
            let placed = PlacedPoint {
                code: point.ident.clone(),
                kind: if point.is_navaid() { "navaid" } else { "fix" },
                latitude: point.latitude,
                longitude: point.longitude,
            };
            let kind = format!("{}{}", point.section, point.subsection);
            if point.section == 'P' {
                let airport = point.airport.clone().unwrap_or_default();
                index
                    .terminal
                    .entry((kind, airport, point.ident.clone()))
                    .or_insert(placed);
            } else {
                let key = (kind, point.ident.clone(), point.icao_code.clone());
                index.points.entry(key).or_insert(placed);
            }
        }
        for runway in &data.runways {
            let placed = PlacedPoint {
                code: format!("RW{}", runway.ident),
                kind: "runway",
                latitude: runway.latitude,
                longitude: runway.longitude,
            };
            let key = ("PG".to_string(), runway.airport.clone(), format!("RW{}", runway.ident));
            index.terminal.entry(key).or_insert(placed);
        }
        for airport in &data.airports {
            let placed = PlacedPoint {
                code: airport.ident.clone(),
                kind: "airport",
                latitude: airport.latitude,
                longitude: airport.longitude,
            };
            let key = ("PA".to_string(), airport.ident.clone(), airport.ident.clone());
            index.terminal.entry(key).or_insert(placed);
        }
        index
    }

    /// The point a field refers to, in a procedure of an airport.
    pub fn locate(&self, fix: &FixReference, airport: &str) -> Option<PlacedPoint> {
        let kind = fix.kind();
        if fix.section == 'P' {
            // the airport of a terminal point is the one of the procedure
            // (an airport refers to itself)
            let owner = if fix.subsection == 'A' { &fix.ident } else { airport };
            return self
                .terminal
                .get(&(kind, owner.to_string(), fix.ident.clone()))
                .cloned();
        }
        self.points
            .get(&(kind, fix.ident.clone(), fix.icao_code.clone()))
            .cloned()
    }
}

/// A value of altitude as coded (`05400`, `FL240`), as read by
/// [`Constraint::parse`] (`5400`, `FL240`).
fn altitude_value(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(level) = text.strip_prefix("FL") {
        let level: u32 = level.parse().ok()?;
        return Some(format!("FL{level}"));
    }
    let feet: i64 = text.parse().ok()?;
    Some(feet.to_string())
}

impl Arinc424Leg {
    /// Whether the leg is to be flown over its fix (waypoint description,
    /// column 41: `B` or `Y`).
    pub fn is_fly_over(&self) -> bool {
        matches!(self.description.chars().nth(1), Some('B' | 'Y'))
    }

    /// The altitude constraint of the leg (see
    /// [`Arinc424Leg::altitude_description`]), as read by
    /// [`Constraint::parse`]: `+5400`, `-FL300 +FL240`.
    pub fn altitude(&self) -> Option<Constraint> {
        let first = self.altitude1.as_deref().and_then(altitude_value);
        let second = self.altitude2.as_deref().and_then(altitude_value);
        let text = match (self.altitude_description, &first, &second) {
            (Some('B'), Some(a), Some(b)) => format!("-{a} +{b}"),
            (Some('C'), _, Some(b)) => format!("+{b}"),
            (Some('+' | 'H' | 'J' | 'V'), Some(a), _) => format!("+{a}"),
            (Some('-' | 'Y'), Some(a), _) => format!("-{a}"),
            (_, Some(a), _) => a.clone(),
            _ => return None,
        };
        Constraint::parse(&text, Some("FT"))
    }

    /// The speed constraint of the leg (see
    /// [`Arinc424Leg::speed_description`]): `-250` (kt).
    pub fn speed(&self) -> Option<Constraint> {
        let speed = self.speed_limit?;
        let sign = match self.speed_description {
            Some('+') => "+",
            Some('-') => "-",
            _ => "",
        };
        Constraint::parse(&format!("{sign}{speed}"), Some("KT"))
    }

    /// The leg as a leg of a procedure, its fix placed by `locate`.
    pub fn procedure_leg(&self, locate: &dyn Fn(&FixReference, &str) -> Option<PlacedPoint>) -> ProcedureLeg {
        let placed = self.fix.as_ref().and_then(|f| locate(f, &self.airport));
        ProcedureLeg {
            sequence: self.sequence,
            path_terminator: Some(self.path_terminator.clone()).filter(|p| !p.is_empty()),
            fix: placed
                .as_ref()
                .map(|p| p.code.clone())
                .or_else(|| self.fix.as_ref().map(|f| f.ident.clone())),
            fix_kind: placed.as_ref().map(|p| p.kind.to_string()),
            latitude: placed.as_ref().map(|p| p.latitude),
            longitude: placed.as_ref().map(|p| p.longitude),
            altitude: self.altitude(),
            speed: self.speed(),
            course: self.course,
            turn: self.turn.filter(|t| matches!(t, 'L' | 'R')).map(String::from),
            fly_over: self.is_fly_over(),
            missed: false,
            navigation: self.rnp.map(|rnp| format!("RNP {rnp}")),
            distance: self.distance,
            center: self.center_fix.as_ref().map(|f| f.ident.clone()),
            radius: self.arc_radius,
            time: self.time,
            remarks: None,
            navaid: self.navaid.as_ref().map(|f| f.ident.clone()),
            theta: self.theta,
            rho: self.rho,
            vertical_angle: self.vertical_angle,
        }
    }
}

/// The part of a procedure a route type stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Runway,
    Common,
    Enroute,
    Other,
}

fn part(subsection: char, route_type: char) -> Part {
    match (subsection, route_type) {
        ('D', '1' | '4' | 'F' | 'T') | ('E', '3' | '6' | '9' | 'S') => Part::Runway,
        ('D', '2' | '5' | 'M') | ('E', '2' | '5' | '8' | 'M') => Part::Common,
        ('D', '3' | '6' | 'S' | 'V') | ('E', '1' | '4' | '7' | 'F') => Part::Enroute,
        _ => Part::Other,
    }
}

/// The runways of a transition identifier (5.11): `RW06B` the runways 06
/// with a letter among those of the airport (06L and 06R when they are not
/// known), `RW06L` (or `RW06`) itself, `ALL` all the runways of the
/// airport; none otherwise.
pub fn transition_runways(transition: &str, known: &[String]) -> Vec<String> {
    let transition = transition.trim();
    if transition == "ALL" {
        return known.to_vec();
    }
    let Some(runway) = transition.strip_prefix("RW") else {
        return vec![];
    };
    match runway.strip_suffix('B') {
        Some(number) => {
            let number = normalize_runway(number);
            let found: Vec<String> = known
                .iter()
                .filter(|r| {
                    r.strip_prefix(number.as_str())
                        .is_some_and(|letter| matches!(letter, "L" | "C" | "R"))
                })
                .cloned()
                .collect();
            if found.is_empty() {
                vec![format!("{number}L"), format!("{number}R")]
            } else {
                found
            }
        }
        None => vec![normalize_runway(runway)],
    }
}

/// The runway of an approach from its identifier (5.10): the letter of the
/// approach, then the runway (`I25L`: 25L, `R06LY`: 06L); none for a
/// circling approach (`VDM-A`).
pub fn approach_runways(ident: &str) -> Vec<String> {
    let rest: String = ident.trim().chars().skip(1).collect();
    if rest.len() < 2 || !rest[..2].chars().all(|c| c.is_ascii_digit()) {
        return vec![];
    }
    let letter = rest[2..].chars().next().filter(|c| matches!(c, 'L' | 'C' | 'R'));
    vec![format!(
        "{}{}",
        &rest[..2],
        letter.map(String::from).unwrap_or_default()
    )]
}

/// Whether a leg is the first leg of a missed approach (5.17: `M` in the
/// third column of the description).
fn starts_missed_approach(leg: &Arinc424Leg) -> bool {
    leg.description.chars().nth(2) == Some('M')
}

/// The SIDs, STARs and approaches of legs (in the order of the file), as
/// records (source `source`):
///
/// - the body of a procedure: each runway transition joined with the
///   common route (after it for a SID, before it for a STAR), for its
///   runways ([`transition_runways`]); the common route alone when there
///   is no runway transition, for the runways of its transition
///   identifier (`ALL`, `RW25L`; none when it is blank);
/// - each enroute transition, alone, named after its identifier;
/// - an approach (kind `APPROACH`, named after its identifier, `I25L`, for
///   the runway of its identifier, [`approach_runways`]): its final
///   approach with its missed approach, the legs from the first leg of the
///   missed approach on (and those of route type `Z`) flagged `missed`; each
///   approach transition (route type `A`) alone, named after its
///   identifier;
/// - the published designator (`AFRIC5A`) is found from the identifier of
///   six characters (`AFRI5A`, the designator of the navigation databases)
///   when a point of the procedure has the name it is coded from (ARINC
///   424, 5.9); else the identifier is the designator.
///
/// The fix of each leg is placed by `locate` (point, airport of the
/// procedure); `runways` gives the runways of an airport (`06L`).
pub fn procedure_records(
    legs: &[Arinc424Leg],
    runways: &dyn Fn(&str) -> Vec<String>,
    locate: &dyn Fn(&FixReference, &str) -> Option<PlacedPoint>,
    source: &str,
) -> Vec<ProcedureRecord> {
    // the legs of each procedure, by part (route type and transition), in
    // their order
    type Parts<'a> = Vec<((char, String), Vec<&'a Arinc424Leg>)>;
    let mut procedures: Vec<((String, char, String), Parts)> = vec![];
    let mut index: HashMap<(String, char, String), usize> = HashMap::new();
    for leg in legs.iter().filter(|l| matches!(l.subsection, 'D' | 'E' | 'F')) {
        let key = (leg.airport.clone(), leg.subsection, leg.procedure.clone());
        let i = *index.entry(key.clone()).or_insert_with(|| {
            procedures.push((key, vec![]));
            procedures.len() - 1
        });
        let parts = &mut procedures[i].1;
        let part_key = (leg.route_type, leg.transition.clone());
        match parts.iter_mut().find(|(k, _)| *k == part_key) {
            Some((_, legs)) => legs.push(leg),
            None => parts.push((part_key, vec![leg])),
        }
    }

    let same = |a: &ProcedureLeg, b: &ProcedureLeg| {
        a.fix.is_some() && a.fix == b.fix && a.position().is_some() && a.position() == b.position()
    };
    let mut out = vec![];
    for ((airport, subsection, ident), parts) in procedures {
        let sid = subsection == 'D';
        let known = runways(&airport);
        let mut parts = parts;
        for (_, legs) in parts.iter_mut() {
            legs.sort_by_key(|l| l.sequence);
        }
        let converted =
            |legs: &[&Arinc424Leg]| -> Vec<ProcedureLeg> { legs.iter().map(|l| l.procedure_leg(locate)).collect() };
        let approach = subsection == 'F';
        let designator = match approach {
            true => None,
            false => published_designator(&ident, parts.iter().flat_map(|(_, l)| l.iter())),
        };
        let kind = match subsection {
            'D' => SID,
            'E' => STAR,
            _ => APPROACH,
        };
        let record = |runways: Vec<String>, transition: Option<String>, legs: Vec<ProcedureLeg>| ProcedureRecord {
            kind: kind.to_string(),
            designator: designator.clone().unwrap_or_else(|| ident.clone()),
            database_designator: designator.as_ref().map(|_| ident.clone()),
            airport: Some(airport.clone()),
            runways,
            transition,
            source: source.to_string(),
            legs: legs
                .into_iter()
                .enumerate()
                .map(|(i, mut leg)| {
                    leg.sequence = i as u32 + 1;
                    leg
                })
                .collect(),
        };
        if approach {
            let runways = approach_runways(&ident);
            let missed = |legs: &[&Arinc424Leg]| -> Vec<ProcedureLeg> {
                let mut out = converted(legs);
                out.iter_mut().for_each(|leg| leg.missed = true);
                out
            };
            let missed_route: Vec<ProcedureLeg> = parts
                .iter()
                .filter(|((rt, _), _)| *rt == 'Z')
                .flat_map(|(_, legs)| missed(legs))
                .collect();
            for ((route_type, transition), legs) in &parts {
                match route_type {
                    'A' => out.push(record(runways.clone(), Some(transition.clone()), converted(legs))),
                    'Z' => {}
                    _ => {
                        let mut final_legs = converted(legs);
                        if let Some(first) = legs.iter().position(|l| starts_missed_approach(l)) {
                            final_legs[first..].iter_mut().for_each(|leg| leg.missed = true);
                        }
                        final_legs.extend(missed_route.iter().cloned());
                        out.push(record(runways.clone(), None, final_legs));
                    }
                }
            }
            continue;
        }
        let of = |wanted: Part| -> Vec<&((char, String), Vec<&Arinc424Leg>)> {
            parts
                .iter()
                .filter(|((rt, _), _)| part(subsection, *rt) == wanted)
                .collect()
        };
        let (runway_parts, common_parts) = (of(Part::Runway), of(Part::Common));
        if runway_parts.is_empty() {
            for ((_, transition), legs) in &common_parts {
                out.push(record(transition_runways(transition, &known), None, converted(legs)));
            }
        } else {
            let common = common_parts
                .first()
                .map(|(_, legs)| converted(legs))
                .unwrap_or_default();
            for ((_, transition), legs) in &runway_parts {
                let runway = converted(legs);
                let legs = if sid {
                    join_legs(true, &runway, &common, same)
                } else {
                    join_legs(true, &common, &runway, same)
                };
                out.push(record(transition_runways(transition, &known), None, legs));
            }
        }
        for ((_, transition), legs) in of(Part::Enroute) {
            out.push(record(vec![], Some(transition.clone()), converted(legs)));
        }
    }
    fill_database_designators(out.iter_mut());
    out
}

/// The published designator of a procedure from its identifier of six
/// characters (`AFRI5A`), if one of its points has the name it is coded
/// from (`AFRIC`: `AFRIC5A`), and only one.
fn published_designator<'a>(ident: &str, legs: impl Iterator<Item = &'a &'a Arinc424Leg>) -> Option<String> {
    if ident.len() != 6 {
        return None;
    }
    let letters = ident.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let suffix = &ident[letters..];
    let mut found: Vec<String> = legs
        .filter_map(|leg| leg.fix.as_ref())
        .map(|fix| format!("{}{suffix}", fix.ident))
        .filter(|name| coded_designator(name).as_deref() == Some(ident))
        .collect();
    found.sort();
    found.dedup();
    (found.len() == 1).then(|| found.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    // records of the FAA CIFP (2612, public data) at KLAX: the airport,
    // runways, points and the SID CHATY5 (runway transition RW06B, common
    // route, transition GMN), with a continuation record made up (column
    // 39: 2)
    const KLAX: &str = "\
HDR01FAACIFP18      001P013203974092612  05-NOV-202612:30:21  U.S.A. DOT FAA                                                084D6D5D
SUSAP KLAXK2ALAX     0     129YHN33563299W118242898E012000128         1800018000C    MNAR    LOS ANGELES INTL              360341906
SUSAP KLAXK2GRW06L   0089260710 N33565680W118255218         -0001500113000055150IIUWU1                                     384281612
SUSAP KLAXK2GRW06R   0108850710 N33564919W118255847         -0002500110053753150IIGPE1                                     384291804
SUSAP KLAXK2GRW07L   0129230710 N33560899W118250963         +0000800121083259150IIIAS1                                     384301804
SUSAD        GMN   K2011610VTLW N34481450W118514090    N34481450W118514090E0160049201     NARGORMAN                        252952609
SUSAEAENRT   CASTA K20    C   L N34315807W118433573                       E0116     NAR           CASTA                    302772504
SUSAEAENRT   CHATY K20    R   L N34143269W118350015                       E0115     NAR           CHATY                    311752605
SUSAP KLAXK2CJOSUL K20    R     N34152705W118352674                       E0115     NAR           JOSUL                    361422605
SUSAP KLAXK2DCHATY51RW06B 010         0        VA                     0710        + 00528     18000                        362741705
SUSAP KLAXK2DCHATY51RW06B 020         0 E      VM                     0410                                                 362751705
SUSAP KLAXK2DCHATY52      010CHATYK2EA0EE      IF                                 + 05400     18000                        362771705
SUSAP KLAXK2DCHATY53GMN   010CHATYK2EA0E       IF                                 + 05400     18000                        362781705
SUSAP KLAXK2DCHATY53GMN   020JOSULK2PC0E       TF                                                                          362791705
SUSAP KLAXK2DCHATY53GMN   020JOSULK2PC2E       TF                                                                          362791705
SUSAP KLAXK2DCHATY53GMN   030CASTAK2EA0E       TF                                 + 08300                                  362801705
SUSAP KLAXK2DCHATY53GMN   040GMN  K2D 0VE      TF                                                                          362811705
";

    // legs with constraints: a window and a speed (STAR ANJLL4 at KLAX), an
    // RF leg with a speed at or below (SID STAYY4 at KSNA)
    const CONSTRAINTS: &str = "\
SUSAP KLAXK2EANJLL44CGNEY 050GLESNK2PC0E       TF                                 B FL300FL240     280                     369511808
SUSAP KSNAK2DSTAYY44RW20R 030PAPAUK2PC0E   R   RF       0020801663    19380010    - 05000          220    CFDSG K2PC -     211042203
";

    #[test]
    fn coordinates() {
        let lat = coordinate("N33563299").unwrap();
        assert!((lat - (33. + 56. / 60. + 32.99 / 3600.)).abs() < 1e-9);
        let lon = coordinate("W118242898").unwrap();
        assert!((lon + (118. + 24. / 60. + 28.98 / 3600.)).abs() < 1e-9);
        assert_eq!(coordinate("X12"), None);
        assert_eq!(coordinate("N3356"), None);
    }

    #[test]
    fn records() {
        // a terminal NDB (PN: its subsection in column 6)
        let pn = "SUSAPNKMWHK1 MW    K1004080HO W N47065656W119162823                       E0180           NARPELLY                         583232108";
        let Some(Arinc424Record::Point(mw)) = parse_record(pn) else {
            panic!("not a point: {pn}");
        };
        assert_eq!((mw.ident.as_str(), mw.section, mw.subsection), ("MW", 'P', 'N'));
        assert_eq!((mw.airport.as_deref(), mw.frequency), (Some("KMWH"), Some(408.)));
        assert_eq!(header_cycle(KLAX).as_deref(), Some("2612"));
        let data = Arinc424Data::from_records(parse_records(KLAX));
        assert_eq!(data.airports.len(), 1);
        let lax = &data.airports[0];
        assert_eq!((lax.ident.as_str(), lax.iata.as_deref()), ("KLAX", Some("LAX")));
        assert_eq!((lax.elevation, lax.transition_altitude), (Some(128.), Some(18000.)));
        assert_eq!((lax.longest_runway, lax.ifr), (Some(129.), true));
        assert_eq!(lax.name.as_deref(), Some("LOS ANGELES INTL"));
        assert_eq!(data.runways.len(), 3);
        assert_eq!(data.runways[1].ident, "06R");
        assert_eq!(data.runways[1].bearing, Some(71.));
        assert_eq!(data.runways[1].displaced_threshold, Some(537.));
        assert_eq!(data.points.len(), 4);
        let gmn = &data.points[0];
        assert_eq!((gmn.point_type(), gmn.frequency), ("VORTAC", Some(116.1)));
        assert_eq!(gmn.name.as_deref(), Some("GORMAN"));
        assert_eq!(gmn.record("faa_cifp").channel.as_deref(), Some("108X"));
        assert_eq!(data.points[1].point_type(), "WAYPOINT");
        assert_eq!(data.points[2].point_type(), "FIX");
        assert_eq!(data.points[3].airport.as_deref(), Some("KLAX"));
        // the continuation record is skipped
        assert_eq!(data.legs.len(), 7);
        let va = &data.legs[0];
        assert_eq!((va.path_terminator.as_str(), va.course), ("VA", Some(71.)));
        assert_eq!(va.altitude().unwrap().to_string(), "≥ 528 ft");
        assert_eq!(va.transition_altitude, Some(18000.));
        assert_eq!(data.legs[4].fix.as_ref().unwrap().kind(), "PC");
        assert!(!data.legs[6].is_fly_over());

        let legs = Arinc424Data::from_records(parse_records(CONSTRAINTS)).legs;
        let glesn = &legs[0];
        assert_eq!(glesn.altitude_description, Some('B'));
        let altitude = glesn.altitude().unwrap();
        assert_eq!((altitude.lower, altitude.upper), (Some(240.), Some(300.)));
        assert_eq!(altitude.to_string(), "FL240–FL300");
        // no description: at the speed
        assert_eq!(glesn.speed().unwrap().to_string(), "280 kt");
        let rf = &legs[1];
        assert_eq!(rf.path_terminator, "RF");
        assert_eq!(rf.turn, Some('R'));
        assert_eq!(rf.arc_radius, Some(2.08));
        assert_eq!(
            rf.center_fix.as_ref().map(|c| (c.ident.as_str(), c.kind())),
            Some(("CFDSG", "PC".to_string()))
        );
        assert_eq!((rf.course, rf.distance), (Some(193.8), Some(1.)));
        assert_eq!(rf.altitude().unwrap().to_string(), "≤ 5000 ft");
        assert_eq!(rf.speed().unwrap().to_string(), "≤ 220 kt");
        let leg = rf.procedure_leg(&|_, _| None);
        assert_eq!((leg.center.as_deref(), leg.radius), (Some("CFDSG"), Some(2.08)));
        assert_eq!(leg.turn.as_deref(), Some("R"));
    }

    #[test]
    fn procedures() {
        let data = Arinc424Data::from_records(parse_records(KLAX));
        let index = PointIndex::new(&data);
        let runways = data.runways_by_airport();
        let records = procedure_records(
            &data.legs,
            &|a| runways.get(a).cloned().unwrap_or_default(),
            &|f, a| index.locate(f, a),
            "faa_cifp",
        );
        assert_eq!(records.len(), 2);
        let body = &records[0];
        assert_eq!(body.label(), "CHATY5 (SID KLAX RWY 06L/06R)");
        let fixes: Vec<_> = body.legs.iter().map(|l| l.fix.as_deref()).collect();
        assert_eq!(fixes, [None, None, Some("CHATY")]);
        assert_eq!(body.legs[2].sequence, 3);
        assert!((body.legs[2].latitude.unwrap() - 34.242).abs() < 1e-3);
        let transition = &records[1];
        assert_eq!(transition.transition.as_deref(), Some("GMN"));
        let kinds: Vec<_> = transition.legs.iter().map(|l| l.fix_kind.as_deref().unwrap()).collect();
        assert_eq!(kinds, ["fix", "fix", "fix", "navaid"]);
        assert_eq!(transition.legs[1].fix.as_deref(), Some("JOSUL"));
        // joined: CHATY once
        let joined = body.join(transition);
        assert_eq!(joined.legs.len(), 6);
    }

    // the approach ILS 25L at KLAX (2612): final approach, then its missed
    // approach from the leg 040 (column 42: M); an approach transition
    // (route type A) made up from the same points
    const I25L: &str = "\
SUSAP KLAXK2CCATLY K20    C     N33465536W118364610                       E0114     NAR           CATLY                    360632605
SUSAP KLAXK2CGIGII K20    C     N33565446W118162484                       E0114     NAR           GIGII                    361132504
SUSAP KLAXK2CHUNDA K20    C     N33573499W118094364                       E0113     NAR           HUNDA                    361282605
SUSAP KLAXK2GRW25L   0110952510 N33561451W118225777         -0006100098000054200IILAX3                                     384341612
SUSAP KLAXK2FI25L  ACATLY 010CATLYK2PC0E  A    IF                                 + 05000                                  380231703
SUSAP KLAXK2FI25L  ACATLY 020HUNDAK2PC0EE B    TF                                 + 03600                                  380231703
SUSAP KLAXK2FI25L  I      010HUNDAK2PC0E  I    IF ILAXK2      07100131        PI  J 036000190018000                 0 NS   380241703
SUSAP KLAXK2FI25L  I      020GIGIIK2PC0E  F    CF ILAXK2      0710007525100056PI  H 0190001900            LAX  AK2D 0 NS   380252313
SUSAP KLAXK2FI25L  I      030RW25LK2PG0GY M    CF ILAXK2      0710002025100055PI    00152             -300          0 NS   380261703
SUSAP KLAXK2FI25L  I      040         0  M     VR SMO K2      1600    2510    D                                     0 NS   380272102
SUSAP KLAXK2FI25L  I      050         0        VI                     2360                                          0 NS   380281608
SUSAP KLAXK2FI25L  I      060CATLYK2PC0EY      CF SMO K2      1948015819470090D   + 02000                           0 NS   380292313
SUSAP KLAXK2FI25L  I      070CATLYK2PC0EE  R   HM                     1947T010    + 02000                           0 NS   380301608
";

    #[test]
    fn approaches() {
        assert_eq!(approach_runways("I25L"), ["25L"]);
        assert_eq!(approach_runways("R06LY"), ["06L"]);
        assert_eq!(approach_runways("N22"), ["22"]);
        assert!(approach_runways("VDM-A").is_empty());
        let data = Arinc424Data::from_records(parse_records(I25L));
        let index = PointIndex::new(&data);
        let records = procedure_records(&data.legs, &|_| vec![], &|f, a| index.locate(f, a), "faa_cifp");
        assert_eq!(records.len(), 2);
        let transition = &records[0];
        assert_eq!(transition.label(), "I25L (APPROACH KLAX RWY 25L transition CATLY)");
        let body = &records[1];
        assert_eq!(body.kind, APPROACH);
        assert_eq!(body.runways, ["25L"]);
        let missed: Vec<_> = body.legs.iter().map(|l| l.missed).collect();
        assert_eq!(missed, [false, false, false, true, true, true, true]);
        assert_eq!(body.legs[2].fix_kind.as_deref(), Some("runway"));
        assert_eq!(body.legs[2].vertical_angle, Some(-3.0));
        // the transition before the final approach, HUNDA once
        let joined = body.join(transition);
        let fixes: Vec<_> = joined.legs.iter().filter_map(|l| l.fix.as_deref()).collect();
        assert_eq!(fixes, ["CATLY", "HUNDA", "GIGII", "RW25L", "CATLY", "CATLY"]);
    }

    #[test]
    fn runways_of_transitions() {
        let known: Vec<String> = ["06L", "06R", "07L", "07R", "24R"].map(String::from).to_vec();
        assert_eq!(transition_runways("RW06B", &known), ["06L", "06R"]);
        assert_eq!(transition_runways("RW14B", &[]), ["14L", "14R"]);
        assert_eq!(transition_runways("RW24R", &known), ["24R"]);
        assert_eq!(transition_runways("RW8", &known), ["08"]);
        assert_eq!(transition_runways("ALL", &known).len(), 5);
        assert!(transition_runways("GMN", &known).is_empty());
        assert!(transition_runways("", &known).is_empty());
    }

    // lines of X-Plane, hand-written after the format of XP-CIFP1101 (an
    // airport and a SID made up)
    const XPLANE: &str = "\
SID:010,2,TEST2B,RW09B, , , , ,    , ,   ,CA, , , , , ,      ,    ,    ,0900,    ,+,01500,     ,05000, ,   ,    ,   , , , , , , , , ;
SID:020,2,TEST2B,RW09B,D090A,ZZ,P,C,E   , ,   ,CF, ,ABC,ZZ,D, ,      ,0900,0050,0900,0020, ,     ,     ,     , ,   ,    ,   , , , , , , , , ;
SID:030,2,TEST2B,RW09B,ALPHA,ZZ,E,A,E C ,L,   ,TF, , , , , ,      ,    ,    ,    ,    , ,     ,     ,     ,-,210,    ,   , , , , , , , , ;
SID:040,2,TEST2B,RW09B,TESTI,ZZ,E,A,EEC , ,   ,TF, , , , , ,      ,    ,    ,    ,    , ,     ,     ,     , ,   ,    ,   , , , , , , , , ;
PRDAT:A,       LPV,A, LNAV/VNAV,A,      LNAV, ,   , ,   , ,   , ,   ,J,S;
RWY:RW09L,     ,      ,00500, ,IAB ,1,   ;N45000000,E001000000,0000;
RWY:RW09R,     ,      ,00510, ,IAC ,1,   ;N44593000,E001000000,0000;
";

    #[test]
    fn xplane() {
        let line = xplane_record_line("ZZZZ", XPLANE.lines().nth(1).unwrap()).unwrap();
        assert_eq!(line.len(), 132);
        assert_eq!(&line[..49], "S   P ZZZZ  DTEST2B2RW09B 020D090AZZPC E       CF");
        let data = Arinc424Data::from_records(parse_xplane("ZZZZ", XPLANE));
        assert_eq!((data.legs.len(), data.runways.len()), (4, 2));
        let cf = &data.legs[1];
        assert_eq!(
            cf.navaid.as_ref().map(|n| (n.ident.as_str(), n.kind())),
            Some(("ABC", "D ".to_string()))
        );
        assert_eq!(
            (cf.theta, cf.rho, cf.course, cf.distance),
            (Some(90.), Some(5.), Some(90.), Some(2.))
        );
        assert_eq!(data.legs[0].transition_altitude, Some(5000.));
        assert_eq!(data.legs[2].speed().unwrap().to_string(), "≤ 210 kt");
        assert_eq!(data.legs[2].turn, Some('L'));
        assert_eq!(data.runways[0].elevation, Some(500.));
        assert!((data.runways[1].latitude - 44.991667).abs() < 1e-5);

        let runways = data.runways_by_airport();
        let records = procedure_records(
            &data.legs,
            &|a| runways.get(a).cloned().unwrap_or_default(),
            &|_, _| None,
            "xplane",
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].label(), "TESTI2B/TEST2B (SID ZZZZ RWY 09L/09R)");
        assert!(records[0].is_named("TEST2B") && records[0].is_named("TESTI2B"));
    }
}
