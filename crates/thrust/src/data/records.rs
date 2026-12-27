//! The records of every source (airports, navigation points, airways,
//! airspaces), built here once for the Python and the WebAssembly bindings,
//! so that both read the same tables with the same fields.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

pub use crate::data::core::aixm51::dataset::{AirportRecord, AirwayPointRecord, AirwayRecord};
pub use crate::data::navaid::NavpointRecord;

use crate::data::aiploader::Edition;
use crate::data::core::aixm51::airspace::{bounded_volumes, parse_airspaces};
use crate::data::core::aixm51::AixmSource;
use crate::data::navaid::{parse_channel, parse_frequency, PointType};
pub use crate::data::procedures::ProcedureRecord;
use crate::error::ThrustError;

/// A volume of an airspace, with its limits in flight levels (`None`: the
/// ground for `lower`, unlimited for `upper`) and its polygon as
/// (longitude, latitude); an airspace defined by a point only (model
/// flying, parachuting… in France) has no polygon but its `point`
/// (longitude, latitude), with a `radius` in metres when published.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// The id of the airspace in its source, when it is not the designator
    /// (`SIV TOULOUSE` in aiploader, the `mid` of the SIA)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// The records of a data set.
#[derive(Clone, Debug, Default)]
pub struct Records {
    pub airports: Vec<AirportRecord>,
    pub navaids: Vec<NavpointRecord>,
    /// The ATS routes
    pub airways: Vec<AirwayRecord>,
    pub airspaces: Vec<AirspaceRecord>,
    /// The SIDs and STARs (see [`crate::data::procedures`])
    pub procedures: Vec<ProcedureRecord>,
}

/// The kind of the record of a point of aiploader: `fix`, `airport` or
/// `navaid`.
fn point_kind(kind: &str) -> &'static str {
    match kind {
        "waypoint" => "fix",
        "airport" => "airport",
        _ => "navaid",
    }
}

/// The navigation point of a point of an edition (a navaid with its type,
/// frequency, channel and hours; a fix with its type as published).
pub fn edition_navpoint(point: &crate::data::aiploader::Point, country: &str, source: &str) -> NavpointRecord {
    let kind = point_kind(&point.kind);
    let point_type = if kind == "fix" {
        point.r#type.clone().or_else(|| Some(point.kind.clone()))
    } else {
        Some(point.kind.clone())
    };
    let parsed = point_type.as_deref().and_then(PointType::parse);
    NavpointRecord {
        code: point.ident.to_uppercase(),
        identifier: point.id.clone(),
        kind: kind.to_string(),
        name: point.name.clone(),
        latitude: point.latitude,
        longitude: point.longitude,
        description: point.description.clone(),
        frequency: point
            .frequency
            .as_deref()
            .and_then(|f| parse_frequency(f, parsed.as_ref())),
        // the channel, or the channel given with the frequency (Korea)
        channel: point
            .channel
            .as_deref()
            .and_then(parse_channel)
            .or_else(|| point.frequency.as_deref().and_then(parse_channel)),
        hours: point.hours.clone(),
        declination: point.declination,
        point_type,
        region: Some(country.to_string()).filter(|c| !c.is_empty()),
        source: source.to_string(),
        ..Default::default()
    }
    .normalized()
}

/// The records of editions of aiploader (or of an export of the SIA, read
/// as one): the first airport of each ICAO code; the fixes and navaids,
/// once each where several editions have the same point (same identifier,
/// kind and position: the points of a country in the editions of its
/// routes and of its airports, the points at the borders); the routes and
/// the procedures (one record per route and edition: N147 in Uzbekistan and
/// in Kazakhstan), with the points they refer to; the SIDs and STARs with
/// their legs (the approaches and holdings aside); the volumes of the
/// airspaces, by designator (the id of the airspace when it has none).
pub fn edition_records(editions: &[&Edition], source: &str) -> Records {
    let mut records = Records::default();
    let mut seen_airports = HashSet::new();
    let mut seen_points = HashSet::new();
    for edition in editions {
        let country = edition.manifest.country.as_str();
        for airport in &edition.airports {
            let icao = airport.icao.to_uppercase();
            if !seen_airports.insert(icao.clone()) {
                continue;
            }
            records.airports.push(AirportRecord {
                code: icao.clone(),
                iata: airport.iata.as_ref().map(|x| x.to_uppercase()),
                icao: Some(icao),
                name: airport.name.clone(),
                latitude: airport.latitude,
                longitude: airport.longitude,
                region: Some(country.to_string()).filter(|c| !c.is_empty()),
                source: source.to_string(),
                kind: airport.kind.clone().or_else(|| {
                    airport
                        .r#type
                        .as_deref()
                        .and_then(crate::data::core::aixm51::dataset::airport_kind)
                }),
            });
        }

        let mut references: HashMap<&str, AirwayPointRecord> = HashMap::new();
        for point in &edition.points {
            let kind = point_kind(&point.kind);
            references.insert(
                point.id.as_str(),
                AirwayPointRecord {
                    code: point.ident.to_uppercase(),
                    raw_code: point.id.clone(),
                    kind: kind.to_string(),
                    latitude: point.latitude,
                    longitude: point.longitude,
                },
            );
            if kind == "airport" {
                continue; // in the airports
            }
            let key = (
                point.ident.to_uppercase(),
                point.kind.clone(),
                (point.latitude * 1e4).round() as i64,
                (point.longitude * 1e4).round() as i64,
            );
            if seen_points.insert(key) {
                records.navaids.push(edition_navpoint(point, country, source));
            }
        }

        let resolve = |ids: &mut dyn Iterator<Item = &String>| -> Vec<AirwayPointRecord> {
            let mut points: Vec<AirwayPointRecord> = Vec::new();
            for point in ids.filter_map(|id| references.get(id.as_str())) {
                if points.last().map(|p| (&p.code, p.latitude, p.longitude))
                    != Some((&point.code, point.latitude, point.longitude))
                {
                    points.push(point.clone());
                }
            }
            points
        };
        let routes = edition.routes.iter().map(|route| AirwayRecord {
            name: route.designator.clone(),
            source: source.to_string(),
            route_class: None,
            points: resolve(&mut route.points.iter()),
        });
        records.airways.extend(routes.filter(|a| a.points.len() >= 2));
        let point = |id: &str| {
            references
                .get(id)
                .map(|p| (p.code.clone(), p.kind.clone(), p.latitude, p.longitude))
        };
        records.procedures.extend(
            edition
                .procedures
                .iter()
                .filter(|p| p.is_sid_or_star())
                .map(|p| p.record(source, point)),
        );

        records.airspaces.extend(edition_airspaces(edition, source));
    }
    crate::data::procedures::fill_database_designators(records.procedures.iter_mut());
    records
}

