//! Organized track systems over the oceans: North Atlantic Tracks (NAT) and
//! the Pacific Organized Track System (PACOTS).
//!
//! Tracks are published as NOTAMs, several times a day, and are valid for a
//! few hours. This module parses the messages into [`OceanicTrack`] values,
//! with their validity period, so that they can be stored with their dates:
//!
//! - North Atlantic track messages, sent in parts by Gander (CZQX) and
//!   Shanwick (EGGX), with [`parse_nat`];
//! - the public FAA feed of the current North Atlantic tracks
//!   (<https://nms.aim.faa.gov/datanat/nat.json>), with [`parse_faa_nat`];
//! - Pacific track messages, with [`parse_pacots`]: the one-line track
//!   definition messages (`TDM TRK`) of Oakland (KZAK), and the `FLEX ROUTE`
//!   blocks of Fukuoka (RJJJ);
//! - responses of the FAA NOTAM Management Service (NMS) API, which carries
//!   both systems, with [`parse_nms_notams`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ThrustError;

/// The public FAA feed of the current North Atlantic tracks.
pub const FAA_NAT_URL: &str = "https://nms.aim.faa.gov/datanat/nat.json";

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

/// A connecting route of an oceanic track, e.g. North American routes (NAR),
/// European routes, or the domestic routes to Japan or to the US west coast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct TrackRoute {
    /// The kind of route as written in the message, e.g. `NAR`,
    /// `EUR RTS EAST`, `JAPAN ROUTE`, `RTS`
    pub kind: String,
    /// The route itself
    pub route: String,
}

/// An oceanic track, valid over a period of time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct OceanicTrack {
    /// `NAT` or `PACOTS`
    pub system: String,
    /// The identifier of the track: a letter (e.g. `A`) or a number (e.g. `11`)
    pub ident: String,
    /// `east` or `west`, when the message tells
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// The publishing center: CZQX, EGGX, KZAK, RJJJ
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
    pub east_levels: Vec<u16>,
    /// Flight levels for westbound traffic (NAT)
    pub west_levels: Vec<u16>,
    /// The connecting routes
    pub routes: Vec<TrackRoute>,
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
            routes: Vec::new(),
            remarks: None,
        }
    }
}

/// Parses the coordinates of a track point.
///
/// Accepted forms: `55/20` (55°N 20°W), `5230/50` (52°30'N 50°W),
/// `52N140W`, `50N180E`, `5230N14000W`.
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
                if rest != "NIL" && !rest.is_empty() {
                    track.routes.push(TrackRoute {
                        kind: kind.to_string(),
                        route: rest,
                    });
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

/// `2611031900` (yymmddhhmm) → ISO 8601
fn tdm_time(text: &str) -> Option<String> {
    if text.len() != 10 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!(
        "20{}-{}-{}T{}:{}:00Z",
        &text[..2],
        &text[2..4],
        &text[4..6],
        &text[6..8],
        &text[8..10]
    ))
}

/// Oakland track definition messages:
/// `(TDM TRK E 261103190001 2611031900 2611040800 BOXER ... RTS/... RMK/...)`
fn parse_tdm(text: &str) -> Vec<OceanicTrack> {
    let mut tracks = Vec::new();
    for message in text.split("TDM TRK").skip(1) {
        let message = message.split(')').next().unwrap_or(message);
        let (body, remarks) = match message.split_once("RMK/") {
            Some((body, remarks)) => (body, Some(clean(remarks))),
            None => (message, None),
        };
        let (body, routes) = match body.split_once("RTS/") {
            Some((body, routes)) => (body, Some(clean(routes))),
            None => (body, None),
        };
        let tokens: Vec<&str> = body.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        let mut track = OceanicTrack::new("PACOTS", tokens[0]);
        track.tmi = Some(tokens[1].to_string());
        track.valid_from = tdm_time(tokens[2]);
        track.valid_to = tdm_time(tokens[3]);
        track.direction = Some(
            if tokens[0].chars().all(|c| c.is_ascii_digit()) {
                "east"
            } else {
                "west"
            }
            .to_string(),
        );
        track.points = tokens[4..].iter().map(|p| track_point(p)).collect();
        if let Some(routes) = routes.filter(|r| !r.is_empty()) {
            track.routes.push(TrackRoute {
                kind: "RTS".to_string(),
                route: routes,
            });
        }
        track.remarks = remarks.filter(|r| !r.is_empty() && r != "0");
        tracks.push(track);
    }
    tracks
}

