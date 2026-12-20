use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::Node;

use super::geometry::parse_positions;
use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// A published waypoint or fix that is not a navigation aid (navaid).
///
/// Designated points are waypoints defined in airways and instrument procedures,
/// used for navigation guidance and route definition. They include intersections,
/// VOR/DME intersections, and other significant points.
///
/// # Fields
/// - `identifier`: Unique database identifier
/// - `latitude`/`longitude`: Location in WGS84 decimal degrees  
/// - `designator`: 5-letter ICAO designator (e.g., "APTIN")
///
/// # Example
/// ```ignore
/// let point = DesignatedPoint {
///     identifier: "DP001".to_string(),
///     designator: "APTIN".to_string(),
///     latitude: 47.6213,
///     longitude: -122.3007,
///     ..Default::default()
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DesignatedPoint {
    #[serde(skip)]
    pub identifier: String,
    /// Latitude in decimal degrees
    pub latitude: f64,
    /// Longitude in decimal degrees
    pub longitude: f64,
    #[serde(rename = "name")]
    /// Name of the designated point
    pub designator: String,
    #[serde(skip)]
    pub name: Option<String>,
    #[serde(skip)]
    /// Type of designated point (TODO: enum?)
    pub r#type: String,
}

impl AixmFeature for DesignatedPoint {
    const FEATURE: &'static str = "DesignatedPoint";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_designated_point(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_designated_point<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<DesignatedPoint, ThrustError> {
    let mut point = DesignatedPoint::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:name"),
            QName("aixm:designator"),
            QName("aixm:type"),
            QName("aixm:Point"),
        ],
        Some(QName("aixm:DesignatedPoint")),
    ) {
        let Node { name, .. } = node;
        match name {
            QName("gml:identifier") => {
                point.identifier = read_text(reader, name)?;
            }
            QName("aixm:name") => {
                point.name = Some(read_text(reader, name)?);
            }
            QName("aixm:designator") => {
                point.designator = read_text(reader, name)?;
            }
            QName("aixm:type") => {
                point.r#type = read_text(reader, name)?;
            }
            QName("aixm:Point") => {
                while let Ok(node) = find_node(reader, vec![QName("gml:pos")], Some(name)) {
                    let Node { name, .. } = node;
                    if let Some(&(lat, lon)) = parse_positions(&read_text(reader, name)?).first() {
                        point.latitude = lat;
                        point.longitude = lon;
                    }
                }
            }
            _ => (),
        }
    }

    // Points of type COORD have no designator: their name is their position
    // (490032N0021007E, the last point of KEPER9E before LFPG).
    if point.designator.trim().is_empty() {
        if let Some(name) = point.name.as_deref().filter(|n| !n.trim().is_empty()) {
            point.designator = name.trim().to_string();
        }
    }

    Ok(point)
}
