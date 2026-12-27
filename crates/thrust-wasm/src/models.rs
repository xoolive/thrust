use serde::{Deserialize, Serialize};
use thrust::data::eurocontrol::aixm::dataset as core;

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct AirportRecord {
    pub code: String,
    pub iata: Option<String>,
    pub icao: Option<String>,
    pub name: Option<String>,
    /// `airport`, `heliport`, `airport_heliport`, `landing_site` (AIXM), or
    /// `seaplane_base`, `gliderport`, `ultralight`, `balloonport` (FAA
    /// ArcGIS), or `other` (EUROCONTROL location indicators outside its
    /// area, such as cities), when the source says it
    pub kind: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub region: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct NavpointRecord {
    pub code: String,
    pub identifier: String,
    /// `navaid` or `fix`
    pub kind: String,
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub description: Option<String>,
    /// MHz, or kHz for an NDB; for a DME or a TACAN, the paired VHF
    /// frequency of its channel
    pub frequency: Option<f64>,
    /// The type as published by the source (`VOR_DME`, `RNAV Way Point`)
    pub point_type: Option<String>,
    pub region: Option<String>,
    pub source: String,
    /// The type of the point: `VOR`, `VOR/DME`, `VORTAC`, `TACAN`, `DME`,
    /// `NDB`, `NDB/DME`, `ILS`, `ILS/DME`, `LOC`, `LOC/DME`, `MARKER`,
    /// `NDB/MARKER`, `VOT`; for a fix `FIX`, `WAYPOINT`, `REPORTING`,
    /// `COORD`, `CNF`, `VFR`, `MILITARY`; or another type as published
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    /// The channel of a DME or a TACAN (`82Y`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The operational status, as published (`OPERATIONAL IFR`, `SHUTDOWN`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The hours of service, as published (`H24`, `HO`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<String>,
    /// Whether the navaid is in service (undefined: unknown)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_service: Option<bool>,
    /// The declination of the station, as published, in degrees (east
    /// positive): the direction of the zero radial of a VOR or a TACAN from
    /// true north. It may differ from the magnetic variation of the place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declination: Option<f64>,
    /// The magnetic variation at the navaid, as published, in degrees (east
    /// positive)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magnetic_variation: Option<f64>,
    /// The elevation of the station, in feet
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    /// The range of the station, in nautical miles (as X-Plane publishes
    /// it)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct AirwayPointRecord {
    pub code: String,
    pub raw_code: String,
    pub kind: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct AirwayRecord {
    pub name: String,
    pub source: String,
    pub route_class: Option<String>,
    pub points: Vec<AirwayPointRecord>,
}

/// A volume of an airspace; an airspace defined by a point only (model
/// flying, parachuting… in France) has no coordinates but its `point`
/// (longitude, latitude), with a `radius` in metres when published.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AirspaceRecord {
    pub designator: String,
    pub name: Option<String>,
    pub type_: Option<String>,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub coordinates: Vec<(f64, f64)>,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<(f64, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// The id of the airspace in its source, when it is not its designator
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl From<thrust::data::records::AirspaceRecord> for AirspaceRecord {
    fn from(value: thrust::data::records::AirspaceRecord) -> Self {
        Self {
            designator: value.designator,
            name: value.name,
            type_: value.type_,
            lower: value.lower,
            upper: value.upper,
            coordinates: value.coordinates,
            source: value.source,
            point: value.point,
            radius: value.radius,
            id: value.id,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct AirspaceLayerRecord {
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub coordinates: Vec<(f64, f64)>,
    /// The centre (longitude, latitude) of a volume defined by a point
    /// only, which has no coordinates
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<(f64, f64)>,
    /// The radius of the volume around its `point`, in metres, when
    /// published
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct AirspaceCompositeRecord {
    pub designator: String,
    pub name: Option<String>,
    pub type_: Option<String>,
    pub layers: Vec<AirspaceLayerRecord>,
    pub source: String,
}

impl From<core::AirportRecord> for AirportRecord {
    fn from(value: core::AirportRecord) -> Self {
        Self {
            code: value.code,
            iata: value.iata,
            icao: value.icao,
            name: value.name,
            kind: value.kind,
            latitude: value.latitude,
            longitude: value.longitude,
            region: value.region,
            source: value.source,
        }
    }
}

impl From<core::NavpointRecord> for NavpointRecord {
    fn from(value: core::NavpointRecord) -> Self {
        Self {
            code: value.code,
            identifier: value.identifier,
            kind: value.kind,
            name: value.name,
            latitude: value.latitude,
            longitude: value.longitude,
            description: value.description,
            frequency: value.frequency,
            point_type: value.point_type,
            region: value.region,
            source: value.source,
            r#type: value.r#type.map(|t| t.to_string()),
            channel: value.channel,
            status: value.status,
            hours: value.hours,
            in_service: value.in_service,
            declination: value.declination,
            magnetic_variation: value.magnetic_variation,
            elevation: value.elevation,
            range: value.range,
        }
    }
}

impl From<NavpointRecord> for core::NavpointRecord {
    fn from(value: NavpointRecord) -> Self {
        Self {
            code: value.code,
            identifier: value.identifier,
            kind: value.kind,
            name: value.name,
            latitude: value.latitude,
            longitude: value.longitude,
            description: value.description,
            frequency: value.frequency,
            point_type: value.point_type,
            region: value.region,
            source: value.source,
            r#type: value.r#type.as_deref().and_then(thrust::data::navaid::PointType::parse),
            channel: value.channel,
            status: value.status,
            hours: value.hours,
            in_service: value.in_service,
            declination: value.declination,
            magnetic_variation: value.magnetic_variation,
            elevation: value.elevation,
            range: value.range,
        }
    }
}

impl From<core::AirwayPointRecord> for AirwayPointRecord {
    fn from(value: core::AirwayPointRecord) -> Self {
        Self {
            code: value.code,
            raw_code: value.raw_code,
            kind: value.kind,
            latitude: value.latitude,
            longitude: value.longitude,
        }
    }
}

impl From<core::AirwayRecord> for AirwayRecord {
    fn from(value: core::AirwayRecord) -> Self {
        Self {
            name: value.name,
            source: value.source,
            route_class: value.route_class,
            points: value.points.into_iter().map(Into::into).collect(),
        }
    }
}

pub(crate) fn normalize_airway_name(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

/// The points of a kind (`fix`, `navaid`).
pub(crate) fn of_kind<'a>(navaids: &'a [NavpointRecord], kind: &str) -> Vec<&'a NavpointRecord> {
    navaids.iter().filter(|n| n.kind == kind).collect()
}

/// The point of a code, of a kind if any, else the first one.
pub(crate) fn find_kind<'a>(
    index: &std::collections::HashMap<String, Vec<usize>>,
    navaids: &'a [NavpointRecord],
    code: &str,
    kind: &str,
) -> Option<&'a NavpointRecord> {
    let indices = index.get(&code.to_uppercase())?;
    indices
        .iter()
        .filter_map(|&i| navaids.get(i))
        .find(|r| r.kind == kind)
        .or_else(|| indices.first().and_then(|&i| navaids.get(i)))
}
