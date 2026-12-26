use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::route_segment::PointReference;

use super::terminal_leg::{parse_leg, LegAttributes};
use super::AixmFeature;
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
    /// The path terminator, limits, speed… of the leg, when published
    #[serde(flatten)]
    pub attributes: LegAttributes,
}

impl AixmFeature for DepartureLeg {
    const FEATURE: &'static str = "DepartureLeg";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        let (identifier, departure, start, end, attributes) =
            parse_leg(reader, QName("aixm:DepartureLeg"), QName("aixm:departure"))?;
        Ok(DepartureLeg {
            identifier,
            departure,
            start,
            end,
            attributes,
        })
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}
