//! Geometry of AIXM surfaces: rings made of positions, references to points
//! and arcs of circles.
//!
//! The boundary of an airspace volume is a sequence of curve segments:
//!
//! - positions, one by one (`gml:pos`) or as a list (`gml:posList`, in a
//!   `gml:GeodesicString` or a `gml:LineStringSegment`);
//! - references to points (`gml:pointProperty`), to resolve with the
//!   designated points, navaids or airports of the data set;
//! - arcs (`gml:ArcByCenterPoint`) and circles (`gml:CircleByCenterPoint`),
//!   around a position or a referenced point, with a radius; the angles of
//!   an arc are bearings (clockwise from true north), from the start angle
//!   to the end angle.
//!
//! Coordinates are (latitude, longitude) in decimal degrees (EPSG:4326).

use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use crate::error::ThrustError;

use super::{find_node, read_text, Node};

/// Mean radius of the Earth, in metres.
const EARTH_RADIUS: f64 = 6_371_008.8;

/// Step between the points of an arc, in degrees.
const ARC_STEP: f64 = 5.0;

/// The center of an arc or a circle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Center {
    Position(f64, f64),
    Reference(String),
}

/// A part of the boundary of a surface.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum RingPart {
    /// A position (latitude, longitude)
    Position(f64, f64),
    /// A reference to a point (uuid of a designated point, navaid or airport)
    Reference(String),
    /// An arc around a center, radius in metres, bearings in degrees
    Arc {
        center: Center,
        radius: f64,
        start: f64,
        end: f64,
    },
    /// A circle around a center, radius in metres
    Circle { center: Center, radius: f64 },
}

/// The position at a distance (metres) and a bearing (degrees) from another
/// one, on a sphere.
pub fn destination(latitude: f64, longitude: f64, bearing: f64, distance: f64) -> (f64, f64) {
    let (lat, lon, brg) = (latitude.to_radians(), longitude.to_radians(), bearing.to_radians());
    let delta = distance / EARTH_RADIUS;
    let lat2 = (lat.sin() * delta.cos() + lat.cos() * delta.sin() * brg.cos()).asin();
    let lon2 = lon + (brg.sin() * delta.sin() * lat.cos()).atan2(delta.cos() - lat.sin() * lat2.sin());
    let lon2 = (lon2.to_degrees() + 540.0) % 360.0 - 180.0;
    (lat2.to_degrees(), lon2)
}

/// The points of an arc, from the start bearing to the end bearing
/// (clockwise when the end is greater than the start), both included.
pub fn arc_points(center: (f64, f64), radius: f64, start: f64, end: f64) -> Vec<(f64, f64)> {
    let steps = ((end - start).abs() / ARC_STEP).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|i| {
            let bearing = start + (end - start) * i as f64 / steps as f64;
            destination(center.0, center.1, bearing, radius)
        })
        .collect()
}

/// The positions of a boundary, with the references resolved by `lookup`
/// (unresolved references, and arcs around unresolved centers, are skipped).
pub fn resolve(parts: &[RingPart], lookup: &dyn Fn(&str) -> Option<(f64, f64)>) -> Vec<(f64, f64)> {
    let center = |c: &Center| match c {
        Center::Position(lat, lon) => Some((*lat, *lon)),
        Center::Reference(id) => lookup(id),
    };
    let mut points = Vec::new();
    for part in parts {
        match part {
            RingPart::Position(lat, lon) => points.push((*lat, *lon)),
            RingPart::Reference(id) => points.extend(lookup(id)),
            RingPart::Arc {
                center: c,
                radius,
                start,
                end,
            } => {
                if let Some(c) = center(c) {
                    points.extend(arc_points(c, *radius, *start, *end));
                }
            }
            RingPart::Circle { center: c, radius } => {
                if let Some(c) = center(c) {
                    points.extend(arc_points(c, *radius, 0.0, 360.0));
                }
            }
        }
    }
    points
}

/// Whether a boundary has references to resolve.
pub fn has_references(parts: &[RingPart]) -> bool {
    parts.iter().any(|part| {
        matches!(
            part,
            RingPart::Reference(_)
                | RingPart::Arc {
                    center: Center::Reference(_),
                    ..
                }
                | RingPart::Circle {
                    center: Center::Reference(_),
                    ..
                }
        )
    })
}