/// Fukuoka messages: `TRACK 1.` followed by `FLEX ROUTE : ...`, other routes
/// and remarks, with continuation lines.
fn parse_flex(text: &str) -> Vec<OceanicTrack> {
    let mut tracks: Vec<OceanicTrack> = Vec::new();
    let direction = if text.contains("EASTBOUND") {
        Some("east".to_string())
    } else if text.contains("WESTBOUND") {
        Some("west".to_string())
    } else {
        None
    };
    // (field, content) of the current track
    let mut fields: Vec<(String, String)> = Vec::new();

    fn finish(track: Option<&mut OceanicTrack>, fields: &mut Vec<(String, String)>) {
        let Some(track) = track else {
            fields.clear();
            return;
        };
        let mut remarks = Vec::new();
        for (field, content) in fields.drain(..) {
            let content = clean(&content);
            match field.as_str() {
                "FLEX ROUTE" => track.points = content.split_whitespace().map(track_point).collect(),
                "RMK" => remarks.push(content),
                _ => track.routes.push(TrackRoute {
                    kind: field,
                    route: content,
                }),
            }
        }
        if !remarks.is_empty() {
            track.remarks = Some(remarks.join(" "));
        }
    }

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(ident) = trimmed.strip_prefix("TRACK ") {
            finish(tracks.last_mut(), &mut fields);
            let ident = ident.trim_end_matches('.').trim();
            let mut track = OceanicTrack::new("PACOTS", ident);
            track.direction = direction.clone();
            tracks.push(track);
            continue;
        }
        if tracks.is_empty() || trimmed.is_empty() {
            continue;
        }
        match trimmed.split_once(" : ") {
            Some((field, content)) => fields.push((clean(field), content.to_string())),
            None => {
                if let Some((_, content)) = fields.last_mut() {
                    content.push(' ');
                    content.push_str(trimmed);
                }
            }
        }
    }
    finish(tracks.last_mut(), &mut fields);
    tracks
}

