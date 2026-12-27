//! AIXM 4.5 (EUROCONTROL): the data sets published by some states, such as
//! the export of the database of the SIA in France
//! (`AIXM4.5_all_FR_OM_<date>.xml`, see [`crate::data::sia_france`]).
//!
//! A data set is one XML document, a flat list of features with composite
//! keys (`AseUid`: `codeType`, `codeId`) and a `mid` attribute. The features
//! read:
//!
//! - `Ase`: an airspace (type, designator, local type, name, class, vertical
//!   limits `codeDistVerUpper` `STD`/`ALT`/`HEI`, `valDistVerUpper`,
//!   `uomDistVerUpper` `FL`/`FT`/`M`, the same for `Lower`, and a second
//!   lower or upper limit `Mnm`, `Max`, the hours and remarks);
//! - `Abd`: the lateral limits of an airspace, a `Circle` or a list of
//!   `Avx`: `GRC` (great circle) or `RHL` (rhumb line) to the next vertex,
//!   `CWA`/`CCA` (clockwise or counterclockwise arc around
//!   `geoLatArc`/`geoLongArc`) to the next vertex, `FNT` (following the
//!   border `GbrUid`) to the next vertex; after the last vertex, the first;
//! - `Gbr`: a border (national border, coast line), its points `Gbv`;
//! - `Adg`: an airspace made of others (`AseUidBase` and `AseUidComponent`:
//!   the parts of a TMA), or having the lateral limits of another one
//!   (`AseUidSameExtent`: another layer);
//! - `Ahp` (aerodromes), `Dpn` (designated points), `Vor`, `Dme`, `Tcn`,
//!   `Ndb` (navaids), `Rte`, `Rsg`, `Rsu` (ATS routes, their segments and
//!   the directions of flight).
//!
//! The data set is turned into an [`Edition`] (as the archives of
//! aiploader, whose `aiploader.formats.aixm45` this module ports): an
//! airspace made of others has them as its volumes, the layers sharing the
//! lateral limits of a volume are volumes of the same airspace, the
//! airspaces sharing their type and designator are one airspace (the parts
//! `8425-1`, `8425-2` of the AER `LFV8425MOD`), with the identifier of its
//! oldest part (the smallest `mid`). An airspace defined by one point only
//! (model flying, gliding, parachuting, balloons…) has a volume with this
//! `point` and no polygon.

use std::collections::{HashMap, HashSet};
use std::io::BufRead;

use geodesy::prelude::*;
use once_cell::sync::Lazy;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::data::aiploader::{Airport, Airspace, Edition, Limit, Manifest, Point, Route, Volume};
use crate::error::ThrustError;

/// The features read.
const FEATURES: [&str; 13] = [
    "Ase", "Abd", "Gbr", "Adg", "Ahp", "Dpn", "Vor", "Dme", "Tcn", "Ndb", "Rte", "Rsg", "Rsu",
];

/// The largest angle between two points of an arc or a circle, in degrees.
const STEP: f64 = 5.0;

/// An element of a feature: its name, its `mid` attribute, its text and its
/// children.
#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: String,
    pub mid: Option<String>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The first element at a path (`AbdUid/AseUid`).
    pub fn find(&self, path: &str) -> Option<&Element> {
        path.split('/').try_fold(self, |e, name| e.child(name))
    }

    /// The children of a name.
    pub fn findall<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// The text of the element at a path, trimmed.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.find(path).map(|e| e.text.trim())
    }

    /// The text at a path, its spaces normalised; `None` if empty.
    fn words(&self, path: &str) -> Option<String> {
        let words = self.find(path)?.text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!words.is_empty()).then_some(words)
    }

    /// The `mid` of the element at a path.
    fn mid(&self, path: &str) -> Option<&str> {
        self.find(path)?.mid.as_deref()
    }
}

fn element(start: &BytesStart) -> Result<Element, ThrustError> {
    let mut mid = None;
    for attribute in start.attributes().with_checks(false) {
        let attribute = attribute?;
        if attribute.key.0 == "mid" {
            mid = Some(attribute.normalized_value(XmlVersion::Implicit1_0)?.to_string());
        }
    }
    Ok(Element {
        name: start.name().0.to_string(),
        mid,
        ..Default::default()
    })
}

/// Reads an element (its start tag read) and all its content.
fn read_element<R: BufRead>(reader: &mut Reader<R>, start: &BytesStart) -> Result<Element, ThrustError> {
    let mut stack = vec![element(start)?];
    let mut buf = Vec::new();
    loop {
        let event = reader.read_event_into(&mut buf)?;
        let top = stack.last_mut().expect("not empty");
        match event {
            Event::Start(e) => stack.push(element(&e)?),
            Event::Empty(e) => top.children.push(element(&e)?),
            Event::Text(t) => top.text.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => top.text.push_str(t.as_ref()),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    top.text.push(c);
                } else {
                    top.text
                        .push_str(match r.xml_content(XmlVersion::Implicit1_0).as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => "",
                        });
                }
            }
            Event::End(_) => {
                let done = stack.pop().expect("not empty");
                match stack.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => return Ok(done),
                }
            }
            Event::Eof => return Err(ThrustError::ParseError(format!("unexpected end in {}", stack[0].name))),
            _ => {}
        }
        buf.clear();
    }
}

/// The features of an AIXM 4.5 data set, as read: by type (`Ase`, `Abd`…),
/// in the order of the document.
#[derive(Debug, Clone, Default)]
pub struct Aixm45 {
    /// The effective date of the snapshot (YYYY-MM-DD), if given
    pub effective: Option<String>,
    /// The origin of the snapshot (`Sia-France`), if given
    pub origin: Option<String>,
    pub features: HashMap<String, Vec<Element>>,
}

