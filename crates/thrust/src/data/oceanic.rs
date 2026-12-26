//! Organized track systems over the oceans: North Atlantic Tracks (NAT).
//!
//! Tracks are published as NOTAMs, twice a day, and are valid for a few
//! hours. This module parses the messages into [`OceanicTrack`] values,
//! with their validity period, so that they can be stored with their dates:
//!
//! - North Atlantic track messages, sent in parts by Gander (CZQX) and
//!   Shanwick (EGGX), with [`parse_nat`];
//! - the public FAA feed of the current North Atlantic tracks
//!   (<https://nms.aim.faa.gov/datanat/nat.json>), with [`parse_faa_nat`];
//! - the FAA text page of the same messages
//!   (<https://notams.aim.faa.gov/nat.html>), with [`parse_faa_nat_text`],
//!   which [`fetch_faa_nat`] falls back to when the feed fails.
//!
//! Named points come without coordinates: [`resolve_points`] places them
//! with any source of navigation points.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ThrustError;

/// The public FAA feed of the current North Atlantic tracks.
pub const FAA_NAT_URL: &str = "https://nms.aim.faa.gov/datanat/nat.json";

/// The FAA text page of the current North Atlantic track messages, the
/// fallback of [`fetch_faa_nat`].
pub const FAA_NAT_TEXT_URL: &str = "https://notams.aim.faa.gov/nat.html";

/// A point of an oceanic track: a named fix, or coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct TrackPoint {
    /// The point as written in the message, e.g. `RESNO`, `55/20`, `52N140W`
    pub name: String,
    /// Latitude in degrees, for points given as coordinates
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    /// Longitude in degrees, for points given as coordinates
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
}

/// An oceanic track, valid over a period of time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct OceanicTrack {
    /// `NAT`
    pub system: String,
    /// The identifier of the track, a letter (e.g. `A`)
    pub ident: String,
    /// `east` or `west`, when the message tells
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// The publishing center: CZQX (Gander) or EGGX (Shanwick)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The NOTAM number, e.g. `CZQX1217/26`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notam: Option<String>,
    /// The track message identifier (TMI), e.g. `351`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmi: Option<String>,
    /// Start of validity, ISO 8601 UTC (e.g. `2026-12-17T01:00:00Z`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    /// End of validity, ISO 8601 UTC
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_to: Option<String>,
    /// The points of the track, in order
    pub points: Vec<TrackPoint>,
    /// Flight levels for eastbound traffic (NAT)
    #[serde(default)]
    pub east_levels: Vec<u16>,
    /// Flight levels for westbound traffic (NAT)
    #[serde(default)]
    pub west_levels: Vec<u16>,
    /// North American routes (NAR), from an inland fix to the oceanic entry
    /// point, e.g. `N701A`
    #[serde(default)]
    pub nar: Vec<String>,
    /// European routes, from the oceanic exit point
    #[serde(default)]
    pub eur: Vec<String>,
    /// Remarks attached to the track
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remarks: Option<String>,
}

impl OceanicTrack {
    fn new(system: &str, ident: &str) -> Self {
        OceanicTrack {
            system: system.to_string(),
            ident: ident.to_string(),
            direction: None,
            source: None,
            notam: None,
            tmi: None,
            valid_from: None,
            valid_to: None,
            points: Vec::new(),
            east_levels: Vec::new(),
            west_levels: Vec::new(),
            nar: Vec::new(),
            eur: Vec::new(),
            remarks: None,
        }
    }
}

/// Parses the coordinates of a track point.
///
/// Accepted forms: `55/20` (55°N 20°W), `5230/50` (52°30'N 50°W),
/// `52N030W`, `5230N03000W`.
pub fn parse_coordinates(token: &str) -> Option<(f64, f64)> {
    let token = token.trim().trim_end_matches('-');
    if let Some((lat, lon)) = token.split_once('/') {
        // North Atlantic shorthand: north latitude, west longitude
        let lat = degrees(lat, 2)?;
        let lon = degrees(lon, if lon.len() % 2 == 0 { 2 } else { 3 })?;
        return Some((lat, -lon));
    }
    let n = token.find(['N', 'S'])?;
    let (lat, rest) = token.split_at(n);
    let (hemisphere, lon) = rest.split_at(1);
    let (lon, east_west) = lon.split_at(lon.len().checked_sub(1)?);
    if !matches!(east_west, "E" | "W") {
        return None;
    }
    let lat = degrees(lat, 2)?;
    let lon = degrees(lon, if lon.len() % 2 == 0 { 2 } else { 3 })?;
    let lat = if hemisphere == "S" { -lat } else { lat };
    let lon = if east_west == "W" { -lon } else { lon };
    Some((lat, lon))
}