/// Parses a Pacific track message: Oakland track definition messages
/// (`TDM TRK`) or Fukuoka `FLEX ROUTE` blocks.
///
/// Oakland messages contain their validity; for Fukuoka messages, the
/// validity is the one of the NOTAM, passed as `valid_from` and `valid_to`
/// (ISO 8601).
pub fn parse_pacots(text: &str, valid_from: Option<&str>, valid_to: Option<&str>) -> Vec<OceanicTrack> {
    let mut tracks = if text.contains("TDM TRK") {
        let mut tracks = parse_tdm(text);
        for track in &mut tracks {
            track.source = Some("KZAK".to_string());
        }
        tracks
    } else {
        parse_flex(text)
    };
    for track in &mut tracks {
        if track.valid_from.is_none() {
            track.valid_from = valid_from.map(str::to_string);
        }
        if track.valid_to.is_none() {
            track.valid_to = valid_to.map(str::to_string);
        }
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

/// Parses NOTAMs (NAT or PACOTS), grouping the parts of NAT messages.
fn parse_notams(mut notams: Vec<Notam>) -> Vec<OceanicTrack> {
    notams.sort_by(|a, b| (&a.number, a.part).cmp(&(&b.number, b.part)));
    let mut tracks = Vec::new();
    let mut i = 0;
    while i < notams.len() {
        let first = &notams[i];
        let mut j = i + 1;
        let is_nat = first.text.contains("NAT-") || first.text.contains("EAST LVLS");
        if is_nat {
            while j < notams.len() && notams[j].number == first.number && first.number.is_some() {
                j += 1;
            }
        }
        let text = notams[i..j]
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut parsed = if is_nat {
            let year = first.start.as_deref().and_then(year_of).unwrap_or(1970);
            parse_nat(&text, year)
        } else {
            parse_pacots(&text, first.start.as_deref(), first.end.as_deref())
        };
        for track in &mut parsed {
            track.notam = first.number.clone();
            if first.location.is_some() {
                track.source = first.location.clone();
            }
            // the NOTAM validity is authoritative when present
            if is_nat {
                if let Some(start) = &first.start {
                    track.valid_from = Some(start.clone());
                }
                if let Some(end) = &first.end {
                    track.valid_to = Some(end.clone());
                }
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

/// Parses a response of the FAA NOTAM Management Service (NMS) API, in
/// GeoJSON, with NOTAMs from CZQX, EGGX (NAT), KZAK or RJJJ (PACOTS).
pub fn parse_nms_notams(json: &str) -> Result<Vec<OceanicTrack>, ThrustError> {
    let value: Value = serde_json::from_str(json)?;
    let features = value
        .pointer("/data/geojson")
        .or_else(|| value.get("features"))
        .and_then(Value::as_array)
        .ok_or_else(|| ThrustError::InvalidData("no NOTAM features found".to_string()))?;
    let notams = features
        .iter()
        .filter_map(|feature| {
            let notam = feature.pointer("/properties/coreNOTAMData/notam")?;
            let text = string(notam, "text")?.replace('\r', "");
            // the part number of NAT messages: NAT-2/3
            let part = text
                .split_once("NAT-")
                .and_then(|(_, rest)| rest.split('/').next())
                .and_then(|p| p.parse().ok())
                .unwrap_or(0);
            Some(Notam {
                number: string(notam, "number"),
                location: string(notam, "icaoLocation"),
                start: string(notam, "effectiveStart").map(|s| iso(&s)),
                end: string(notam, "effectiveEnd").map(|s| iso(&s)),
                part,
                text,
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

/// Fetches and parses the current North Atlantic tracks from the FAA.
pub fn fetch_faa_nat() -> Result<Vec<OceanicTrack>, ThrustError> {
    #[cfg(not(feature = "net"))]
    {
        Err("network fetch is disabled; enable feature 'net'".into())
    }

    #[cfg(feature = "net")]
    {
        let text = reqwest::blocking::Client::new()
            .get(FAA_NAT_URL)
            .timeout(std::time::Duration::from_secs(60))
            .send()?
            .error_for_status()?
            .text()?;
        parse_faa_nat(&text)
    }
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
        assert_eq!(a.routes[0].route, "N619B N605A");
        assert!(tracks[1].routes.is_empty());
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

    #[test]
    fn oakland_tdm() {
        let text = "(TDM TRK H 261103190001 2611031900 2611040800 BAART BARAZ BILLO 30N150W 29N160W \
            28N170W 27N180E 26N170E 25N160E 24N150E 23N140E TUNTO RTS/KSFO GNNRR BAART KLAX MCKEY \
            LIBBO BRINY BAART TUNTO R595 SEDKU RCTP TUNTO IGURU VHHH \
            RMK/TRK H ONLY AVAILABLE TO ACFT LANDING RCTP OR SOUTH )";
        let tracks = parse_pacots(text, None, None);
        assert_eq!(tracks.len(), 1);
        let h = &tracks[0];
        assert_eq!(h.ident, "H");
        assert_eq!(h.direction.as_deref(), Some("west"));
        assert_eq!(h.source.as_deref(), Some("KZAK"));
        assert_eq!(h.valid_from.as_deref(), Some("2026-11-03T19:00:00Z"));
        assert_eq!(h.valid_to.as_deref(), Some("2026-11-04T08:00:00Z"));
        assert_eq!(h.points.len(), 12);
        assert_eq!(h.points[6].longitude, Some(180.0));
        assert_eq!(h.routes[0].kind, "RTS");
        assert_eq!(
            h.remarks.as_deref(),
            Some("TRK H ONLY AVAILABLE TO ACFT LANDING RCTP OR SOUTH")
        );
    }

    #[test]
    fn fukuoka_flex() {
        let text = "EASTBOUND PACOTS TRACKS BETWEEN SOUTHEAST ASIA AND NORTH AMERICA,
TRACK 14.
     FLEX ROUTE : EMRON 39N160E 41N170E 43N180E 44N170W 44N160W
                  43N150W 41N140W 38N130W ALLBE
RCTP/VHHH ROUTE : MOLKA M750 MUKEP Y891 OVSUN Y893 IGMIS Y57 POROT
                  OTR11 AVBET OTR9 EMRON
      NAR ROUTE : ACFT LDG KSFO--ALLBE PIRAT OSI KSFO
                  ACFT LDG KLAX--ALLBE PIRAT BURGL IRNMN KLAX
            RMK : TRK 15 NOT AVAILABLE
                  ATM CENTER TEL:81-92-608-8870";
        let tracks = parse_pacots(text, Some("2026-11-04T07:00:00Z"), Some("2026-11-04T21:00:00Z"));
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!(t.ident, "14");
        assert_eq!(t.direction.as_deref(), Some("east"));
        assert_eq!(t.points.len(), 10);
        assert_eq!(t.points[9].name, "ALLBE");
        assert_eq!(t.routes.len(), 2);
        assert_eq!(t.routes[0].kind, "RCTP/VHHH ROUTE");
        assert!(t.routes[1].route.ends_with("IRNMN KLAX"));
        assert_eq!(t.valid_to.as_deref(), Some("2026-11-04T21:00:00Z"));
        assert!(t.remarks.as_deref().unwrap().starts_with("TRK 15 NOT AVAILABLE"));
    }
}