/// Reads a data set: the features of [`FEATURES`], in one pass.
pub fn read<R: BufRead>(source: R) -> Result<Aixm45, ThrustError> {
    let mut reader = Reader::from_reader(source);
    reader.config_mut().expand_empty_elements = false;
    let mut result = Aixm45::default();
    let mut buf = Vec::new();
    let mut depth = 0usize;
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => {
                if depth == 0 {
                    for attribute in e.attributes().with_checks(false).flatten() {
                        let value = attribute.normalized_value(XmlVersion::Implicit1_0)?.to_string();
                        match attribute.key.0 {
                            "effective" => result.effective = value.get(..10).map(str::to_string),
                            "origin" => result.origin = Some(value),
                            _ => {}
                        }
                    }
                    depth = 1;
                } else {
                    let name = e.name().0.to_string();
                    if FEATURES.contains(&name.as_str()) {
                        let e = e.into_owned();
                        let feature = read_element(&mut reader, &e)?;
                        result.features.entry(name).or_default().push(feature);
                    } else {
                        let end = e.to_end().into_owned();
                        reader.read_to_end_into(end.name(), &mut Vec::new())?;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(result)
}

/// A latitude (`440650.00N`) or a longitude (`0011814.00E`), or in decimal
/// degrees (`47.46654728N`), rounded to 7 decimals.
pub fn coordinate(value: &str) -> Result<f64, ThrustError> {
    let value = value.trim();
    let invalid = || ThrustError::ParseError(format!("coordinate: {value:?}"));
    let hemisphere = value
        .chars()
        .last()
        .filter(|c| "NSEW".contains(*c))
        .ok_or_else(invalid)?;
    let number = &value[..value.len() - 1];
    let integer = number.split('.').next().unwrap_or_default();
    if !integer.chars().all(|c| c.is_ascii_digit()) {
        return Err(invalid());
    }
    let result = if number.contains('.') && integer.len() <= 3 {
        number.parse::<f64>().map_err(|_| invalid())?
    } else {
        let d = match integer.len() {
            6 => 2,
            7 => 3,
            _ => return Err(invalid()),
        };
        let degrees: f64 = number[..d].parse().map_err(|_| invalid())?;
        let minutes: f64 = number[d..d + 2].parse().map_err(|_| invalid())?;
        let seconds: f64 = number[d + 2..].parse().map_err(|_| invalid())?;
        degrees + minutes / 60.0 + seconds / 3600.0
    };
    let result = if "SW".contains(hemisphere) { -result } else { result };
    Ok((result * 1e7).round() / 1e7)
}

/// The position (latitude, longitude) of an element, from two of its
/// children.
fn position(element: &Element, lat: &str, lon: &str) -> Result<(f64, f64), ThrustError> {
    let text = |path| {
        element
            .text(path)
            .ok_or_else(|| ThrustError::ParseError(format!("{}: no {path}", element.name)))
    };
    Ok((coordinate(text(lat)?)?, coordinate(text(lon)?)?))
}

fn number_text(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn unlimited() -> Limit {
    Limit {
        text: Some("UNL".to_string()),
        reference: Some("UNL".to_string()),
        ..Default::default()
    }
}

fn surface() -> Limit {
    Limit {
        text: Some("SFC".to_string()),
        value: Some(0.0),
        unit: Some("FT".to_string()),
        reference: Some("SFC".to_string()),
        ..Default::default()
    }
}

/// A vertical limit: `STD` (a flight level, FL 999 being unlimited), `ALT`
/// (above the mean sea level), `HEI` (above the surface, 0 being the
/// surface); `UNL`, and 99999 FT (or 30000 M), unlimited; `GND`, `SFC`, the
/// surface. `None` without value.
pub fn limit(code: Option<&str>, value: Option<&str>, unit: Option<&str>) -> Option<Limit> {
    let word = value?.trim().to_uppercase();
    if ["UNL", "UNLTD", "UNLIMITED"].contains(&word.as_str()) {
        return Some(unlimited());
    }
    if ["GND", "SFC"].contains(&word.as_str()) {
        return Some(surface());
    }
    let number: f64 = word.parse().ok()?;
    let unit = unit.unwrap_or_default().to_uppercase();
    if code == Some("STD") || unit == "FL" {
        if number >= 999.0 {
            return Some(unlimited());
        }
        let text = if number.fract() == 0.0 {
            format!("FL {:03}", number as i64)
        } else {
            format!("FL {number}")
        };
        return Some(Limit {
            text: Some(text),
            value: Some(number),
            unit: Some("FL".to_string()),
            reference: Some("STD".to_string()),
            ..Default::default()
        });
    }
    let ceiling = if unit == "M" { 30_000.0 } else { 99_999.0 };
    if number >= ceiling {
        return Some(unlimited());
    }
    let height = code == Some("HEI");
    if height && number == 0.0 {
        return Some(surface());
    }
    Some(Limit {
        text: Some(format!(
            "{}{} {}",
            number_text(number),
            unit.to_lowercase(),
            if height { "ASFC" } else { "AMSL" }
        )),
        value: Some(number),
        unit: Some(unit),
        reference: Some(if height { "SFC" } else { "MSL" }.to_string()),
        ..Default::default()
    })
}

fn element_limit(element: &Element, side: &str) -> Option<Limit> {
    limit(
        element.text(&format!("codeDistVer{side}")),
        element.text(&format!("valDistVer{side}")),
        element.text(&format!("uomDistVer{side}")),
    )
}

// geometry on the WGS84 ellipsoid (as pyproj in aiploader)

static WGS84: Lazy<Ellipsoid> = Lazy::new(|| Ellipsoid::named("WGS84").expect("WGS84"));

fn bearing(from: (f64, f64), to: (f64, f64)) -> f64 {
    let inverse = WGS84.geodesic_inv(&Coor2D::geo(from.0, from.1), &Coor2D::geo(to.0, to.1));
    let azimuth = inverse[0].to_degrees();
    if azimuth.is_finite() {
        return azimuth.rem_euclid(360.0);
    }
    // Vincenty does not converge (along the equator): on a sphere
    let (lat1, lat2) = (from.0.to_radians(), to.0.to_radians());
    let dlon = (to.1 - from.1).to_radians();
    let y = dlon.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

fn distance(from: (f64, f64), to: (f64, f64)) -> f64 {
    let d = WGS84.geodesic_inv(&Coor2D::geo(from.0, from.1), &Coor2D::geo(to.0, to.1))[2];
    if d.is_finite() {
        return d;
    }
    let (lat1, lat2) = (from.0.to_radians(), to.0.to_radians());
    let (dlat, dlon) = (lat2 - lat1, (to.1 - from.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6_371_008.8 * h.sqrt().min(1.0).asin()
}

/// The position at a distance (metres) and a bearing (degrees) from another.
fn destination(from: (f64, f64), bearing: f64, distance: f64) -> (f64, f64) {
    let to = WGS84.geodesic_fwd(&Coor2D::geo(from.0, from.1), bearing.to_radians(), distance);
    let (lat, lon) = (to[1].to_degrees(), to[0].to_degrees());
    if !(lat.is_finite() && lon.is_finite()) {
        return crate::data::core::aixm51::geometry::destination(from.0, from.1, bearing, distance);
    }
    (lat, (lon + 540.0).rem_euclid(360.0) - 180.0)
}

fn rounded((lat, lon): (f64, f64)) -> (f64, f64) {
    ((lat * 1e6).round() / 1e6, (lon * 1e6).round() / 1e6)
}

/// The points between start and end (both excluded) of an arc around
/// center: the distance to the centre goes from the one of start to the one
/// of end, so that the arc meets both points even when they are not exactly
/// at the published radius.
fn arc(start: (f64, f64), end: (f64, f64), center: (f64, f64), clockwise: bool) -> Vec<(f64, f64)> {
    let (a1, a2) = (bearing(center, start), bearing(center, end));
    let (d1, d2) = (distance(center, start), distance(center, end));
    let mut sweep = if clockwise {
        (a2 - a1).rem_euclid(360.0)
    } else {
        -(a1 - a2).rem_euclid(360.0)
    };
    if sweep == 0.0 {
        sweep = if clockwise { 360.0 } else { -360.0 }; // a whole circle
    }
    let n = (sweep.abs() / STEP).ceil().max(1.0) as usize;
    (1..n)
        .map(|i| {
            let f = i as f64 / n as f64;
            rounded(destination(center, a1 + sweep * f, d1 + (d2 - d1) * f))
        })
        .collect()
}

fn circle(center: (f64, f64), radius: f64) -> Vec<(f64, f64)> {
    let n = (360.0 / STEP).ceil() as usize;
    let mut points: Vec<_> = (0..n)
        .map(|i| rounded(destination(center, 360.0 * i as f64 / n as f64, radius)))
        .collect();
    points.push(points[0]);
    points
}

/// Metres in a unit of distance.
fn metres(value: f64, unit: Option<&str>) -> f64 {
    value
        * match unit.unwrap_or("NM").to_uppercase().as_str() {
            "KM" => 1000.0,
            "M" => 1.0,
            "FT" => 0.3048,
            _ => 1852.0,
        }
}

/// An approximate distance in degrees, to find the closest points.
fn degrees(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot((a.1 - b.1) * a.0.to_radians().cos())
}

/// The position of a point along a polyline: `k + t` on its segment `k`
/// (from point `k` to point `k + 1`) closest to the point.
fn locate(points: &[(f64, f64)], p: (f64, f64)) -> f64 {
    let scale = p.0.to_radians().cos();
    let xy = |q: (f64, f64)| (q.1 * scale, q.0);
    let (px, py) = xy(p);
    let mut best = (f64::INFINITY, 0.0);
    for k in 0..points.len() - 1 {
        let ((ax, ay), (bx, by)) = (xy(points[k]), xy(points[k + 1]));
        let (dx, dy) = (bx - ax, by - ay);
        let norm = dx * dx + dy * dy;
        let t = if norm > 0.0 {
            (((px - ax) * dx + (py - ay) * dy) / norm).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = (px - ax - t * dx).hypot(py - ay - t * dy);
        if d < best.0 {
            best = (d, k as f64 + t);
        }
    }
    best.1
}

/// The points of a border between two points (excluded), from start to end:
/// the points of the border between the places closest to start and to end
/// on the border (on its segments, so that no point of the border before
/// start or after end is taken); on a closed border (a coast around an
/// island), the shorter way round.
pub fn follow(points: &[(f64, f64)], start: (f64, f64), end: (f64, f64)) -> Vec<(f64, f64)> {
    if points.len() < 2 {
        return vec![];
    }
    let (s, e) = (locate(points, start), locate(points, end));
    let mut path: Vec<(f64, f64)> = if points[0] == points[points.len() - 1] {
        let n = (points.len() - 1) as f64;
        let between = |from: f64, to: f64, forward: bool| -> (f64, Vec<(f64, f64)>) {
            let length = if forward {
                (to - from).rem_euclid(n)
            } else {
                (from - to).rem_euclid(n)
            };
            let mut found: Vec<(f64, (f64, f64))> = (0..points.len() - 1)
                .filter_map(|i| {
                    let delta = if forward {
                        (i as f64 - from).rem_euclid(n)
                    } else {
                        (from - i as f64).rem_euclid(n)
                    };
                    (delta > 0.0 && delta < length).then_some((delta, points[i]))
                })
                .collect();
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            (length, found.into_iter().map(|(_, p)| p).collect())
        };
        let (forward, backward) = (between(s, e, true), between(s, e, false));
        if backward.0 < forward.0 {
            backward.1
        } else {
            forward.1
        }
    } else if s <= e {
        (0..points.len())
            .filter(|&i| s < i as f64 && (i as f64) < e)
            .map(|i| points[i])
            .collect()
    } else {
        (0..points.len())
            .rev()
            .filter(|&i| e < i as f64 && (i as f64) < s)
            .map(|i| points[i])
            .collect()
    };
    let tolerance = 1e-4; // about 10 m
    if path.first().is_some_and(|p| degrees(*p, start) < tolerance) {
        path.remove(0);
    }
    if path.last().is_some_and(|p| degrees(*p, end) < tolerance) {
        path.pop();
    }
    path
}

/// Whether a closed ring does not cross itself (no two segments which are
/// not next to each other intersect); a ring of less than 3 points is not.
pub fn simple(ring: &[[f64; 2]]) -> bool {
    let n = ring.len().saturating_sub(1);
    if n < 3 {
        return false;
    }
    let side = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let cross = |a, b, c, d| side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0;
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if cross(ring[i], ring[i + 1], ring[j], ring[j + 1]) {
                return false;
            }
        }
    }
    true
}

/// The lateral limits of an airspace, from its `Abd`.
#[derive(Debug, Clone, PartialEq)]
pub enum Lateral {
    /// The closed ring, as [longitude, latitude]; `approximate` when a
    /// border is unknown (followed as a straight line)
    Polygon { ring: Vec<[f64; 2]>, approximate: bool },
    /// One point only (no radius published), as [longitude, latitude]
    Point([f64; 2]),
}

impl Aixm45 {
    fn all(&self, feature: &str) -> &[Element] {
        self.features.get(feature).map(Vec::as_slice).unwrap_or_default()
    }

    /// The points of each border (`Gbr`), by `mid`.
    fn borders(&self) -> HashMap<&str, Vec<(f64, f64)>> {
        self.all("Gbr")
            .iter()
            .filter_map(|gbr| {
                let points = gbr
                    .findall("Gbv")
                    .filter_map(|v| position(v, "geoLat", "geoLong").ok())
                    .collect();
                Some((gbr.mid("GbrUid")?, points))
            })
            .collect()
    }

    /// The lateral limits of an `Abd`.
    pub fn lateral(abd: &Element, borders: &HashMap<&str, Vec<(f64, f64)>>) -> Result<Lateral, ThrustError> {
        let ring_of = |ring: Vec<(f64, f64)>| ring.into_iter().map(|(lat, lon)| [lon, lat]).collect();
        if let Some(c) = abd.child("Circle") {
            let center = position(c, "geoLatCen", "geoLongCen")?;
            let radius: f64 = c.text("valRadius").unwrap_or_default().parse().unwrap_or_default();
            let radius = metres(radius, c.text("uomRadius"));
            return Ok(Lateral::Polygon {
                ring: ring_of(circle(center, radius)),
                approximate: false,
            });
        }
        let vertices: Vec<&Element> = abd.findall("Avx").collect();
        let points = vertices
            .iter()
            .map(|v| position(v, "geoLat", "geoLong"))
            .collect::<Result<Vec<_>, _>>()?;
        let kind = |k: usize| vertices[k].text("codeType").unwrap_or_default();
        if points.len() == 1 && !["CWA", "CCA"].contains(&kind(0)) {
            let (lat, lon) = points[0];
            return Ok(Lateral::Point([lon, lat]));
        }
        let mut ring: Vec<(f64, f64)> = vec![];
        let mut approximate = false;
        for (k, v) in vertices.iter().enumerate() {
            ring.push(points[k]);
            let after = points[(k + 1) % points.len()];
            match kind(k) {
                code @ ("CWA" | "CCA") => {
                    if let Ok(center) = position(v, "geoLatArc", "geoLongArc") {
                        ring.extend(arc(points[k], after, center, code == "CWA"));
                    }
                }
                "FNT" => match v.mid("GbrUid").and_then(|mid| borders.get(mid)) {
                    Some(border) => ring.extend(follow(border, points[k], after)),
                    None => approximate = true,
                },
                _ => {}
            }
        }
        if ring.first() != ring.last() {
            ring.push(ring[0]);
        }
        Ok(Lateral::Polygon {
            ring: ring_of(ring),
            approximate,
        })
    }

    /// The airspaces, each with its volumes; `kind` gives the type of an
    /// airspace (`TMA`, `SIV`…) from its `codeType` and `txtLocalType`.
    pub fn airspaces(&self, kind: &dyn Fn(&str, Option<&str>) -> String) -> Vec<Airspace> {
        let ase: HashMap<&str, &Element> = self
            .all("Ase")
            .iter()
            .filter_map(|a| Some((a.mid("AseUid")?, a)))
            .collect();
        let order: Vec<&str> = self.all("Ase").iter().filter_map(|a| a.mid("AseUid")).collect();
        let abd: HashMap<&str, &Element> = self
            .all("Abd")
            .iter()
            .filter_map(|a| Some((a.mid("AbdUid/AseUid")?, a)))
            .collect();
        let borders = self.borders();
        // in the order of the document (the order of the layers)
        let mut same: Vec<(&str, &str)> = vec![];
        let mut unions: HashMap<&str, Vec<&str>> = HashMap::new();
        for adg in self.all("Adg") {
            let Some(mid) = adg.mid("AdgUid/AseUid") else {
                continue;
            };
            if let Some(reference) = adg.findall("AseUidSameExtent").find_map(|e| e.mid.as_deref()) {
                match same.iter_mut().find(|(d, _)| *d == mid) {
                    Some(entry) => entry.1 = reference,
                    None => same.push((mid, reference)),
                }
            }
            let members: Vec<&str> = adg
                .findall("AseUidBase")
                .chain(adg.findall("AseUidComponent"))
                .filter_map(|e| e.mid.as_deref())
                .collect();
            if adg.child("AseUidBase").is_some() || adg.child("AseUidComponent").is_some() {
                unions.insert(mid, members);
            }
        }
        let parts: HashSet<&str> = unions.values().flatten().copied().collect();
        let extent: HashMap<&str, &str> = same.iter().copied().collect();

        let volume = |mid: &str, parent: Option<&Element>| -> Option<Volume> {
            let geometry = abd.get(mid).or_else(|| abd.get(extent.get(mid)?))?;
            let a = ase.get(mid)?;
            let lateral = Self::lateral(geometry, &borders).ok()?;
            let name = a.words("txtName").unwrap_or_default();
            let (part, designator) = match parent {
                Some(parent) => {
                    let prefix = parent.words("txtName").unwrap_or_default();
                    let part = if prefix.is_empty() {
                        name.clone()
                    } else {
                        name.strip_prefix(prefix.as_str()).unwrap_or(&name).trim().to_string()
                    };
                    let part = if part.is_empty() { name.clone() } else { part };
                    (Some(part), a.text("AseUid/codeId").map(str::to_string))
                }
                None => (None, None),
            };
            // without lower limit: the surface; without upper: unlimited
            let mut lower = element_limit(a, "Lower").unwrap_or_else(surface);
            let mut upper = element_limit(a, "Upper").unwrap_or_else(unlimited);
            if let Some(minimum) = element_limit(a, "Mnm") {
                lower.alternatives = vec![minimum];
            }
            if let Some(maximum) = element_limit(a, "Max") {
                upper.alternatives = vec![maximum];
            }
            let hours = a.words("Att/txtRmkWorkHr").or_else(|| a.words("Att/codeWorkHr"));
            let (polygon, point, approximate) = match lateral {
                Lateral::Polygon { ring, approximate } => (ring, None, approximate),
                Lateral::Point(point) => (vec![], Some(point), false),
            };
            let self_intersecting = point.is_none() && !simple(&polygon);
            Some(Volume {
                part,
                designator,
                class: a.words("codeClass"),
                lower: Some(lower),
                upper: Some(upper),
                polygon,
                point,
                radius: None,
                radius_unit: None,
                hours,
                remarks: a.words("txtRmk"),
                approximate,
                self_intersecting,
            })
        };

        // an airspace having the lateral limits of another one is another
        // layer of it: a volume of the airspace owning the other one
        let owner: HashMap<&str, &str> = unions
            .iter()
            .flat_map(|(parent, members)| members.iter().map(move |m| (*m, *parent)))
            .collect();
        let mut layers: HashMap<&str, Vec<&str>> = HashMap::new();
        for &(derived, reference) in &same {
            if unions.contains_key(derived) || parts.contains(derived) || !ase.contains_key(derived) {
                continue;
            }
            let top = owner.get(reference).copied().unwrap_or(reference);
            if top != derived && ase.contains_key(top) {
                layers.entry(top).or_default().push(derived);
            }
        }
        let extra: HashSet<&str> = layers.values().flatten().copied().collect();

        let mut result = vec![];
        for mid in &order {
            if parts.contains(mid) || extra.contains(mid) {
                continue; // a volume of another airspace
            }
            let a = ase[mid];
            let mut volumes: Vec<Option<Volume>> = match unions.get(mid) {
                Some(members) if !members.is_empty() => members
                    .iter()
                    .filter(|m| ase.contains_key(*m))
                    .map(|m| volume(m, Some(a)))
                    .collect(),
                _ => vec![volume(mid, None)],
            };
            volumes.extend(layers.get(mid).into_iter().flatten().map(|m| volume(m, Some(a))));
            let volumes: Vec<Volume> = volumes.into_iter().flatten().collect();
            if volumes.is_empty() {
                continue;
            }
            let code = a.text("AseUid/codeType").unwrap_or_default();
            result.push(Airspace {
                id: mid.to_string(),
                type_: kind(code, a.words("txtLocalType").as_deref()),
                name: a.words("txtName").unwrap_or_default(),
                designator: a.text("AseUid/codeId").map(str::to_string),
                group: None,
                volumes,
            });
        }
        let mut result = components(result);
        result.sort_by(|a, b| a.id.cmp(&b.id));
        result
    }

    /// The edition of the data set: aerodromes, points, navaids, ATS routes
    /// and airspaces (`kind`: see [`Self::airspaces`]).
    pub fn edition(&self, country: &str, kind: &dyn Fn(&str, Option<&str>) -> String) -> Edition {
        let effective = self.effective.clone().unwrap_or_default();
        let airac = chrono::NaiveDate::parse_from_str(&effective, "%Y-%m-%d")
            .ok()
            .map(crate::data::airac::airac_code_from_date);
        let mut edition = Edition {
            manifest: Manifest {
                format: 1,
                country: country.to_string(),
                effective,
                airac,
                tables: HashMap::new(),
            },
            points: vec![],
            airports: vec![],
            routes: vec![],
            procedures: vec![],
            airspaces: self.airspaces(kind),
        };
        self.fill(&mut edition);
        let tables = &mut edition.manifest.tables;
        tables.insert("points".to_string(), edition.points.len());
        tables.insert("airports".to_string(), edition.airports.len());
        tables.insert("routes".to_string(), edition.routes.len());
        tables.insert("airspaces".to_string(), edition.airspaces.len());
        edition
    }

    /// The aerodromes, the designated points and navaids, and the ATS routes,
    /// added to an edition:
    ///
    /// - aerodromes (`Ahp`): `icao` (the ICAO code, else the identifier of
    ///   the AIP, e.g. LF0153 for a heliport), `iata`, `name`, `kind` (from
    ///   `codeType`: `AD`, `HP`, `LS`); the fictive ones left aside, codes
    ///   of the AFS at a dummy position (LFFF, the ACC of Paris);
    /// - designated points (`Dpn`) as `waypoint`, the aerodromes among them
    ///   (`ADHP`) only when a route ends there, as `airport`;
    /// - navaids: a VOR with the DME or TACAN referring to it is one point,
    ///   `VOR/DME` or `VORTAC`; the others `VOR`, `DME`, `TACAN`, `NDB`;
    /// - ATS routes (`Rte`, `Rsg`): the segments of each route put end to
    ///   end, by navigation specification (`RNAV5`).
    pub fn fill(&self, edition: &mut Edition) {
        for a in self.all("Ahp") {
            let Ok((latitude, longitude)) = position(a, "geoLat", "geoLong") else {
                continue;
            };
            // "Fictive airport only used for AFS", at 44°59'23"N 8°32'23"W
            if a.text("txtDescrRefPt")
                .is_some_and(|d| d.to_lowercase().contains("fictive"))
            {
                continue;
            }
            let icao = a
                .words("codeIcao")
                .or_else(|| a.words("AhpUid/codeId"))
                .unwrap_or_default();
            edition.airports.push(Airport {
                icao,
                iata: a.words("codeIata"),
                name: a.words("txtName"),
                latitude,
                longitude,
                kind: a
                    .text("codeType")
                    .and_then(crate::data::core::aixm51::dataset::airport_kind),
                r#type: None,
            });
        }
        let mut points = Points::default();
        let mut keys: HashMap<(&str, String), Key> = HashMap::new();
        let located = |e: &Element, uid: &str| -> Option<(String, String, (f64, f64))> {
            let found = e.find(uid)?;
            Some((
                found.mid.clone()?,
                found.text("codeId")?.to_string(),
                position(found, "geoLat", "geoLong").ok()?,
            ))
        };
        for p in self.all("Dpn") {
            if p.text("codeType") == Some("ADHP") {
                continue;
            }
            if let Some((mid, ident, at)) = located(p, "DpnUid") {
                let radio = Radio {
                    name: p.words("txtName"),
                    r#type: p.words("codeType"),
                    ..Default::default()
                };
                let key = points.add(&ident, "waypoint", at, radio);
                keys.insert(("Dpn", mid.clone()), key);
            }
        }
        let vor_of = |d: &Element| d.mid("VorUid").map(str::to_string);
        let with_dme: HashSet<String> = self.all("Dme").iter().filter_map(vor_of).collect();
        let with_tacan: HashSet<String> = self.all("Tcn").iter().filter_map(vor_of).collect();
        let mut measuring: HashMap<String, &Element> = HashMap::new();
        for d in self.all("Dme").iter().chain(self.all("Tcn")) {
            if let Some(vor) = vor_of(d) {
                measuring.entry(vor).or_insert(d);
            }
        }
        for v in self.all("Vor") {
            let Some((mid, ident, at)) = located(v, "VorUid") else {
                continue;
            };
            let kind = if with_tacan.contains(&mid) {
                "VORTAC"
            } else if with_dme.contains(&mid) {
                "VOR/DME"
            } else {
                "VOR"
            };
            let name = v
                .words("txtName")
                .or_else(|| measuring.get(&mid).and_then(|d| d.words("txtName")));
            let mut radio = Radio::of(v, name);
            if let Some(d) = measuring.get(&mid) {
                // the channel of the DME or TACAN of the VOR
                radio.channel = d.words("codeChannel");
                radio.frequency = radio.frequency.or_else(|| Radio::of(d, None).frequency);
                radio.hours = radio.hours.or_else(|| Radio::of(d, None).hours);
            }
            let key = points.add(&ident, kind, at, radio);
            keys.insert(("Vor", mid.clone()), key);
        }
        for (feature, uid, kind) in [("Dme", "DmeUid", "DME"), ("Tcn", "TcnUid", "TACAN")] {
            for d in self.all(feature) {
                let Some((mid, ident, at)) = located(d, uid) else {
                    continue;
                };
                let paired = vor_of(d).and_then(|vor| keys.get(&("Vor", vor.clone())).cloned());
                let key = paired.unwrap_or_else(|| points.add(&ident, kind, at, Radio::of(d, d.words("txtName"))));
                keys.insert((feature, mid.clone()), key);
            }
        }
        for n in self.all("Ndb") {
            if let Some((mid, ident, at)) = located(n, "NdbUid") {
                let key = points.add(&ident, "NDB", at, Radio::of(n, n.words("txtName")));
                keys.insert(("Ndb", mid.clone()), key);
            }
        }
        let dpn: HashMap<&str, &Element> = self
            .all("Dpn")
            .iter()
            .filter_map(|p| Some((p.mid("DpnUid")?, p)))
            .collect();
        let mut end = |reference: Option<(&'static str, &str)>| -> Option<Key> {
            let (feature, mid) = reference?;
            if let Some(key) = keys.get(&(feature, mid.to_string())) {
                return Some(key.clone());
            }
            // an aerodrome, as the end of a route
            let p = dpn.get(mid).filter(|_| feature == "Dpn")?;
            let (_, ident, at) = located(p, "DpnUid")?;
            let ident = p.words("AhpUid/codeId").unwrap_or(ident);
            let key = points.add(&ident, "airport", at, Radio::default());
            keys.insert(("Dpn", mid.to_string()), key.clone());
            Some(key)
        };
        let routes: HashMap<&str, &Element> = self
            .all("Rte")
            .iter()
            .filter_map(|r| Some((r.mid("RteUid")?, r)))
            .collect();
        // the segments of each route and navigation specification
        let mut parts: Vec<RouteSegments> = vec![];
        for segment in self.all("Rsg") {
            let Some(uid) = segment.child("RsgUid") else {
                continue;
            };
            let side = |side: &str| -> Option<(&'static str, &str)> {
                ["Dpn", "Vor", "Dme", "Ndb", "Tcn"]
                    .into_iter()
                    .find_map(|kind| Some((kind, uid.find(&format!("{kind}Uid{side}"))?.mid.as_deref()?)))
            };
            let (a, b) = (end(side("Sta")), end(side("End")));
            let route = uid.mid("RteUid").filter(|r| routes.contains_key(r));
            let (Some(a), Some(b), Some(route)) = (a, b, route) else {
                continue;
            };
            let navigation = match (segment.text("codeType"), segment.words("codeRnp")) {
                (Some("RNAV"), Some(rnp)) => format!("RNAV{rnp}"),
                _ => String::new(),
            };
            let key = (route, navigation);
            match parts.iter_mut().find(|(k, _)| *k == key) {
                Some((_, segments)) => segments.push((a, b)),
                None => parts.push((key, vec![(a, b)])),
            }
        }
        let mut found: Vec<(String, Key, Option<String>, Vec<Key>)> = vec![];
        for ((mid, navigation), segments) in parts {
            let designator = routes[mid].words("RteUid/txtDesig").unwrap_or_default();
            for chain in chains(&segments) {
                let navigation = (!navigation.is_empty()).then(|| navigation.clone());
                found.push((designator.clone(), chain[0].clone(), navigation, chain));
            }
        }
        found.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let ids = points.identifiers();
        edition.points.extend(points.list.iter().map(|(key, radio)| Point {
            id: ids[key].clone(),
            ident: key.0.clone(),
            kind: key.1.clone(),
            latitude: key.2 as f64 / 1e7,
            longitude: key.3 as f64 / 1e7,
            name: radio.name.clone(),
            r#type: radio.r#type.clone(),
            frequency: radio.frequency.clone(),
            channel: radio.channel.clone(),
            hours: radio.hours.clone(),
            declination: None,
            usage: None,
            description: None,
        }));
        edition
            .routes
            .extend(found.into_iter().map(|(designator, _, navigation, chain)| Route {
                designator,
                navigation,
                points: chain.iter().map(|k| ids[k].clone()).collect(),
            }));
    }
}

/// A point: its identifier, kind and position (degrees × 10⁷, the position
/// as published).
type Key = (String, String, i64, i64);

/// The segments of a route (its `mid`) and navigation specification.
type RouteSegments<'a> = ((&'a str, String), Vec<(Key, Key)>);

/// The points of an edition, added once each.
#[derive(Debug, Default)]
struct Points {
    list: Vec<(Key, Radio)>,
    index: HashMap<(String, String, i64, i64), usize>,
}

/// What a point carries besides its key: its name, the type of a
/// waypoint, the radio fields of a navaid.
#[derive(Debug, Default, Clone)]
struct Radio {
    name: Option<String>,
    r#type: Option<String>,
    frequency: Option<String>,
    channel: Option<String>,
    hours: Option<String>,
}

impl Radio {
    /// The radio fields of a navaid (`Vor`, `Dme`, `Tcn`, `Ndb`): its
    /// frequency (`valFreq`, else the paired `valGhostFreq` of a DME, with
    /// their unit), channel (`codeChannel`) and hours (`codeWorkHr`).
    fn of(e: &Element, name: Option<String>) -> Radio {
        let frequency = |value: &str, unit: &str| {
            let value = e.text(value)?.trim();
            let unit = match e.text(unit).map(str::to_uppercase).as_deref() {
                Some("KHZ") => " kHz",
                Some("MHZ") => " MHz",
                _ => "",
            };
            Some(format!("{value}{unit}"))
        };
        Radio {
            name,
            r#type: None,
            frequency: frequency("valFreq", "uomFreq").or_else(|| frequency("valGhostFreq", "uomGhostFreq")),
            channel: e.words("codeChannel"),
            hours: ["Vtt", "Dtt", "Ttt", "Ntt"]
                .iter()
                .find_map(|t| e.words(&format!("{t}/codeWorkHr"))),
        }
    }
}

impl Points {
    /// Adds a point (once, by identifier, kind and position to 5 decimals),
    /// and returns its key.
    fn add(&mut self, ident: &str, kind: &str, (lat, lon): (f64, f64), radio: Radio) -> Key {
        let close = (
            ident.to_string(),
            kind.to_string(),
            (lat * 1e5).round() as i64,
            (lon * 1e5).round() as i64,
        );
        if let Some(&i) = self.index.get(&close) {
            return self.list[i].0.clone();
        }
        let key = (
            ident.to_string(),
            kind.to_string(),
            (lat * 1e7).round() as i64,
            (lon * 1e7).round() as i64,
        );
        self.index.insert(close, self.list.len());
        self.list.push((key.clone(), radio));
        key
    }

    /// The id of each point: its identifier when unique, else
    /// `ident@kind` (and `#n` when several points of this kind share it).
    fn identifiers(&self) -> HashMap<Key, String> {
        let mut by_ident: HashMap<&str, Vec<&Key>> = HashMap::new();
        for (key, _) in &self.list {
            by_ident.entry(&key.0).or_default().push(key);
        }
        let mut ids = HashMap::new();
        for (ident, keys) in by_ident {
            if keys.len() == 1 {
                ids.insert(keys[0].clone(), ident.to_string());
                continue;
            }
            let mut by_kind: HashMap<&str, Vec<&Key>> = HashMap::new();
            for key in keys {
                by_kind.entry(&key.1).or_default().push(key);
            }
            for (kind, mut same) in by_kind {
                same.sort();
                let n = same.len();
                for (i, key) in same.into_iter().enumerate() {
                    let suffix = if n > 1 { format!("#{}", i + 1) } else { String::new() };
                    ids.insert(key.clone(), format!("{ident}@{kind}{suffix}"));
                }
            }
        }
        ids
    }
}

/// The segments of a route put end to end: the points of each continuous
/// part (from the ends first, then the loops).
fn chains(segments: &[(Key, Key)]) -> Vec<Vec<Key>> {
    let mut neighbours: HashMap<&Key, Vec<&Key>> = HashMap::new();
    for (a, b) in segments {
        neighbours.entry(a).or_default().push(b);
        neighbours.entry(b).or_default().push(a);
    }
    let mut starts: Vec<&Key> = neighbours.keys().copied().collect();
    starts.sort_by(|a, b| (neighbours[a].len() != 1, *a).cmp(&(neighbours[b].len() != 1, *b)));
    let pair = |a: &Key, b: &Key| {
        if a <= b {
            (a.clone(), b.clone())
        } else {
            (b.clone(), a.clone())
        }
    };
    let mut seen: HashSet<(Key, Key)> = HashSet::new();
    let mut result = vec![];
    for start in starts {
        if neighbours[start].iter().all(|n| seen.contains(&pair(start, n))) {
            continue;
        }
        let mut chain = vec![start.clone()];
        let mut current = start;
        while let Some(&next) = neighbours[current].iter().find(|n| !seen.contains(&pair(current, n))) {
            seen.insert(pair(current, next));
            chain.push(next.clone());
            current = next;
        }
        if chain.len() > 1 {
            result.push(chain);
        }
    }
    result
}

fn oldest(id: &str) -> (u64, &str) {
    match id.parse() {
        Ok(n) if id.chars().all(|c| c.is_ascii_digit()) => (n, ""),
        _ => (0, id),
    }
}

/// The airspaces sharing their type and designator, as one airspace each:
/// the parts of one airspace published apart (the AER `LFV8425MOD` named
/// `8425-1`, `8425-2`, `8425-3`). The airspace has the id of its oldest part
/// (the smallest `mid`), the name shared by its parts (`8425`), and a volume
/// per part, its `part` the name of the part. The airspaces of different
/// types sharing a designator (the CTR and the TMA `LFRH`) stay apart.
pub fn components(airspaces: Vec<Airspace>) -> Vec<Airspace> {
    let key = |a: &Airspace| {
        a.designator
            .clone()
            .filter(|d| !d.is_empty())
            .map(|d| (a.type_.clone(), d))
    };
    let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, airspace) in airspaces.iter().enumerate() {
        if let Some(k) = key(airspace) {
            groups.entry(k).or_default().push(i);
        }
    }
    let mut done: HashSet<usize> = HashSet::new();
    let mut found = vec![];
    for (i, airspace) in airspaces.iter().enumerate() {
        if done.contains(&i) {
            continue;
        }
        let members = key(airspace).and_then(|k| groups.get(&k)).filter(|m| m.len() > 1);
        let Some(members) = members else {
            found.push(airspace.clone());
            continue;
        };
        done.extend(members.iter().copied());
        let mut members: Vec<&Airspace> = members.iter().map(|&m| &airspaces[m]).collect();
        members.sort_by(|a, b| a.name.cmp(&b.name));
        let mut common = members[0].name.clone();
        for m in &members[1..] {
            while !m.name.starts_with(common.as_str()) {
                common.pop();
            }
        }
        let common = common.trim_end_matches([' ', '-', '_', '/', '.']).to_string();
        let common = if common.is_empty() {
            members[0].name.clone()
        } else {
            common
        };
        let mut volumes = vec![];
        for m in &members {
            for volume in &m.volumes {
                let part = match &volume.part {
                    Some(part) => format!("{} {part}", m.name),
                    None => m.name.clone(),
                };
                volumes.push(Volume {
                    part: Some(part),
                    ..volume.clone()
                });
            }
        }
        let id = members
            .iter()
            .map(|m| m.id.as_str())
            .min_by_key(|id| oldest(id))
            .expect("not empty")
            .to_string();
        found.push(Airspace {
            id,
            name: common,
            volumes,
            ..members[0].clone()
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates() {
        assert_eq!(coordinate("440650.00N").unwrap(), 44.1138889);
        assert_eq!(coordinate("0011814.00E").unwrap(), 1.3038889);
        assert_eq!(coordinate("0011814.00W").unwrap(), -1.3038889);
        assert_eq!(coordinate("47.46654728N").unwrap(), 47.4665473);
        assert!(coordinate("12N").is_err());
    }

    #[test]
    fn limits() {
        let text = |l: Option<Limit>| l.and_then(|l| l.text);
        assert_eq!(
            text(limit(Some("STD"), Some("65"), Some("FL"))).as_deref(),
            Some("FL 065")
        );
        assert_eq!(
            text(limit(Some("STD"), Some("999"), Some("FL"))).as_deref(),
            Some("UNL")
        );
        assert_eq!(
            text(limit(Some("ALT"), Some("99999"), Some("FT"))).as_deref(),
            Some("UNL")
        );
        assert_eq!(text(limit(Some("HEI"), Some("0"), Some("FT"))).as_deref(), Some("SFC"));
        assert_eq!(
            text(limit(Some("HEI"), Some("1500"), Some("FT"))).as_deref(),
            Some("1500ft ASFC")
        );
        assert_eq!(
            text(limit(Some("ALT"), Some("3000"), Some("FT"))).as_deref(),
            Some("3000ft AMSL")
        );
        assert_eq!(text(limit(None, Some("GND"), None)).as_deref(), Some("SFC"));
        assert!(limit(Some("ALT"), None, Some("FT")).is_none());
    }

    #[test]
    fn rings() {
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
        assert!(simple(&square));
        let bowtie = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
        assert!(!simple(&bowtie));
        // the shorter way round a closed border
        let island = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)];
        assert_eq!(follow(&island, (0.0, 0.0), (1.0, 0.0)), vec![]);
        assert_eq!(follow(&island, (0.0, 1.0), (1.0, 0.0)), vec![(1.0, 1.0)]);
        // an arc of 90° clockwise, from the north to the east
        let points = arc((1.0, 0.0), (0.0, 1.0), (0.0, 0.0), true);
        assert_eq!(points.len(), 17);
        assert!(points.iter().all(|(lat, lon)| *lat > 0.0 && *lon > 0.0));
        let points = arc((44.5, 1.0), (44.0, 1.7), (44.0, 1.0), true);
        assert_eq!(points.len(), 17);
        assert!(points.iter().all(|(lat, lon)| *lat > 44.0 && *lon > 1.0));
    }

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<AIXM-Snapshot origin="Sia-France" version="4.5" effective="2026-11-26T00:00:00.000+01:00">
  <Ase><AseUid mid="10"><codeType>TMA</codeType><codeId>LFBO</codeId></AseUid><txtName>TOULOUSE</txtName></Ase>
  <Ase><AseUid mid="11"><codeType>TMA</codeType><codeId>LFBO1</codeId></AseUid><txtName>TOULOUSE 1</txtName>
    <codeClass>D</codeClass>
    <codeDistVerUpper>STD</codeDistVerUpper><valDistVerUpper>65</valDistVerUpper><uomDistVerUpper>FL</uomDistVerUpper>
    <codeDistVerLower>HEI</codeDistVerLower><valDistVerLower>1500</valDistVerLower><uomDistVerLower>FT</uomDistVerLower>
    <codeDistVerMax>ALT</codeDistVerMax><valDistVerMax>3000</valDistVerMax><uomDistVerMax>FT</uomDistVerMax></Ase>
  <Ase><AseUid mid="12"><codeType>TMA</codeType><codeId>LFBO2</codeId></AseUid><txtName>TOULOUSE 2</txtName>
    <codeDistVerLower>STD</codeDistVerLower><valDistVerLower>65</valDistVerLower><uomDistVerLower>FL</uomDistVerLower></Ase>
  <Ase><AseUid mid="21"><codeType>D-OTHER</codeType><codeId>LF8425</codeId></AseUid><txtLocalType>AER</txtLocalType><txtName>8425-2</txtName></Ase>
  <Ase><AseUid mid="20"><codeType>D-OTHER</codeType><codeId>LF8425</codeId></AseUid><txtLocalType>AER</txtLocalType><txtName>8425-1</txtName></Ase>
  <Ase><AseUid mid="30"><codeType>D-OTHER</codeType><codeId>LF9013</codeId></AseUid><txtLocalType>AER</txtLocalType><txtName>9013</txtName>
    <Att><codeWorkHr>HJ</codeWorkHr><txtRmkWorkHr>SR-SS</txtRmkWorkHr></Att><txtRmk>Model &amp; flying</txtRmk></Ase>
  <Adg><AdgUid><AseUid mid="10"/></AdgUid><AseUidBase mid="11"/><AseUidComponent mid="12"/></Adg>
  <Abd><AbdUid><AseUid mid="11"/></AbdUid>
    <Avx><codeType>GRC</codeType><geoLat>440000.00N</geoLat><geoLong>0010000.00E</geoLong></Avx>
    <Avx><codeType>CWA</codeType><geoLat>440000.00N</geoLat><geoLong>0020000.00E</geoLong>
      <geoLatArc>433000.00N</geoLatArc><geoLongArc>0013000.00E</geoLongArc><valRadiusArc>30</valRadiusArc><uomRadiusArc>NM</uomRadiusArc></Avx>
    <Avx><codeType>FNT</codeType><geoLat>430000.00N</geoLat><geoLong>0020000.00E</geoLong><GbrUid mid="99"/></Avx>
  </Abd>
  <Abd><AbdUid><AseUid mid="12"/></AbdUid><Circle><geoLatCen>433000.00N</geoLatCen><geoLongCen>0013000.00E</geoLongCen><valRadius>10</valRadius><uomRadius>NM</uomRadius></Circle></Abd>
  <Abd><AbdUid><AseUid mid="20"/></AbdUid><Circle><geoLatCen>450000.00N</geoLatCen><geoLongCen>0010000.00E</geoLongCen><valRadius>1</valRadius><uomRadius>KM</uomRadius></Circle></Abd>
  <Abd><AbdUid><AseUid mid="21"/></AbdUid><Circle><geoLatCen>451000.00N</geoLatCen><geoLongCen>0010000.00E</geoLongCen><valRadius>1</valRadius><uomRadius>KM</uomRadius></Circle></Abd>
  <Abd><AbdUid><AseUid mid="30"/></AbdUid><Avx><codeType>GRC</codeType><geoLat>470440.00N</geoLat><geoLong>0020137.00E</geoLong></Avx></Abd>
  <Gbr><GbrUid mid="99"><txtName>FRANCE</txtName></GbrUid>
    <Gbv><geoLat>430000.00N</geoLat><geoLong>0020000.00E</geoLong></Gbv>
    <Gbv><geoLat>425000.00N</geoLat><geoLong>0013000.00E</geoLong></Gbv>
    <Gbv><geoLat>430000.00N</geoLat><geoLong>0010000.00E</geoLong></Gbv></Gbr>
  <Obs><ObsUid mid="1"><geoLat>440000.00N</geoLat></ObsUid></Obs>
  <Ahp><AhpUid mid="40"><codeId>LFBO</codeId></AhpUid><codeIata>TLS</codeIata><txtName>TOULOUSE BLAGNAC</txtName><codeType>AD</codeType><geoLat>433806.00N</geoLat><geoLong>0012203.00E</geoLong></Ahp>
  <Ahp><AhpUid mid="41"><codeId>LFPJ</codeId></AhpUid><txtName>TAVERNY</txtName><codeIcao>LFPJ</codeIcao><codeType>LS</codeType><txtDescrRefPt>Fictive airport only used for AFS</txtDescrRefPt><geoLat>445923.0001N</geoLat><geoLong>0083223.0060W</geoLong></Ahp>
  <Ahp><AhpUid mid="42"><codeId>LF0153</codeId></AhpUid><txtName>ABBEVILLE CENTRE HOSPITALIER</txtName><codeType>HP</codeType><geoLat>500605.54N</geoLat><geoLong>0014952.73E</geoLong></Ahp>
  <Dpn><DpnUid mid="50"><codeId>NARAK</codeId><geoLat>441743.00N</geoLat><geoLong>0014456.00E</geoLong></DpnUid><codeType>ICAO</codeType></Dpn>
  <Dpn><DpnUid mid="51"><codeId>LFBO</codeId><geoLat>433806.00N</geoLat><geoLong>0012203.00E</geoLong></DpnUid><codeType>ADHP</codeType><AhpUid><codeId>LFBO</codeId></AhpUid></Dpn>
  <Vor><VorUid mid="60"><codeId>TOU</codeId><geoLat>433050.00N</geoLat><geoLong>0011820.00E</geoLong></VorUid><txtName>TOULOUSE</txtName></Vor>
  <Dme><DmeUid mid="61"><codeId>TOU</codeId><geoLat>433050.00N</geoLat><geoLong>0011820.00E</geoLong></DmeUid><VorUid mid="60"/></Dme>
  <Rte><RteUid mid="70"><txtDesig>UN871</txtDesig></RteUid></Rte>
  <Rsg><RsgUid mid="71"><RteUid mid="70"/><DpnUidSta mid="50"/><VorUidEnd mid="60"/></RsgUid><codeType>RNAV</codeType><codeRnp>5</codeRnp></Rsg>
  <Rsg><RsgUid mid="72"><RteUid mid="70"/><VorUidSta mid="60"/><DpnUidEnd mid="51"/></RsgUid><codeType>RNAV</codeType><codeRnp>5</codeRnp></Rsg>
</AIXM-Snapshot>"#;

    #[test]
    fn edition() {
        let data = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(data.effective.as_deref(), Some("2026-11-26"));
        let kind = |code: &str, local: Option<&str>| match code {
            "D-OTHER" => local.unwrap_or(code).to_string(),
            _ => code.to_string(),
        };
        let edition = data.edition("france", &kind);
        assert_eq!(edition.manifest.airac.as_deref(), Some("2612"));
        let ids: Vec<_> = edition.airspaces.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["10", "20", "30"]);

        let tma = &edition.airspaces[0];
        assert_eq!((tma.type_.as_str(), tma.volumes.len()), ("TMA", 2));
        let part = &tma.volumes[0];
        assert_eq!(part.part.as_deref(), Some("1"));
        assert_eq!(part.designator.as_deref(), Some("LFBO1"));
        assert_eq!(part.lower_flight_level(), Some(15.0));
        assert_eq!(part.upper_flight_level(), Some(65.0)); // the higher of FL 065 and 3000ft
        assert!(simple(&part.polygon) && !part.self_intersecting);
        // the arc, and the border followed (one point between its ends)
        assert!(part.polygon.contains(&[1.5, 42.8333333]));
        assert!(part.polygon.len() > 10);
        assert_eq!(tma.volumes[1].upper_flight_level(), None); // UNL

        // two parts sharing type and designator: one airspace, the oldest id
        let aer = &edition.airspaces[1];
        assert_eq!((aer.name.as_str(), aer.volumes.len()), ("8425", 2));
        assert_eq!(aer.volumes[0].part.as_deref(), Some("8425-1"));

        // one point only
        let model = &edition.airspaces[2];
        let volume = &model.volumes[0];
        assert_eq!(volume.point, Some([2.0269444, 47.0777778]));
        assert!(volume.polygon.is_empty());
        assert_eq!(volume.remarks.as_deref(), Some("Model & flying"));
        assert_eq!(volume.hours.as_deref(), Some("SR-SS"));
        assert_eq!(volume.lower_flight_level(), Some(0.0));

        // Taverny, fictive, left aside; the heliport of Abbeville kept
        assert_eq!(edition.airports.len(), 2);
        assert_eq!(edition.airports[0].iata.as_deref(), Some("TLS"));
        assert_eq!(edition.airports[0].kind.as_deref(), Some("airport"));
        assert_eq!(edition.airports[1].kind.as_deref(), Some("heliport"));
        let points: Vec<_> = edition
            .points
            .iter()
            .map(|p| (p.id.as_str(), p.kind.as_str()))
            .collect();
        assert_eq!(points, [("NARAK", "waypoint"), ("TOU", "VOR/DME"), ("LFBO", "airport")]);
        assert_eq!(edition.routes.len(), 1);
        assert_eq!(edition.routes[0].points, ["LFBO", "TOU", "NARAK"]);
        assert_eq!(edition.routes[0].navigation.as_deref(), Some("RNAV5"));
    }
}