/// Degrees from `dd`, `ddmm`, `ddd` or `dddmm` (with `width` digits for the
/// degrees).
fn degrees(text: &str, width: usize) -> Option<f64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match text.len() - width {
        0 => text.parse().ok(),
        2 => {
            let deg: f64 = text[..width].parse().ok()?;
            let min: f64 = text[width..].parse().ok()?;
            (min < 60.0).then_some(deg + min / 60.0)
        }
        _ => None,
    }
}

fn track_point(token: &str) -> TrackPoint {
    let name = token.trim().trim_end_matches('-').to_string();
    let coords = parse_coordinates(&name);
    TrackPoint {
        latitude: coords.map(|c| c.0),
        longitude: coords.map(|c| c.1),
        name,
    }
}

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

/// `DEC 17/0100Z` → (month, day, hour, minute)
fn nat_time(text: &str) -> Option<(u32, u32, u32, u32)> {
    let (month, rest) = text.trim().split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)? as u32 + 1;
    let (day, time) = rest.trim().split_once('/')?;
    let time = time.trim_end_matches('Z');
    if time.len() != 4 {
        return None;
    }
    Some((
        month,
        day.parse().ok()?,
        time[..2].parse().ok()?,
        time[2..].parse().ok()?,
    ))
}

/// The validity of a North Atlantic track message:
/// `DEC 17/0100Z TO DEC 17/0800Z`, in a given year.
fn nat_validity(line: &str, year: i32) -> Option<(String, String)> {
    let (from, to) = line.split_once(" TO ")?;
    let (m0, d0, h0, n0) = nat_time(from)?;
    let (m1, d1, h1, n1) = nat_time(to)?;
    // a message published in December may be valid in January
    let year1 = if m1 < m0 { year + 1 } else { year };
    Some((
        format!("{year:04}-{m0:02}-{d0:02}T{h0:02}:{n0:02}:00Z"),
        format!("{year1:04}-{m1:02}-{d1:02}T{h1:02}:{n1:02}:00Z"),
    ))
}

fn levels(text: &str) -> Vec<u16> {
    text.split_whitespace().filter_map(|t| t.parse().ok()).collect()
}

fn clean(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches('-')
        .trim()
        .to_string()
}

