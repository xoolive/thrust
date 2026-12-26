use crate::error::ThrustError;
use quick_xml::name::QName;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::geometry::{has_references, href, parse_arc, parse_positions, resolve, RingPart};

use super::airport_heliport::AirportHeliport;
use super::designated_point::DesignatedPoint;
use super::navaid::Navaid;
use super::{find_node, parse_features, parse_optional_features, read_text, AixmFeature, AixmSource, Node};
use std::io::BufRead;

/// A vertically bounded portion of airspace with horizontal and vertical extents.
///
/// Represents a single altitude band within an airspace area. Each volume
/// defines the limits (FL/MSL), boundary points, and references to component airspaces.
///
/// # Fields
/// - `upper_limit`: Ceiling flight level or altitude (e.g., "28000")
/// - `upper_limit_reference`: Reference datum for upper limit (e.g., "MSL", "GND")
/// - `lower_limit`: Floor flight level or altitude (e.g., "5000")
/// - `lower_limit_reference`: Reference datum for lower limit
/// - `polygon`: Boundary vertices as (latitude, longitude) tuples in WGS84
/// - `point_refs`: References to named waypoints defining the boundary
/// - `component_airspace`: Reference to a sub-airspace (if applicable)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AirspaceVolume {
    pub upper_limit: Option<String>,
    /// The unit of the upper limit (e.g. "FL", "FT", "M")
    #[serde(default)]
    pub upper_limit_uom: Option<String>,
    pub upper_limit_reference: Option<String>,
    pub lower_limit: Option<String>,
    /// The unit of the lower limit (e.g. "FL", "FT", "M")
    #[serde(default)]
    pub lower_limit_uom: Option<String>,
    pub lower_limit_reference: Option<String>,
    /// The boundary: positions and arcs around positions (references to
    /// points are resolved with [`AirspaceVolume::resolve`])
    pub polygon: Vec<(f64, f64)>,
    pub point_refs: Vec<String>,
    pub component_airspace: Option<String>,
    /// The parts of the boundary, in order
    #[serde(default)]
    pub parts: Vec<RingPart>,
}

impl AirspaceVolume {
    /// Rebuilds the boundary with the references to points resolved by
    /// `lookup` (uuid of a designated point, navaid or airport to its
    /// position), when it has any.
    pub fn resolve(&mut self, lookup: &dyn Fn(&str) -> Option<(f64, f64)>) {
        if has_references(&self.parts) {
            self.polygon = resolve(&self.parts, lookup);
        }
    }

    /// A limit in flight levels (hundreds of feet), from its value and
    /// unit: FL, FT or M (metres, for metric flight levels or altitudes).
    pub fn flight_level(value: Option<&str>, uom: Option<&str>) -> Option<f64> {
        let value = value?.trim();
        if value.eq_ignore_ascii_case("GND") || value.eq_ignore_ascii_case("SFC") {
            return Some(0.0);
        }
        let value = value.parse::<f64>().ok()?;
        Some(match uom.map(|u| u.to_uppercase()).as_deref() {
            Some("FT") => value / 100.0,
            Some("M") => value / 0.3048 / 100.0,
            _ => value,
        })
    }
}

/// A named airspace area with vertical subdivisions and associated regulations.
///
/// Represents an airspace classification (Class A, B, C, etc.) or special-use area
/// (Restricted Area, Prohibited Area, etc.) as defined in EUROCONTROL AIXM data.
/// Each airspace may contain multiple vertically-stacked volumes.
///
/// # Fields
/// - `identifier`: Unique database key
/// - `designator`: Published callsign/designator (e.g., "UKICH", "TMA MOSCOW")
/// - `type_`: Airspace classification (e.g., "Class D", "Restricted", "Danger Area")
/// - `name`: Full descriptive name
/// - `volumes`: One or more altitude bands defining the complete airspace
///
/// # Example
/// ```ignore
/// let airspace = Airspace {
///     identifier: "UKICH".to_string(),
///     designator: Some("UKICH".to_string()),
///     type_: Some("Class D".to_string()),
///     name: Some("Kyiv Terminal Area".to_string()),
///     volumes: vec![/* altitude bands */],
/// };
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Airspace {
    #[serde(skip)]
    pub identifier: String,
    pub designator: Option<String>,
    pub type_: Option<String>,
    pub name: Option<String>,
    pub volumes: Vec<AirspaceVolume>,
}