/// The positions of a `gml:pos` or `gml:posList` element (latitude,
/// longitude pairs).
pub fn parse_positions(text: &str) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    numbers.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

/// The uuid of a referenced feature (xlink:href="urn:uuid:...", or the
/// `gml:id` of a feature of the same document, "#uuid...." in the data set
/// of Spain).
pub(crate) fn href(node: &Node) -> Option<String> {
    node.attributes.get("xlink:href").map(|s| {
        ["urn:uuid:", "#uuid.", "#"]
            .iter()
            .find_map(|prefix| s.strip_prefix(prefix))
            .unwrap_or(s)
            .to_string()
    })
}

/// A length in metres, from its value and unit of measurement.
fn metres(value: f64, uom: Option<&str>) -> f64 {
    match uom.map(|u| u.to_uppercase()).as_deref() {
        Some("KM") => value * 1000.0,
        Some("NM") | Some("[NMI_I]") => value * 1852.0,
        Some("FT") => value * 0.3048,
        Some("MI") => value * 1609.344,
        _ => value,
    }
}

/// Parses an arc or a circle (the start tag being consumed), until its end tag.
pub fn parse_arc<R: std::io::BufRead>(reader: &mut Reader<R>, end: QName) -> Result<RingPart, ThrustError> {
    let mut center = None;
    let mut radius = 0.0;
    let mut start = 0.0;
    let mut stop = 360.0;
    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:pos"),
            QName("gml:pointProperty"),
            QName("gml:radius"),
            QName("gml:startAngle"),
            QName("gml:endAngle"),
        ],
        Some(end),
    ) {
        match node.name {
            QName("gml:pos") => {
                if let Some(&(lat, lon)) = parse_positions(&read_text(reader, node.name)?).first() {
                    center = Some(Center::Position(lat, lon));
                }
            }
            QName("gml:pointProperty") => {
                if let Some(id) = href(&node) {
                    center = Some(Center::Reference(id));
                }
            }
            QName("gml:radius") => {
                let uom = node.attributes.get("uom").cloned();
                let value = read_text(reader, node.name)?.trim().parse::<f64>().unwrap_or(0.0);
                radius = metres(value, uom.as_deref());
            }
            QName("gml:startAngle") => {
                start = read_text(reader, node.name)?.trim().parse().unwrap_or(0.0);
            }
            QName("gml:endAngle") => {
                stop = read_text(reader, node.name)?.trim().parse().unwrap_or(360.0);
            }
            _ => (),
        }
    }
    let center = center.ok_or_else(|| ThrustError::MissingField("center of an arc".to_string()))?;
    Ok(if end == QName("gml:CircleByCenterPoint") {
        RingPart::Circle { center, radius }
    } else {
        RingPart::Arc {
            center,
            radius,
            start,
            end: stop,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_north_and_east() {
        let (lat, lon) = destination(0.0, 0.0, 0.0, 111_195.0);
        assert!((lat - 1.0).abs() < 1e-3 && lon.abs() < 1e-9);
        let (lat, lon) = destination(0.0, 0.0, 90.0, 111_195.0);
        assert!(lat.abs() < 1e-9 && (lon - 1.0).abs() < 1e-3);
    }

    #[test]
    fn arc_from_south_to_south_east_clockwise() {
        // an arc of the AIP of China: from 184 to 488 degrees, around ZPJH
        let center = (21.974, 100.760);
        let points = arc_points(center, 50_000.0, 184.0, 488.0);
        let (first, last) = (points[0], points[points.len() - 1]);
        assert!(first.0 < center.0 && (first.1 - center.1).abs() < 0.05); // south
        assert!(last.0 < center.0 && last.1 > center.1); // south-east
                                                         // clockwise: through the west, then the north
        assert!(points.iter().any(|p| p.1 < center.1 - 0.4));
        assert!(points.iter().any(|p| p.0 > center.0 + 0.4));
    }

    #[test]
    fn resolve_references() {
        let parts = vec![
            RingPart::Position(1.0, 1.0),
            RingPart::Reference("a".to_string()),
            RingPart::Reference("unknown".to_string()),
        ];
        let lookup = |id: &str| (id == "a").then_some((2.0, 2.0));
        assert_eq!(resolve(&parts, &lookup), vec![(1.0, 1.0), (2.0, 2.0)]);
        assert!(has_references(&parts));
    }
}
