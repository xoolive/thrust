use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::route_segment::PointReference;
use super::Node;

use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// A Standard Arrival Route (STAR) instrument procedure.
///
/// A STAR is a published procedure that guides arriving aircraft from the
/// en route structure to the terminal area or final approach fix. Each STAR
/// consists of one or more arrival legs connecting navigation points.
///
/// # Fields
/// - `identifier`: Unique database key
/// - `designator`: Published procedure name (e.g., "KSEA01", "ORCAS3")
/// - `airport_heliport`: Destination airport/heliport identifier
/// - `instruction`: Operating procedure notes or restrictions
/// - `connecting_points`: Sequence of waypoints and navaids defining the procedure
///
/// # Example
/// ```ignore
/// let star = StandardInstrumentArrival {
///     identifier: "STAR001".to_string(),
///     designator: "KSEA01".to_string(),
///     airport_heliport: Some("KSEA".to_string()),
///     connecting_points: vec![
///         PointReference::Navaid("SEA".to_string()),
///         PointReference::DesignatedPoint("APTIN".to_string()),
///     ],
///     ..Default::default()
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StandardInstrumentArrival {
    #[serde(skip)]
    pub identifier: String,
    pub designator: String,
    pub airport_heliport: Option<String>,
    pub instruction: Option<String>,
    pub connecting_points: Vec<PointReference>,
}

impl AixmFeature for StandardInstrumentArrival {
    const FEATURE: &'static str = "StandardInstrumentArrival";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_standard_instrument_arrival(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_standard_instrument_arrival<R: std::io::BufRead>(
    reader: &mut Reader<R>,
) -> Result<StandardInstrumentArrival, ThrustError> {
    let mut arrival = StandardInstrumentArrival::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:airportHeliport"),
            QName("aixm:designator"),
            QName("aixm:instruction"),
            QName("aixm:extension"),
        ],
        Some(QName("aixm:StandardInstrumentArrival")),
    ) {
        let Node { name, attributes } = node;
        match name {
            QName("gml:identifier") => {
                arrival.identifier = read_text(reader, name)?;
            }
            QName("aixm:airportHeliport") => {
                arrival.airport_heliport = extract_uuid_href(&attributes);
            }
            QName("aixm:designator") => {
                arrival.designator = read_text(reader, name)?;
            }
            QName("aixm:instruction") => {
                arrival.instruction = Some(read_text(reader, name)?);
            }
            QName("aixm:extension") => {
                while let Ok(node) = find_node(
                    reader,
                    vec![QName("adrext:connectingPoint")],
                    Some(QName("aixm:extension")),
                ) {
                    if let Some(point) = parse_connecting_point(reader, node.name)? {
                        arrival.connecting_points.push(point);
                    }
                }
            }
            _ => (),
        }
    }

    Ok(arrival)
}

fn parse_connecting_point<R: std::io::BufRead>(
    reader: &mut Reader<R>,
    end: QName,
) -> Result<Option<PointReference>, ThrustError> {
    while let Ok(node) = find_node(reader, vec![QName("aixm:TerminalSegmentPoint")], Some(end)) {
        while let Ok(node) = find_node(
            reader,
            vec![
                QName("aixm:pointChoice_fixDesignatedPoint"),
                QName("aixm:pointChoice_navaidSystem"),
            ],
            Some(node.name),
        ) {
            let Node { name, attributes } = node;
            if let Some(id) = extract_uuid_href(&attributes) {
                return Ok(Some(match name {
                    QName("aixm:pointChoice_fixDesignatedPoint") => PointReference::DesignatedPoint(id),
                    QName("aixm:pointChoice_navaidSystem") => PointReference::Navaid(id),
                    _ => PointReference::None,
                }));
            }
        }
    }

    Ok(None)
}

fn extract_uuid_href(attributes: &HashMap<String, String>) -> Option<String> {
    attributes
        .get("xlink:href")
        .map(|s| s.strip_prefix("urn:uuid:").unwrap_or(s).to_string())
}