impl Airspace {
    /// The designator by which the airspace is looked up: its designator,
    /// or its name when it has none but has a type other than PART (the
    /// restricted, danger and prohibited areas of the AIP data set of China
    /// have a nil designator and their designator as name, e.g. ZB(R)803).
    /// None for the parts of other airspaces (EUROCONTROL), only seen
    /// through them.
    pub fn lookup_designator(&self) -> Option<&str> {
        if let Some(designator) = &self.designator {
            return Some(designator);
        }
        match self.type_.as_deref() {
            Some(type_) if !type_.eq_ignore_ascii_case("PART") => self.name.as_deref(),
            _ => None,
        }
    }
}

impl AixmFeature for Airspace {
    const FEATURE: &'static str = "Airspace";

    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError> {
        parse_airspace(reader)
    }

    fn identifier(&self) -> &str {
        &self.identifier
    }
}

fn parse_airspace<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<Airspace, ThrustError> {
    let mut airspace = Airspace::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("gml:identifier"),
            QName("aixm:designator"),
            QName("aixm:type"),
            QName("aixm:name"),
            QName("aixm:AirspaceVolume"),
        ],
        Some(QName("aixm:Airspace")),
    ) {
        let Node { name, .. } = node;
        match name {
            QName("gml:identifier") => {
                airspace.identifier = read_text(reader, name)?;
            }
            QName("aixm:designator") => {
                airspace.designator = Some(read_text(reader, name)?).filter(|s| !s.is_empty());
            }
            QName("aixm:type") => {
                airspace.type_ = Some(read_text(reader, name)?).filter(|s| !s.is_empty());
            }
            QName("aixm:name") => {
                airspace.name = Some(read_text(reader, name)?).filter(|s| !s.is_empty());
            }
            QName("aixm:AirspaceVolume") => {
                let volume = parse_airspace_volume(reader)?;
                airspace.volumes.push(volume);
            }
            _ => (),
        }
    }

    Ok(airspace)
}

fn parse_airspace_volume<R: std::io::BufRead>(reader: &mut Reader<R>) -> Result<AirspaceVolume, ThrustError> {
    let mut volume = AirspaceVolume::default();

    while let Ok(node) = find_node(
        reader,
        vec![
            QName("aixm:upperLimit"),
            QName("aixm:upperLimitReference"),
            QName("aixm:lowerLimit"),
            QName("aixm:lowerLimitReference"),
            QName("gml:pos"),
            QName("gml:posList"),
            QName("gml:pointProperty"),
            QName("gml:ArcByCenterPoint"),
            QName("gml:CircleByCenterPoint"),
            QName("aixm:theAirspace"),
        ],
        Some(QName("aixm:AirspaceVolume")),
    ) {
        match node.name {
            QName("aixm:upperLimit") => {
                volume.upper_limit_uom = node.attributes.get("uom").cloned();
                volume.upper_limit = Some(read_text(reader, node.name)?);
            }
            QName("aixm:upperLimitReference") => {
                volume.upper_limit_reference = Some(read_text(reader, node.name)?);
            }
            QName("aixm:lowerLimit") => {
                volume.lower_limit_uom = node.attributes.get("uom").cloned();
                volume.lower_limit = Some(read_text(reader, node.name)?);
            }
            QName("aixm:lowerLimitReference") => {
                volume.lower_limit_reference = Some(read_text(reader, node.name)?);
            }
            QName("gml:pos") | QName("gml:posList") => {
                for (lat, lon) in parse_positions(&read_text(reader, node.name)?) {
                    volume.parts.push(RingPart::Position(lat, lon));
                }
            }
            QName("gml:pointProperty") => {
                if let Some(id) = href(&node) {
                    volume.point_refs.push(id.clone());
                    volume.parts.push(RingPart::Reference(id));
                }
            }
            QName("gml:ArcByCenterPoint") | QName("gml:CircleByCenterPoint") => {
                volume.parts.push(parse_arc(reader, node.name)?);
            }
            QName("aixm:theAirspace") => {
                volume.component_airspace = href(&node);
            }
            _ => (),
        }
    }
    // positions and arcs around positions; references are resolved later
    volume.polygon = resolve(&volume.parts, &|_| None);

    Ok(volume)
}