/// Parses a North Atlantic track message, in one or several parts.
///
/// The year is needed to date the validity period (`DEC 17/0100Z TO DEC
/// 17/0800Z`), which is not in the message.
pub fn parse_nat(text: &str, year: i32) -> Vec<OceanicTrack> {
    let mut tracks: Vec<OceanicTrack> = Vec::new();
    let mut validity: Option<(String, String)> = None;
    let mut tmi: Option<String> = None;
    let mut in_remarks = false;

    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("REMARKS") {
            in_remarks = true;
        }
        if let Some(idx) = line.find("TMI IS") {
            tmi = line[idx + 6..]
                .split(|c: char| !c.is_ascii_alphanumeric())
                .find(|t| !t.is_empty())
                .map(str::to_string);
        }
        if line.starts_with("NAT-") || line.starts_with("PART ") || line.starts_with("END OF PART") {
            in_remarks = false;
            continue;
        }
        if let Some(v) = nat_validity(line, year) {
            validity = Some(v);
            continue;
        }
        if in_remarks {
            continue;
        }
        if let Some(rest) = line.strip_prefix("EAST LVLS") {
            if let Some(track) = tracks.last_mut() {
                track.east_levels = levels(rest);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("WEST LVLS") {
            if let Some(track) = tracks.last_mut() {
                track.west_levels = levels(rest);
            }
            continue;
        }
        let route = ["EUR RTS EAST", "EUR RTS WEST", "NAR"]
            .iter()
            .find_map(|kind| line.strip_prefix(kind).map(|rest| (kind, rest)));
        if let Some((kind, rest)) = route {
            let rest = clean(rest);
            if let Some(track) = tracks.last_mut() {
                let names = rest
                    .split_whitespace()
                    .filter(|name| *name != "NIL")
                    .map(str::to_string);
                if *kind == "NAR" {
                    track.nar.extend(names);
                } else {
                    track.eur.extend(names);
                }
            }
            continue;
        }
        // a track: a letter, then at least two points
        let mut tokens = line.split_whitespace();
        let ident = tokens.next().unwrap_or_default();
        let points: Vec<&str> = tokens.collect();
        if ident.len() == 1 && ident.chars().all(|c| c.is_ascii_uppercase()) && points.len() >= 2 {
            let mut track = OceanicTrack::new("NAT", ident);
            track.points = points.iter().map(|p| track_point(p)).collect();
            if let Some((from, to)) = &validity {
                track.valid_from = Some(from.clone());
                track.valid_to = Some(to.clone());
            }
            tracks.push(track);
        }
    }

    for track in &mut tracks {
        track.tmi = tmi.clone();
        track.direction = match (track.east_levels.is_empty(), track.west_levels.is_empty()) {
            (false, true) => Some("east".to_string()),
            (true, false) => Some("west".to_string()),
            _ => None,
        };
    }
    tracks
}

/// ISO 8601 without fractional seconds: `2026-11-04T07:00:00.000Z` →
/// `2026-11-04T07:00:00Z`
fn iso(text: &str) -> String {
    match text.split_once('.') {
        Some((head, _)) => format!("{head}Z"),
        None => text.to_string(),
    }
}

fn year_of(iso: &str) -> Option<i32> {
    iso.get(..4)?.parse().ok()
}

/// One NOTAM: the text with its metadata.
struct Notam {
    number: Option<String>,
    location: Option<String>,
    start: Option<String>,
    end: Option<String>,
    part: i64,
    text: String,
}

/// Parses NAT NOTAMs, grouping the parts of each message.
fn parse_notams(mut notams: Vec<Notam>) -> Vec<OceanicTrack> {
    notams.sort_by(|a, b| (&a.number, a.part).cmp(&(&b.number, b.part)));
    let mut tracks = Vec::new();
    let mut i = 0;
    while i < notams.len() {
        let first = &notams[i];
        let mut j = i + 1;
        while j < notams.len() && notams[j].number == first.number && first.number.is_some() {
            j += 1;
        }
        let text = notams[i..j]
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let year = first.start.as_deref().and_then(year_of).unwrap_or(1970);
        let mut parsed = parse_nat(&text, year);
        for track in &mut parsed {
            track.notam = first.number.clone();
            track.source = first.location.clone();
            // the validity of the NOTAM, with the year
            if first.start.is_some() {
                track.valid_from = first.start.clone();
            }
            if first.end.is_some() {
                track.valid_to = first.end.clone();
            }
        }
        tracks.extend(parsed);
        i = j;
    }
    tracks
}

fn string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parses the public FAA feed of North Atlantic tracks
/// (<https://nms.aim.faa.gov/datanat/nat.json>).
pub fn parse_faa_nat(json: &str) -> Result<Vec<OceanicTrack>, ThrustError> {
    let value: Value = serde_json::from_str(json)?;
    let items = value
        .as_array()
        .ok_or_else(|| ThrustError::InvalidData("expected a JSON array".to_string()))?;
    let notams = items
        .iter()
        .filter_map(|item| {
            Some(Notam {
                number: string(item, "notam_number_formatted"),
                location: string(item, "icao_id"),
                start: string(item, "start_datetime").map(|s| iso(&s)),
                end: string(item, "end_datetime").map(|s| iso(&s)),
                part: item.get("part_no").and_then(Value::as_i64).unwrap_or(0),
                text: string(item, "condition_message")?.replace('\r', ""),
            })
        })
        .collect();
    Ok(parse_notams(notams))
}

/// Places the named points of tracks (e.g. `RESNO`), which come without
/// coordinates in the messages.
///
/// `candidates` returns the possible positions of a name, from any source of
/// navigation data. When a name has several positions, the nearest to the
/// neighbouring points of the track is kept. Returns the number of points
/// left without coordinates.
pub fn resolve_points<F>(tracks: &mut [OceanicTrack], mut candidates: F) -> usize
where
    F: FnMut(&str) -> Vec<(f64, f64)>,
{
    let mut unresolved = 0;
    for track in tracks.iter_mut() {
        for i in 0..track.points.len() {
            if track.points[i].latitude.is_some() {
                continue;
            }
            let options = candidates(&track.points[i].name);
            if options.is_empty() {
                unresolved += 1;
                continue;
            }
            let position = |p: &TrackPoint| p.latitude.zip(p.longitude);
            let reference = track.points[..i]
                .iter()
                .rev()
                .find_map(position)
                .or_else(|| track.points[i + 1..].iter().find_map(position));
            let best = match reference {
                Some((lat0, lon0)) => {
                    let cos = lat0.to_radians().cos();
                    let distance = |&(lat, lon): &(f64, f64)| {
                        let dlon = ((lon - lon0 + 540.0) % 360.0 - 180.0) * cos;
                        (lat - lat0).powi(2) + dlon.powi(2)
                    };
                    options
                        .iter()
                        .copied()
                        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                        .unwrap_or(options[0])
                }
                None => options[0],
            };
            track.points[i].latitude = Some(best.0);
            track.points[i].longitude = Some(best.1);
        }
    }
    unresolved
}

/// Parses the FAA text page of North Atlantic track messages
/// (<https://notams.aim.faa.gov/nat.html>): the messages of Gander and
/// Shanwick, each after a header line ending with the address of the
/// center (`EGGXZOZX`, `CZQXZQZX`).
///
/// The page does not tell the year: the validity periods are dated in
/// `year`.
pub fn parse_faa_nat_text(raw: &str, year: i32) -> Vec<OceanicTrack> {
    // control characters of the teletype messages, and HTML tags
    let text = raw.replace(['\u{2}', '\u{3}', '\u{b}', '\r'], "\n");
    let mut plain = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                plain.push(' ');
            }
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }

    // one message per center
    let mut messages: Vec<(Option<String>, String)> = vec![(None, String::new())];
    for line in plain.lines().map(|l| l.trim().trim_start_matches('(')) {
        if line.ends_with("ZOZX") || line.ends_with("ZQZX") {
            // `171125 EGGXZOZX` → EGGX
            let center = line
                .split_whitespace()
                .last()
                .and_then(|address| address.get(..4))
                .map(str::to_string);
            messages.push((center, String::new()));
            continue;
        }
        let body = &mut messages.last_mut().expect("not empty").1;
        body.push_str(line);
        body.push('\n');
    }
    messages
        .into_iter()
        .flat_map(|(center, body)| {
            let mut tracks = parse_nat(&body, year);
            for track in &mut tracks {
                track.source = center.clone();
            }
            tracks
        })
        .collect()
}