/// The volumes of the airspaces of an edition, by designator (the id of the
/// airspace when it has none), with limits in flight levels (heights above
/// the surface as altitudes, `UNL` as `None`).
pub fn edition_airspaces(edition: &Edition, source: &str) -> Vec<AirspaceRecord> {
    let mut out = Vec::new();
    for airspace in &edition.airspaces {
        for volume in &airspace.volumes {
            out.push(AirspaceRecord {
                designator: airspace.designator.clone().unwrap_or_else(|| airspace.id.clone()),
                name: Some(airspace.name.clone()).filter(|n| !n.is_empty()),
                type_: Some(airspace.type_.clone()),
                lower: volume.lower_flight_level(),
                upper: volume.upper_flight_level(),
                coordinates: volume.polygon.iter().map(|[lon, lat]| (*lon, *lat)).collect(),
                source: source.to_string(),
                point: volume.point.map(|[lon, lat]| (lon, lat)),
                radius: volume.radius_metres(),
                id: Some(airspace.id.clone()),
            });
        }
    }
    out
}

/// The volumes with a boundary of the airspaces of an AIXM 5.1 source with
/// a designator (the parts they are made of are only seen through them:
/// the airspaces of EUROCONTROL, LFBBCTA, are made of others), by
/// identifier, with limits in flight levels.
pub fn aixm_airspaces(source: &dyn AixmSource) -> Result<Vec<AirspaceRecord>, ThrustError> {
    let parsed = parse_airspaces(source)?;
    let mut ids: Vec<&String> = parsed.keys().collect();
    ids.sort();
    let mut out = Vec::new();
    for id in ids {
        let airspace = &parsed[id];
        let Some(designator) = airspace.lookup_designator() else {
            continue; // the parts, only seen through the others
        };
        for (polygon, lower, upper) in bounded_volumes(id, &parsed) {
            out.push(AirspaceRecord {
                designator: designator.to_string(),
                name: airspace.name.clone(),
                type_: airspace.type_.clone(),
                lower,
                upper,
                coordinates: polygon.iter().map(|(lat, lon)| (*lon, *lat)).collect(),
                source: source.label().to_string(),
                ..Default::default()
            });
        }
    }
    Ok(out)
}

/// The records of an AIXM 5.1 source (EUROCONTROL, the AIP data set of
/// China): airports, navigation points (with the frequencies and channels
/// of the VOR, DME, NDB, TACAN features when the source has them), ATS
/// routes, and airspaces when the source has them.
pub fn aixm_records(source: &dyn AixmSource) -> Result<Records, ThrustError> {
    let airspaces = || {
        if source.has("Airspace") {
            aixm_airspaces(source)
        } else {
            Ok(Vec::new())
        }
    };
    let procedures = || {
        if source.has("StandardInstrumentDeparture") || source.has("StandardInstrumentArrival") {
            crate::data::eurocontrol::database::AirwayDatabase::procedures_of(source)
        } else {
            Ok(Vec::new())
        }
    };
    // the points and routes, the airspaces and the procedures side by
    // side: about a second and a half each for EUROCONTROL
    #[cfg(not(target_arch = "wasm32"))]
    let (dataset, airspaces, procedures) = std::thread::scope(|scope| {
        let airspaces = scope.spawn(airspaces);
        let procedures = scope.spawn(procedures);
        let dataset = crate::data::core::aixm51::dataset::parse_aixm_dataset(source);
        (
            dataset,
            airspaces.join().expect("airspaces thread"),
            procedures.join().expect("procedures thread"),
        )
    });
    #[cfg(target_arch = "wasm32")]
    let (dataset, airspaces, procedures) = (
        crate::data::core::aixm51::dataset::parse_aixm_dataset(source),
        airspaces(),
        procedures(),
    );
    let (dataset, airspaces, procedures) = (dataset?, airspaces?, procedures?);
    Ok(Records {
        airports: dataset.airports,
        navaids: dataset.navaids,
        airways: dataset.airways,
        airspaces,
        procedures,
    })
}
