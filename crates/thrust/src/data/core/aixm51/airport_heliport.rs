use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use super::Node;
use crate::error::ThrustError;

use super::geometry::parse_positions;
use super::{find_node, read_text, AixmFeature};
use std::io::BufRead;

/// An airport or heliport as defined in AIXM (Aeronautical Information Exchange Model).
///
/// This struct represents aviation facility data including geographic location,
/// identification codes (IATA/ICAO), and elevation information loaded from
/// EUROCONTROL AIXM baseline data files.
///
/// # Fields
/// - `identifier`: Unique database identifier
/// - `latitude`/`longitude`: Location in WGS84 decimal degrees
/// - `altitude`: Field elevation in feet above mean sea level
/// - `iata`: IATA code (e.g., "JFK"), if assigned
/// - `icao`: ICAO code (e.g., "KJFK")
/// - `name`: Official facility name
/// - `city`: Serving city/municipality
/// - `r#type`: Facility type (e.g., "Airport", "Heliport")
///
/// # Example
/// ```ignore
/// let airport = AirportHeliport {
///     identifier: "JFK".to_string(),
///     iata: Some("JFK".to_string()),
///     icao: "KJFK".to_string(),
///     latitude: 40.6413,
///     longitude: -73.7781,
///     altitude: 13.0,
///     ..Default::default()
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AirportHeliport {
    /// Unique identifier
    #[serde(skip)]
    pub identifier: String,
    /// Latitude in decimal degrees
    pub latitude: f64,
    /// Longitude in decimal degrees
    pub longitude: f64,
    /// Altitude in feet
    pub altitude: f64,
    /// IATA code, if available
    pub iata: Option<String>,
    /// ICAO code
    pub icao: String,
    /// Name of the airport/heliport
    pub name: String,
    /// City served by the airport/heliport
    pub city: Option<String>,
    /// Type of airport/heliport
    pub r#type: String,
}

impl AixmFeature for AirportHeliport {
    const FEATURE: &'static str = "AirportHeliport";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_airport_heliport(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_airport_heliport<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<AirportHeliport, ThrustError> {
    let mut airport = AirportHeliport::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:locationIndicatorICAO"),
            QName("aixm:designatorIATA"),
            QName("aixm:name"),
            QName("aixm:servedCity"),
            QName("aixm:controlType"),
            QName("aixm:ElevatedPoint"),
        ],
        Some(QName("aixm:AirportHeliport")),
    ) {
        let Node { name, .. } = node;
        match name {
            QName("gml:identifier") => {
                airport.identifier = read_text(reader, name)?;
            }
            QName("aixm:locationIndicatorICAO") => {
                airport.icao = read_text(reader, name)?;
            }
            QName("aixm:designatorIATA") => {
                airport.iata = Some(read_text(reader, name)?);
            }
            QName("aixm:name") => {
                airport.name = read_text(reader, name)?;
            }

            QName("aixm:servedCity") => {
                // nil or without a name in some national data sets (Spain)
                if find_node(reader, vec![QName("aixm:City")], Some(name)).is_ok()
                    && find_node(reader, vec![QName("aixm:name")], Some(QName("aixm:City"))).is_ok()
                {
                    airport.city = Some(read_text(reader, QName("aixm:name"))?);
                }
            }
            QName("aixm:controlType") => {
                airport.r#type = read_text(reader, name)?;
            }
            QName("aixm:ElevatedPoint") => {
                while let Ok(node) = find_node(reader, vec![QName("gml:pos"), QName("aixm:elevation")], Some(name)) {
                    let Node { name, .. } = node;
                    match name {
                        QName("gml:pos") => {
                            if let Some(&(lat, lon)) = parse_positions(&read_text(reader, name)?).first() {
                                airport.latitude = lat;
                                airport.longitude = lon;
                            }
                        }
                        QName("aixm:elevation") => {
                            // nil when unknown (xsi:nil, national data sets)
                            if let Ok(altitude) = read_text(reader, name)?.parse() {
                                airport.altitude = altitude;
                            }
                        }
                        _ => (),
                    }
                }
            }
            _ => (),
        }
    }

    Ok(airport)
}