/// Fetches and parses the current North Atlantic tracks from the FAA: the
/// JSON feed ([`FAA_NAT_URL`]), or when it fails or has no tracks, the text
/// page ([`FAA_NAT_TEXT_URL`]).
pub fn fetch_faa_nat() -> Result<Vec<OceanicTrack>, ThrustError> {
    with_fallback(fetch_faa_nat_json, fetch_faa_nat_text)
}

/// [`fetch_faa_nat`] with another client: `get` returns the text of a URL
/// ([`FAA_NAT_URL`], then [`FAA_NAT_TEXT_URL`] when the feed fails or has
/// no tracks), the text page being dated in `year`. This is how the
/// bindings fetch the tracks (with the HTTP client of their platform), with
/// the same fallback.
pub fn fetch_faa_nat_with(
    mut get: impl FnMut(&str) -> Result<String, ThrustError>,
    year: i32,
) -> Result<Vec<OceanicTrack>, ThrustError> {
    let json = get(FAA_NAT_URL).and_then(|text| parse_faa_nat(&text));
    with_fallback(|| json, || Ok(parse_faa_nat_text(&get(FAA_NAT_TEXT_URL)?, year)))
}

/// The tracks of `primary`, or of `fallback` when `primary` fails or finds
/// no track. When both fail, the error tells both reasons.
fn with_fallback(
    primary: impl FnOnce() -> Result<Vec<OceanicTrack>, ThrustError>,
    fallback: impl FnOnce() -> Result<Vec<OceanicTrack>, ThrustError>,
) -> Result<Vec<OceanicTrack>, ThrustError> {
    let first = match primary() {
        Ok(tracks) if !tracks.is_empty() => return Ok(tracks),
        other => other,
    };
    match (first, fallback()) {
        (_, Ok(tracks)) if !tracks.is_empty() => Ok(tracks),
        (Ok(empty), _) => Ok(empty),
        // the primary source failed, the fallback has no track
        (Err(e), Ok(_)) => Err(e),
        (Err(e1), Err(e2)) => Err(format!("FAA NAT feed: {e1}; text page: {e2}").into()),
    }
}

