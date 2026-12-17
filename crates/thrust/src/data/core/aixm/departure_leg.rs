use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::route_segment::PointReference;
use super::Node;

use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// A single segment of a Standard Instrument Departure (SID) procedure.
///
/// Connects two navigation points in a terminal departure procedure.
/// Part of the SID that guides aircraft from the airport through the
/// departure phase into the en route network.
///
/// # Fields
/// - `identifier`: Unique identifier for this leg
/// - `departure`: Associated SID identifier (e.g., "KSEA01")
/// - `start`: Entry point (airport or initial waypoint)
/// - `end`: Exit point to the next leg or navaid
///
/// # Example
/// ```ignore
/// let leg = DepartureLeg {
///     identifier: "LEG001".to_string(),
///     departure: Some("KSEA01".to_string()),
///     start: PointReference::Airport("KSEA".to_string()),
///     end: PointReference::DesignatedPoint("KENRY".to_string()),
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DepartureLeg {
    pub identifier: String,
    pub departure: Option<String>,
    pub start: PointReference,
    pub end: PointReference,
}

impl AixmFeature for DepartureLeg {
    const FEATURE: &'static str = "DepartureLeg";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_departure_leg(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_departure_leg<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<DepartureLeg, ThrustError> {
    let mut leg = DepartureLeg::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:startPoint"),
            QName("aixm:endPoint"),
            QName("aixm:departure"),
        ],
        Some(QName("aixm:DepartureLeg")),
    ) {
        let Node { name, attributes } = node;
        match name {
            QName("gml:identifier") => {
                leg.identifier = read_text(reader, name)?;
            }
            QName("aixm:startPoint") => {
                leg.start = parse_terminal_segment_point(reader, name)?;
            }
            QName("aixm:endPoint") => {
                leg.end = parse_terminal_segment_point(reader, name)?;
            }
            QName("aixm:departure") => {
                leg.departure = attributes
                    .get("xlink:href")
                    .map(|s| s.strip_prefix("urn:uuid:").unwrap_or(s).to_string());
            }
            _ => (),
        }
    }
    Ok(leg)
}

fn parse_terminal_segment_point<R: std::io::BufRead>(
    reader: &mut Reader<R>,
    end: QName,
) -> Result<PointReference, ThrustError> {
    while let Ok(node) = find_node(reader, vec![QName("aixm:TerminalSegmentPoint")], Some(end)) {
        while let Ok(node) = find_node(
            reader,
            vec![
                QName("aixm:pointChoice_fixDesignatedPoint"),
                QName("aixm:pointChoice_navaidSystem"),
                QName("aixm:pointChoice_airportReferencePoint"),
            ],
            Some(node.name),
        ) {
            let Node { name, attributes } = node;
            if let Some(id) = attributes
                .get("xlink:href")
                .map(|s| s.strip_prefix("urn:uuid:").unwrap_or(s).to_string())
            {
                return Ok(match name {
                    QName("aixm:pointChoice_fixDesignatedPoint") => PointReference::DesignatedPoint(id),
                    QName("aixm:pointChoice_navaidSystem") => PointReference::Navaid(id),
                    QName("aixm:pointChoice_airportReferencePoint") => PointReference::AirportHeliport(id),
                    _ => PointReference::None,
                });
            }
        }
    }
    Ok(PointReference::None)
}