/// The positions of the designated points, navaids and airports of a
/// source, by identifier (features without a position are left aside).
pub fn point_positions(source: &dyn AixmSource) -> Result<HashMap<String, (f64, f64)>, ThrustError> {
    let mut positions = HashMap::new();
    let mut insert = |id: &str, lat: f64, lon: f64| {
        if lat != 0.0 || lon != 0.0 {
            positions.insert(id.to_string(), (lat, lon));
        }
    };
    for p in parse_optional_features::<DesignatedPoint>(source)?.values() {
        insert(&p.identifier, p.latitude, p.longitude);
    }
    for p in parse_optional_features::<Navaid>(source)?.values() {
        insert(&p.identifier, p.latitude, p.longitude);
    }
    for p in parse_optional_features::<AirportHeliport>(source)?.values() {
        insert(&p.identifier, p.latitude, p.longitude);
    }
    Ok(positions)
}

/// The airspaces of a source, with the references to points of their
/// boundaries resolved with the points of the same source.
pub fn parse_airspaces(source: &dyn AixmSource) -> Result<HashMap<String, Airspace>, ThrustError> {
    let mut airspaces = parse_features::<Airspace>(source)?;
    let needs_points = airspaces
        .values()
        .flat_map(|a| a.volumes.iter())
        .any(|v| has_references(&v.parts));
    if needs_points {
        let positions = point_positions(source)?;
        let lookup = |id: &str| positions.get(id).copied();
        for volume in airspaces.values_mut().flat_map(|a| a.volumes.iter_mut()) {
            volume.resolve(&lookup);
        }
    }
    Ok(airspaces)
}

/// A volume with a boundary: its polygon, (latitude, longitude), and its
/// lower and upper limits in flight levels.
pub type BoundedVolume = (Vec<(f64, f64)>, Option<f64>, Option<f64>);

/// The volumes of an airspace with a boundary, its own or those of the
/// airspaces it refers to (with the limits of the referring volume when it
/// has some, as for a horizontal projection), in flight levels.
///
/// The airspaces of EUROCONTROL (LFBBCTA, LFBB) are made of others: their
/// volumes refer to the parts they are made of; those of the AIP data set
/// of China have their own boundaries.
pub fn bounded_volumes(id: &str, airspaces: &HashMap<String, Airspace>) -> Vec<BoundedVolume> {
    fn compose(id: &str, airspaces: &HashMap<String, Airspace>, depth: usize) -> Vec<BoundedVolume> {
        let Some(airspace) = airspaces.get(id) else {
            return vec![];
        };
        if depth > 8 {
            return vec![];
        }
        let mut volumes = vec![];
        for volume in &airspace.volumes {
            let lower = AirspaceVolume::flight_level(volume.lower_limit.as_deref(), volume.lower_limit_uom.as_deref());
            let upper = AirspaceVolume::flight_level(volume.upper_limit.as_deref(), volume.upper_limit_uom.as_deref());
            if volume.polygon.len() >= 3 {
                volumes.push((volume.polygon.clone(), lower, upper));
            } else if let Some(component) = &volume.component_airspace {
                let own = volume.lower_limit.is_some() || volume.upper_limit.is_some();
                for (polygon, l, u) in compose(component, airspaces, depth + 1) {
                    volumes.push(if own { (polygon, lower, upper) } else { (polygon, l, u) });
                }
            }
        }
        volumes
    }
    compose(id, airspaces, 0)
}