#[cfg(feature = "net")]
fn fetch_text(url: &str) -> Result<String, ThrustError> {
    Ok(reqwest::blocking::Client::new()
        .get(url)
        .timeout(std::time::Duration::from_secs(60))
        .send()?
        .error_for_status()?
        .text()?)
}

fn fetch_faa_nat_json() -> Result<Vec<OceanicTrack>, ThrustError> {
    #[cfg(not(feature = "net"))]
    {
        Err("network fetch is disabled; enable feature 'net'".into())
    }

    #[cfg(feature = "net")]
    {
        parse_faa_nat(&fetch_text(FAA_NAT_URL)?)
    }
}

fn fetch_faa_nat_text() -> Result<Vec<OceanicTrack>, ThrustError> {
    #[cfg(not(feature = "net"))]
    {
        Err("network fetch is disabled; enable feature 'net'".into())
    }

    #[cfg(feature = "net")]
    {
        use chrono::Datelike;
        let year = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).year();
        Ok(parse_faa_nat_text(&fetch_text(FAA_NAT_TEXT_URL)?, year))
    }
}

/// The name of a point of a resolved route, if any.
fn point_name(point: &crate::data::eurocontrol::database::ResolvedPoint) -> Option<&str> {
    use crate::data::eurocontrol::database::ResolvedPoint;
    match point {
        ResolvedPoint::AirportHeliport(a) => Some(&a.icao),
        ResolvedPoint::Navaid(n) => n.name.as_deref(),
        ResolvedPoint::DesignatedPoint(p) => Some(&p.designator),
        _ => None,
    }
}

