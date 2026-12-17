use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::Node;

use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// An Airway Traffic Service (ATS) route connecting navigation points.
///
/// ATS routes are established airways defined by a sequence of navigation points.
/// The route name follows ICAO convention: `[prefix]second_letter number[multiple_identifier]`
///
/// # Examples of Route Designators
/// - `"N100"` (North Atlantic tracks): prefix=None, second_letter="N", number="100", multiple_id=None
/// - `"UN123"` (Upper routes): prefix="U", second_letter="N", number="123", multiple_id=None
/// - `"N456B"` (Alternative routing): prefix=None, second_letter="N", number="456", multiple_id="B"
/// - `"B216A"` (Jet route with alternative): prefix="B", second_letter="2", number="16", multiple_id="A"
///
/// # Fields
/// - `identifier`: Unique database identifier
/// - `prefix`: First letter (e.g., "U" for Upper, "L" for Lower), or None
/// - `second_letter`: Route category designator (e.g., "N" for North Atlantic)
/// - `number`: Numeric designator (1-999)
/// - `multiple_identifier`: Optional letter for alternative routes
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Route {
    #[serde(skip)]
    pub identifier: String,
    /// The prefix of the route, if any (must be "U" if any)
    pub prefix: Option<String>,
    /// The second letter of the route
    pub second_letter: Option<String>,
    /// The number of the route
    pub number: Option<String>,
    /// The multiple identifier of the route, if any
    pub multiple_identifier: Option<String>,
}

impl AixmFeature for Route {
    const FEATURE: &'static str = "Route";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_route(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_route<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<Route, ThrustError> {
    let mut route = Route::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:designatorPrefix"),
            QName("aixm:designatorSecondLetter"),
            QName("aixm:designatorNumber"),
            QName("aixm:multipleIdentifier"),
        ],
        Some(QName("aixm:Route")),
    ) {
        let Node { name, .. } = node;
        match name {
            QName("gml:identifier") => {
                route.identifier = read_text(reader, name)?;
            }
            QName("aixm:designatorPrefix") => {
                route.prefix = Some(read_text(reader, name)?);
            }
            QName("aixm:designatorSecondLetter") => {
                route.second_letter = Some(read_text(reader, name)?);
            }
            QName("aixm:designatorNumber") => {
                route.number = Some(read_text(reader, name)?);
            }
            QName("aixm:multipleIdentifier") => {
                route.multiple_identifier = Some(read_text(reader, name)?);
            }
            _ => (),
        }
    }
    Ok(route)
}
