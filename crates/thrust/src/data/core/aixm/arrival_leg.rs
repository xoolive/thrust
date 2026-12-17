use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::route_segment::PointReference;
use super::Node;

use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// A single segment of a Standard Arrival Route (STAR) procedure.
///
/// Connects two navigation points in a terminal arrival procedure.
/// Part of the STAR that guides aircraft from the en route network to the airport.
///
/// # Fields
/// - `identifier`: Unique identifier for this leg
/// - `arrival`: Associated STAR identifier (e.g., "KSEA01")
/// - `start`: Entry point (navaid, waypoint, or airport)
/// - `end`: Exit point or subsequent waypoint
///
/// # Example
/// ```ignore
/// let leg = ArrivalLeg {
///     identifier: "LEG001".to_string(),
///     arrival: Some("KSEA01".to_string()),
///     start: PointReference::Navaid("SEA".to_string()),
///     end: PointReference::DesignatedPoint("APTIN".to_string()),
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArrivalLeg {
    pub identifier: String,
    pub arrival: Option<String>,
    pub start: PointReference,
    pub end: PointReference,
}

impl AixmFeature for ArrivalLeg {
    const FEATURE: &'static str = "ArrivalLeg";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_arrival_leg(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_arrival_leg<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<ArrivalLeg, ThrustError> {
    let mut leg = ArrivalLeg::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:startPoint"),
            QName("aixm:endPoint"),
            QName("aixm:arrival"),
        ],
        Some(QName("aixm:ArrivalLeg")),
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
            QName("aixm:arrival") => {
                leg.arrival = attributes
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
