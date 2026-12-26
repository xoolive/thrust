use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::route_segment::PointReference;

use super::terminal_leg::{parse_leg, LegAttributes};
use super::AixmFeature;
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
    /// The path terminator, limits, speed… of the leg, when published
    #[serde(flatten)]
    pub attributes: LegAttributes,
}

impl AixmFeature for ArrivalLeg {
    const FEATURE: &'static str = "ArrivalLeg";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        let (identifier, arrival, start, end, attributes) =
            parse_leg(reader, QName("aixm:ArrivalLeg"), QName("aixm:arrival"))?;
        Ok(ArrivalLeg {
            identifier,
            arrival,
            start,
            end,
            attributes,
        })
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}
