use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::Node;

use super::geometry::parse_positions;
use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// A radio navigation aid (VOR, NDB, DME, etc.) as defined in AIXM.
///
/// Represents ground-based radio navigation aids used for aircraft positioning
/// and flight guidance. These are fixed transmitters with known locations.
///
/// # Fields
/// - `identifier`: Unique database key
/// - `latitude`/`longitude`: Location in WGS84 decimal degrees
/// - `name`: Published identifier/designator (e.g., "SEA" for Seattle-Tacoma VOR)
/// - `r#type`: Navaid classification (e.g., "VOR", "NDB", "DME", "TACAN")
///
/// # Example
/// ```ignore
/// let vor = Navaid {
///     identifier: "SEA".to_string(),
///     name: Some("SEATTLE-TACOMA".to_string()),
///     latitude: 47.4502,
///     longitude: -122.3088,
///     r#type: "VOR".to_string(),
///     ..Default::default()
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Navaid {
    #[serde(skip)]
    pub identifier: String,
    /// Latitude in decimal degrees
    pub latitude: f64,
    /// Longitude in decimal degrees
    pub longitude: f64,
    /// Name of the navaid (e.g., VOR identifier)
    pub name: Option<String>,
    #[serde(skip)]
    /// Type of navaid (e.g., VOR, NDB, etc.) TODO: enum?
    pub r#type: String,
    #[serde(skip)]
    /// Textual description of the navaid
    pub description: Option<String>,
}

impl AixmFeature for Navaid {
    const FEATURE: &'static str = "Navaid";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_navaid(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_navaid<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<Navaid, ThrustError> {
    let mut navaid = Navaid::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:designator"),
            QName("aixm:type"),
            QName("aixm:name"),
            QName("aixm:ElevatedPoint"),
        ],
        Some(QName("aixm:Navaid")),
    ) {
        let Node { name, .. } = node;
        match name {
            QName("gml:identifier") => {
                navaid.identifier = read_text(reader, name)?;
            }
            QName("aixm:designator") => {
                navaid.name = Some(read_text(reader, name)?);
            }
            QName("aixm:type") => {
                navaid.r#type = read_text(reader, name)?;
            }
            QName("aixm:name") => {
                navaid.description = Some(read_text(reader, name)?);
            }
            QName("aixm:ElevatedPoint") => {
                while let Ok(node) = find_node(reader, vec![QName("gml:pos")], Some(name)) {
                    let Node { name, .. } = node;
                    if let Some(&(lat, lon)) = parse_positions(&read_text(reader, name)?).first() {
                        navaid.latitude = lat;
                        navaid.longitude = lon;
                    }
                }
            }
            _ => (),
        }
    }

    Ok(navaid)
}