/// Expands the North Atlantic Tracks of a route (`PIKIL NATD HOIST`): the
/// direct segment between the entry and exit points, as resolved by
/// [`AirwayDatabase::enrich_route`](crate::data::eurocontrol::database::AirwayDatabase::enrich_route),
/// is replaced with the points of the track valid at `when`, named after
/// the track. Tracks not found are left direct. The named points of the
/// tracks need no coordinates: only the points given as coordinates are
/// added.
pub fn expand_tracks(
    elements: &[crate::data::field15::Field15Element],
    mut segments: Vec<crate::data::eurocontrol::database::ResolvedRouteSegment>,
    tracks: &[OceanicTrack],
    when: chrono::DateTime<chrono::Utc>,
) -> Vec<crate::data::eurocontrol::database::ResolvedRouteSegment> {
    use crate::data::eurocontrol::database::{ResolvedPoint, ResolvedRouteSegment};
    use crate::data::field15::{Connector, Field15Element, Point};

    let names: Vec<&Field15Element> = elements
        .iter()
        .filter(|e| !matches!(e, Field15Element::Modifier(_)))
        .collect();
    let parse = |v: &Option<String>| {
        v.as_deref()
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .map(|t| t.with_timezone(&chrono::Utc))
    };
    let valid = |t: &OceanicTrack| {
        parse(&t.valid_from).is_none_or(|from| from <= when) && parse(&t.valid_to).is_none_or(|to| when <= to)
    };
    // `when` is often the departure time, before the crossing: else the
    // first track valid within the next 18 hours
    let soon = |t: &OceanicTrack| {
        parse(&t.valid_from).filter(|from| *from > when && *from <= when + chrono::Duration::hours(18))
    };
    for window in names.windows(3) {
        let [Field15Element::Point(Point::Waypoint(entry)), Field15Element::Connector(Connector::Nat(nat)), Field15Element::Point(Point::Waypoint(exit))] =
            window
        else {
            continue;
        };
        let ident = nat.trim_start_matches("NAT");
        let same = |t: &&OceanicTrack| t.system == "NAT" && t.ident == ident;
        let track = tracks.iter().filter(same).find(|t| valid(t)).or_else(|| {
            tracks
                .iter()
                .filter(same)
                .filter_map(|t| soon(t).map(|f| (f, t)))
                .min_by_key(|(f, _)| *f)
                .map(|(_, t)| t)
        });
        let Some(track) = track else {
            continue;
        };
        let Some(j) = segments
            .iter()
            .position(|s| point_name(&s.start) == Some(entry) && point_name(&s.end) == Some(exit))
        else {
            continue;
        };
        let segment = segments[j].clone();
        // the points of the track between the entry and exit points (the
        // whole track when they are not on it): `DOGAL NATX BEXET` is the
        // last segment of the track only
        let first = track.points.iter().position(|p| p.name == *entry).map_or(0, |i| i + 1);
        let last = track
            .points
            .iter()
            .rposition(|p| p.name == *exit)
            .unwrap_or(track.points.len());
        let mut path = vec![segment.start.clone()];
        for point in track.points.get(first..last.max(first)).unwrap_or_default() {
            if let (Some(latitude), Some(longitude)) = (point.latitude, point.longitude) {
                path.push(ResolvedPoint::Coordinates { latitude, longitude });
            }
        }
        path.push(segment.end.clone());
        let expanded: Vec<ResolvedRouteSegment> = path
            .windows(2)
            .map(|pair| ResolvedRouteSegment {
                start: pair[0].clone(),
                end: pair[1].clone(),
                name: Some(nat.clone()),
                altitude: segment.altitude.clone(),
                speed: segment.speed.clone(),
            })
            .collect();
        segments.splice(j..j + 1, expanded);
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAT_PART_1: &str = "NAT-1/2 TRACKS FLS 340/400 INCLUSIVE
DEC 31/1130Z TO JAN 01/1900Z
PART ONE OF TWO PARTS-
A SAXAN 5230/50 5330/40 5330/30 5330/20 NEBIN OLGON
EAST LVLS NIL
WEST LVLS 340 350 360
EUR RTS WEST NIL
NAR N619B N605A-
END OF PART ONE OF TWO PARTS";

    const NAT_PART_2: &str = "NAT-2/2 TRACKS FLS 340/400 INCLUSIVE
DEC 31/1130Z TO JAN 01/1900Z
PART TWO OF TWO PARTS-
B RESNO 55/20 55/30 54/40 53/50 RIKAL
EAST LVLS NIL
WEST LVLS 370 380
EUR RTS WEST NIL
NAR NIL-
REMARKS:
1.TMI IS 365 AND OPERATORS ARE REMINDED TO INCLUDE THE TMI NUMBER.
2.A REMARK THAT LOOKS LIKE A TRACK
END OF PART TWO OF TWO PARTS";

    #[test]
    fn coordinates() {
        assert_eq!(parse_coordinates("55/20"), Some((55.0, -20.0)));
        assert_eq!(parse_coordinates("5230/50"), Some((52.5, -50.0)));
        assert_eq!(parse_coordinates("52N140W"), Some((52.0, -140.0)));
        assert_eq!(parse_coordinates("50N180E"), Some((50.0, 180.0)));
        assert_eq!(parse_coordinates("5230N14030W"), Some((52.5, -140.5)));
        assert_eq!(parse_coordinates("RESNO"), None);
        assert_eq!(parse_coordinates("NEBIN"), None);
    }

    #[test]
    fn nat_message() {
        let tracks = parse_nat(&format!("{NAT_PART_1}\n{NAT_PART_2}"), 2026);
        assert_eq!(tracks.len(), 2);
        let a = &tracks[0];
        assert_eq!(a.ident, "A");
        assert_eq!(a.direction.as_deref(), Some("west"));
        assert_eq!(a.valid_from.as_deref(), Some("2026-12-31T11:30:00Z"));
        assert_eq!(a.valid_to.as_deref(), Some("2027-01-01T19:00:00Z"));
        assert_eq!(a.tmi.as_deref(), Some("365"));
        assert_eq!(a.points.len(), 7);
        assert_eq!(a.points[1].latitude, Some(52.5));
        assert_eq!(a.points[1].longitude, Some(-50.0));
        assert_eq!(a.west_levels, vec![340, 350, 360]);
        assert_eq!(a.nar, vec!["N619B", "N605A"]);
        assert!(a.eur.is_empty());
        assert!(tracks[1].nar.is_empty());
    }

    #[test]
    fn faa_feed() {
        let json = serde_json::json!([
            {"notam_number_formatted": "EGGX1231/26", "icao_id": "EGGX", "part_no": 2,
             "start_datetime": "2026-12-31T11:30:00Z", "end_datetime": "2027-01-01T19:00:00Z",
             "condition_message": NAT_PART_2.replace('\n', "\r\n")},
            {"notam_number_formatted": "EGGX1231/26", "icao_id": "EGGX", "part_no": 1,
             "start_datetime": "2026-12-31T11:30:00Z", "end_datetime": "2027-01-01T19:00:00Z",
             "condition_message": NAT_PART_1.replace('\n', "\r\n")}
        ]);
        let tracks = parse_faa_nat(&json.to_string()).unwrap();
        assert_eq!(tracks.iter().map(|t| t.ident.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(tracks[0].source.as_deref(), Some("EGGX"));
        assert_eq!(tracks[0].notam.as_deref(), Some("EGGX1231/26"));
        assert_eq!(tracks[1].tmi.as_deref(), Some("365"));
    }

    #[test]
    fn faa_text_page() {
        let page = format!("<html><pre>\u{2}FF CYZZ\n171200 CZQXZQZX\n({NAT_PART_1}\n{NAT_PART_2})\u{3}</pre></html>");
        let tracks = parse_faa_nat_text(&page, 2026);
        assert_eq!(tracks.iter().map(|t| t.ident.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(tracks[0].source.as_deref(), Some("CZQX"));
        assert_eq!(tracks[0].valid_from.as_deref(), Some("2026-12-31T11:30:00Z"));
        assert_eq!(tracks[1].tmi.as_deref(), Some("365"));
    }

    #[test]
    fn fallback() {
        let track = || parse_nat(NAT_PART_1, 2026);
        let fail = || -> Result<Vec<OceanicTrack>, ThrustError> { Err("down".into()) };
        let none = || -> Result<Vec<OceanicTrack>, ThrustError> { Ok(Vec::new()) };
        let never = || -> Result<Vec<OceanicTrack>, ThrustError> { panic!("fallback called") };

        // the primary source works: no fallback
        assert_eq!(with_fallback(|| Ok(track()), never).unwrap(), track());
        // the primary source fails, or has no track: the fallback
        assert_eq!(with_fallback(fail, || Ok(track())).unwrap(), track());
        assert_eq!(with_fallback(none, || Ok(track())).unwrap(), track());
        // both fail: both reasons
        let error = with_fallback(fail, fail).unwrap_err().to_string();
        assert!(error.contains("FAA NAT feed") && error.contains("text page"), "{error}");
        // no track anywhere, but no error from the primary source
        assert!(with_fallback(none, fail).unwrap().is_empty());
        // the primary error, when the fallback has no track
        assert!(with_fallback(fail, none).unwrap_err().to_string().contains("down"));
    }

    #[test]
    fn fetch_with() {
        let page = format!("<pre>\u{2}FF CYZZ\n171200 CZQXZQZX\n({NAT_PART_1}\n{NAT_PART_2})\u{3}</pre>");
        let mut urls = Vec::new();
        let tracks = fetch_faa_nat_with(
            |url| {
                urls.push(url.to_string());
                if url == FAA_NAT_URL {
                    Err("down".into())
                } else {
                    Ok(page.clone())
                }
            },
            2026,
        )
        .unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(urls, [FAA_NAT_URL, FAA_NAT_TEXT_URL]);
    }

    #[test]
    fn resolve() {
        let mut tracks = parse_nat(NAT_PART_2, 2026);
        let unresolved = resolve_points(&mut tracks, |name| match name {
            // two candidates: the nearest to 55/20 is kept
            "RESNO" => vec![(-10.0, 100.0), (55.0, -15.0)],
            _ => vec![],
        });
        assert_eq!(unresolved, 1); // RIKAL
        assert_eq!(tracks[0].points[0].latitude, Some(55.0));
        assert_eq!(tracks[0].points[0].longitude, Some(-15.0));
        assert_eq!(tracks[0].points[5].latitude, None);
    }
}
