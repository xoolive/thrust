//! The legs of the procedures of AIXM 5.1 (`DepartureLeg`, `ArrivalLeg`):
//! their points and their attributes, shared by both features.

use std::io::BufRead;

use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::route_segment::PointReference;
use super::{find_node, read_text, Node};
use crate::error::ThrustError;

/// The attributes of a leg of a procedure, as published (each optional):
/// EUROCONTROL publishes the vertical limits of the legs only.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct LegAttributes {
    /// The ARINC 424 path terminator (`legTypeARINC`: `TF`, `CA`…)
    pub path_terminator: Option<String>,
    /// `LEFT`, `RIGHT` or `EITHER`
    pub turn_direction: Option<String>,
    pub course: Option<f64>,
    /// The lower limit (`GND`, `100`) and its unit (`FL`, `FT`, `M`)
    pub lower_limit: Option<String>,
    pub lower_limit_uom: Option<String>,
    /// The upper limit (`UNL`, `250`) and its unit
    pub upper_limit: Option<String>,
    pub upper_limit_uom: Option<String>,
    /// How to read the limits (`AT_LOWER`, `ABOVE_LOWER`, `BELOW_UPPER`,
    /// `BETWEEN`…), when published
    pub altitude_interpretation: Option<String>,
    pub speed_limit: Option<f64>,
    pub speed_limit_uom: Option<String>,
    /// `AT_LOWER`, `ABOVE_LOWER`, `BELOW_UPPER`…, when published
    pub speed_interpretation: Option<String>,
}

/// A leg read from an AIXM document: identifier, procedure, start and end
/// points, attributes.
pub(crate) type ParsedLeg = (String, Option<String>, PointReference, PointReference, LegAttributes);

fn href(attributes: &std::collections::HashMap<String, String>) -> Option<String> {
    attributes
        .get("xlink:href")
        .map(|s| s.strip_prefix("urn:uuid:").unwrap_or(s).to_string())
}

/// Parses a leg, the start tag (`aixm:DepartureLeg`) being consumed:
/// `procedure` is the element referring to its procedure (`aixm:departure`).
pub(crate) fn parse_leg<R: BufRead>(
    reader: &mut Reader<R>,
    feature: QName,
    procedure: QName,
) -> Result<ParsedLeg, ThrustError> {
    let mut identifier = String::new();
    let mut reference = None;
    let mut start = PointReference::None;
    let mut end = PointReference::None;
    let mut attributes = LegAttributes::default();
    let text = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:startPoint"),
            QName("aixm:endPoint"),
            procedure,
            QName("aixm:legTypeARINC"),
            QName("aixm:turnDirection"),
            QName("aixm:course"),
            QName("aixm:lowerLimitAltitude"),
            QName("aixm:upperLimitAltitude"),
            QName("aixm:altitudeInterpretation"),
            QName("aixm:speedLimit"),
            QName("aixm:speedInterpretation"),
        ],
        Some(feature),
    ) {
        let Node { name, attributes: xml } = node;
        let uom = xml.get("uom").cloned();
        match name {
            QName("gml:identifier") => identifier = read_text(reader, name)?,
            QName("aixm:startPoint") => start = parse_terminal_segment_point(reader, name)?,
            QName("aixm:endPoint") => end = parse_terminal_segment_point(reader, name)?,
            QName("aixm:legTypeARINC") => attributes.path_terminator = text(read_text(reader, name)?),
            QName("aixm:turnDirection") => attributes.turn_direction = text(read_text(reader, name)?),
            QName("aixm:course") => attributes.course = read_text(reader, name)?.trim().parse().ok(),
            QName("aixm:lowerLimitAltitude") => {
                attributes.lower_limit = text(read_text(reader, name)?);
                attributes.lower_limit_uom = uom;
            }
            QName("aixm:upperLimitAltitude") => {
                attributes.upper_limit = text(read_text(reader, name)?);
                attributes.upper_limit_uom = uom;
            }
            QName("aixm:altitudeInterpretation") => attributes.altitude_interpretation = text(read_text(reader, name)?),
            QName("aixm:speedLimit") => {
                attributes.speed_limit = read_text(reader, name)?.trim().parse().ok();
                attributes.speed_limit_uom = uom;
            }
            QName("aixm:speedInterpretation") => attributes.speed_interpretation = text(read_text(reader, name)?),
            name if name == procedure => reference = href(&xml),
            _ => (),
        }
    }
    Ok((identifier, reference, start, end, attributes))
}

/// The point of a `TerminalSegmentPoint` (a designated point, a navaid, or
/// the reference point of an airport).
pub(crate) fn parse_terminal_segment_point<R: BufRead>(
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
            if let Some(id) = href(&attributes) {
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
