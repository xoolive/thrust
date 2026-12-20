//! EUROCONTROL airway database handling.
//!
//! This module provides functionality to load and query an airway database

use std::hash::Hash;
use std::{
    collections::{HashMap, HashSet},
    path,
};

use geodesy::prelude::*;
use once_cell::sync::Lazy;
use serde::Serialize;

use crate::data::core::aixm::{
    airport_heliport::AirportHeliport,
    arrival_leg::ArrivalLeg,
    departure_leg::DepartureLeg,
    designated_point::DesignatedPoint,
    navaid::Navaid,
    open, parse_features, parse_optional_features,
    route::Route,
    route_segment::{PointReference, RouteSegment},
    standard_instrument_arrival::StandardInstrumentArrival,
    standard_instrument_departure::StandardInstrumentDeparture,
    AixmSource,
};
use crate::data::field15::{Altitude, Speed};
use crate::data::field15::{Connector, Field15Element, Modifier, Point};
use crate::error::ThrustError;

/// A compiled EUROCONTROL navigational database for querying routes and procedures.
///
/// This struct provides fast lookups of airports, navaids, designated points, routes, and
/// instrument procedures (SIDs/STARs) loaded from AIXM data files. The database is typically
/// loaded once and used to resolve route segments and procedure exit/entry points.
///
/// # Internals
/// Data is stored in HashMaps keyed by identifier for efficient lookup.
/// Private fields ensure data consistency and enable future optimizations.
///
/// # Example
/// ```ignore
/// use std::path::Path;
/// use thrust::data::eurocontrol::database::AirwayDatabase;
///
/// let db = AirwayDatabase::new(Path::new("/path/to/eurocontrol/data"))?;
/// let exit_points = db.resolve_sid_points("RCKT2");
/// ```
#[derive(Debug, Clone, Default)]
pub struct AirwayDatabase {
    pub(crate) airports: HashMap<String, AirportHeliport>,
    pub(crate) navaids: HashMap<String, Navaid>,
    pub(crate) designated_points: HashMap<String, DesignatedPoint>,
    pub(crate) route_segments: HashMap<String, RouteSegment>,
    pub(crate) routes: HashMap<String, Route>,
    arrival_legs: HashMap<String, ArrivalLeg>,
    departure_legs: HashMap<String, DepartureLeg>,
    standard_instrument_arrivals: HashMap<String, StandardInstrumentArrival>,
    standard_instrument_departures: HashMap<String, StandardInstrumentDeparture>,
}

impl AirwayDatabase {
    /// Load the airway database from AIXM data: a directory of EUROCONTROL
    /// zip files, an archive of the AIP data set of China, or a directory of
    /// such archives (the latest one).
    pub fn new(path: &path::Path) -> Result<Self, ThrustError> {
        Self::from_source(open(path, None)?.as_ref())
    }

    /// Load the airway database from AIXM data in effect at a time (for a
    /// directory of archives of the AIP data set of China).
    pub fn at(path: &path::Path, when: chrono::DateTime<chrono::Utc>) -> Result<Self, ThrustError> {
        Self::from_source(open(path, Some(when))?.as_ref())
    }

    /// Load the airway database from an AIXM source.
    pub fn from_source(source: &dyn AixmSource) -> Result<Self, ThrustError> {
        Ok(AirwayDatabase {
            airports: parse_features(source)?,
            navaids: parse_features(source)?,
            designated_points: parse_features(source)?,
            route_segments: parse_features(source)?,
            routes: parse_features(source)?,
            arrival_legs: parse_optional_features(source)?,
            departure_legs: parse_optional_features(source)?,
            standard_instrument_arrivals: parse_optional_features(source)?,
            standard_instrument_departures: parse_optional_features(source)?,
        })
    }

    /// Add the features of another database: another AIXM data set, such as
    /// the AIP data set of China next to EUROCONTROL's. A point of `other`
    /// (designated point, navaid, airport) with the name of a point already
    /// here, less than [`SAME_POINT`](Self::SAME_POINT) metres away, is taken
    /// as that point, so that the airways of both data sets meet there.
    pub fn merge(&mut self, other: AirwayDatabase) {
        let mut known: HashMap<String, Vec<(PointReference, f64, f64)>> = HashMap::new();
        for (id, point) in &self.designated_points {
            known.entry(point.designator.trim().to_uppercase()).or_default().push((
                PointReference::DesignatedPoint(id.clone()),
                point.latitude,
                point.longitude,
            ));
        }
        for (id, navaid) in &self.navaids {
            if let Some(name) = &navaid.name {
                known.entry(name.trim().to_uppercase()).or_default().push((
                    PointReference::Navaid(id.clone()),
                    navaid.latitude,
                    navaid.longitude,
                ));
            }
        }
        for (id, airport) in &self.airports {
            known.entry(airport.icao.trim().to_uppercase()).or_default().push((
                PointReference::AirportHeliport(id.clone()),
                airport.latitude,
                airport.longitude,
            ));
        }
        let same = |name: &str, latitude: f64, longitude: f64| {
            known.get(&name.trim().to_uppercase()).and_then(|points| {
                points
                    .iter()
                    .find(|(_, lat, lon)| haversine(latitude, longitude, *lat, *lon) < Self::SAME_POINT)
                    .map(|(reference, _, _)| reference.clone())
            })
        };

        let mut alias: HashMap<String, PointReference> = HashMap::new();
        for (id, point) in other.designated_points {
            match same(&point.designator, point.latitude, point.longitude) {
                Some(reference) => _ = alias.insert(id, reference),
                None => _ = self.designated_points.insert(id, point),
            }
        }
        for (id, navaid) in other.navaids {
            let found = navaid
                .name
                .as_deref()
                .and_then(|name| same(name, navaid.latitude, navaid.longitude));
            match found {
                Some(reference) => _ = alias.insert(id, reference),
                None => _ = self.navaids.insert(id, navaid),
            }
        }
        for (id, airport) in other.airports {
            match same(&airport.icao, airport.latitude, airport.longitude) {
                Some(reference) => _ = alias.insert(id, reference),
                None => _ = self.airports.insert(id, airport),
            }
        }

        let point = |reference: PointReference| match &reference {
            PointReference::DesignatedPoint(id) | PointReference::Navaid(id) | PointReference::AirportHeliport(id) => {
                alias.get(id).cloned().unwrap_or(reference)
            }
            PointReference::None => reference,
        };
        let airport = |id: Option<String>| match id.as_ref().and_then(|id| alias.get(id)) {
            Some(PointReference::AirportHeliport(known)) => Some(known.clone()),
            _ => id,
        };
        for (id, mut segment) in other.route_segments {
            segment.start = point(segment.start);
            segment.end = point(segment.end);
            self.route_segments.insert(id, segment);
        }
        self.routes.extend(other.routes);
        for (id, mut leg) in other.arrival_legs {
            leg.start = point(leg.start);
            leg.end = point(leg.end);
            self.arrival_legs.insert(id, leg);
        }
        for (id, mut leg) in other.departure_legs {
            leg.start = point(leg.start);
            leg.end = point(leg.end);
            self.departure_legs.insert(id, leg);
        }
        for (id, mut star) in other.standard_instrument_arrivals {
            star.airport_heliport = airport(star.airport_heliport);
            star.connecting_points = star.connecting_points.into_iter().map(point).collect();
            self.standard_instrument_arrivals.insert(id, star);
        }
        for (id, mut sid) in other.standard_instrument_departures {
            sid.airport_heliport = airport(sid.airport_heliport);
            sid.connecting_points = sid.connecting_points.into_iter().map(point).collect();
            self.standard_instrument_departures.insert(id, sid);
        }
    }

    /// Two points of the same name closer than this (metres), in two data
    /// sets merged with [`merge`](Self::merge), are the same point.
    pub const SAME_POINT: f64 = 5_000.;

    /// Add a designated point (waypoint), for databases built from other
    /// sources than AIXM (see [`crate::data::aiploader`] and the FAA NASR).
    pub fn add_designated_point(&mut self, id: &str, designator: &str, latitude: f64, longitude: f64) {
        self.designated_points.insert(
            id.to_string(),
            DesignatedPoint {
                identifier: id.to_string(),
                latitude,
                longitude,
                designator: designator.to_string(),
                name: None,
                r#type: String::new(),
            },
        );
    }

    /// Add a navaid, identified by its published identifier (`ident`).
    pub fn add_navaid(
        &mut self,
        id: &str,
        ident: &str,
        kind: &str,
        latitude: f64,
        longitude: f64,
        description: Option<String>,
    ) {
        self.navaids.insert(
            id.to_string(),
            Navaid {
                identifier: id.to_string(),
                latitude,
                longitude,
                name: Some(ident.to_string()),
                r#type: kind.to_string(),
                description,
            },
        );
    }

    /// Add an airport.
    pub fn add_airport(
        &mut self,
        id: &str,
        icao: &str,
        iata: Option<String>,
        name: Option<String>,
        latitude: f64,
        longitude: f64,
    ) {
        self.airports.insert(
            id.to_string(),
            AirportHeliport {
                identifier: id.to_string(),
                latitude,
                longitude,
                icao: icao.to_string(),
                iata,
                name: name.unwrap_or_default(),
                ..Default::default()
            },
        );
    }

    /// Add an ATS route (e.g. `UM605`, `Y88`) through points in order, as
    /// one segment between consecutive points.
    pub fn add_route(&mut self, id: &str, designator: &str, points: &[PointReference]) {
        let mut route = route_parts(designator);
        route.identifier = id.to_string();
        self.routes.insert(id.to_string(), route);
        for (i, pair) in points.windows(2).enumerate() {
            let segment = format!("{id}/{i}");
            self.route_segments.insert(
                segment.clone(),
                RouteSegment {
                    identifier: segment,
                    route_formed: Some(id.to_string()),
                    start: pair[0].clone(),
                    end: pair[1].clone(),
                },
            );
        }
    }

    /// Add a SID (`departure`) or a STAR through its fixes in order, at an
    /// airport (the id of an airport of the database).
    pub fn add_procedure(
        &mut self,
        id: &str,
        departure: bool,
        designator: &str,
        airport: Option<String>,
        points: &[PointReference],
    ) {
        for (i, pair) in points.windows(2).enumerate() {
            let leg = format!("{id}/{i}");
            if departure {
                self.departure_legs.insert(
                    leg.clone(),
                    DepartureLeg {
                        identifier: leg,
                        departure: Some(id.to_string()),
                        start: pair[0].clone(),
                        end: pair[1].clone(),
                    },
                );
            } else {
                self.arrival_legs.insert(
                    leg.clone(),
                    ArrivalLeg {
                        identifier: leg,
                        arrival: Some(id.to_string()),
                        start: pair[0].clone(),
                        end: pair[1].clone(),
                    },
                );
            }
        }
        let connecting_points = match (points.first(), points.last()) {
            (Some(first), Some(last)) => vec![if departure { last } else { first }.clone()],
            _ => vec![],
        };
        if departure {
            self.standard_instrument_departures.insert(
                id.to_string(),
                StandardInstrumentDeparture {
                    identifier: id.to_string(),
                    designator: designator.to_string(),
                    airport_heliport: airport,
                    instruction: None,
                    connecting_points,
                },
            );
        } else {
            self.standard_instrument_arrivals.insert(
                id.to_string(),
                StandardInstrumentArrival {
                    identifier: id.to_string(),
                    designator: designator.to_string(),
                    airport_heliport: airport,
                    instruction: None,
                    connecting_points,
                },
            );
        }
    }

    /// The number of airports, navaids, designated points and routes.
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.airports.len(),
            self.navaids.len(),
            self.designated_points.len(),
            self.routes.len(),
        )
    }

    /// Resolve SID connecting points by procedure designator.
    pub fn resolve_sid_points(&self, name: &str) -> Vec<ResolvedPoint> {
        let sid_ids = self
            .standard_instrument_departures
            .values()
            .filter(|sid| sid.designator.trim().eq_ignore_ascii_case(name))
            .map(|sid| sid.identifier.clone())
            .collect::<std::collections::HashSet<_>>();

        let fallback_points = self
            .standard_instrument_departures
            .values()
            .filter(|sid| sid.designator.trim().eq_ignore_ascii_case(name))
            .flat_map(|sid| sid.connecting_points.iter().cloned())
            .collect::<Vec<_>>();

        let exit_points = self.procedure_exit_points(&sid_ids, true);
        let points_to_resolve = if exit_points.is_empty() {
            fallback_points
        } else {
            exit_points
        };

        let mut points = points_to_resolve
            .iter()
            .map(|p| ResolvedPoint::from_db(p, self))
            .filter(|p| !matches!(p, ResolvedPoint::None))
            .collect::<Vec<_>>();
        points.sort_by_key(|p| format!("{p:?}"));
        points.dedup();
        points
    }

    /// Resolve STAR connecting points by procedure designator.
    pub fn resolve_star_points(&self, name: &str) -> Vec<ResolvedPoint> {
        let star_ids = self
            .standard_instrument_arrivals
            .values()
            .filter(|star| star.designator.trim().eq_ignore_ascii_case(name))
            .map(|star| star.identifier.clone())
            .collect::<std::collections::HashSet<_>>();

        let fallback_points = self
            .standard_instrument_arrivals
            .values()
            .filter(|star| star.designator.trim().eq_ignore_ascii_case(name))
            .flat_map(|star| star.connecting_points.iter().cloned())
            .collect::<Vec<_>>();

        let entry_points = self.procedure_entry_points(&star_ids, false);
        let points_to_resolve = if entry_points.is_empty() {
            fallback_points
        } else {
            entry_points
        };

        let mut points = points_to_resolve
            .iter()
            .map(|p| ResolvedPoint::from_db(p, self))
            .filter(|p| !matches!(p, ResolvedPoint::None))
            .collect::<Vec<_>>();
        points.sort_by_key(|p| format!("{p:?}"));
        points.dedup();
        points
    }

    /// Whether a procedure belongs to an airport (ICAO code); any airport if None.
    fn procedure_at(&self, airport_ref: &Option<String>, icao: Option<&str>) -> bool {
        match icao {
            None => true,
            Some(icao) => airport_ref
                .as_ref()
                .and_then(|id| self.airports.get(id))
                .is_some_and(|airport| airport.icao.trim().eq_ignore_ascii_case(icao.trim())),
        }
    }

    /// Resolve SID procedures by designator as route-like segments.
    pub fn resolve_sid_routes(&self, name: &str) -> Vec<ResolvedRoute> {
        self.resolve_sid_routes_at(name, None)
    }

    /// Resolve SID procedures by designator, departing from an airport (ICAO
    /// code) if given, as route-like segments.
    pub fn resolve_sid_routes_at(&self, name: &str, origin: Option<&str>) -> Vec<ResolvedRoute> {
        self.standard_instrument_departures
            .values()
            .filter(|sid| sid.designator.trim().eq_ignore_ascii_case(name))
            .filter(|sid| self.procedure_at(&sid.airport_heliport, origin))
            .map(|sid| {
                let segments = self
                    .departure_legs
                    .values()
                    .filter(|leg| leg.departure.as_ref().is_some_and(|id| id == &sid.identifier))
                    .filter_map(|leg| {
                        let start = ResolvedPoint::from_db(&leg.start, self);
                        let end = ResolvedPoint::from_db(&leg.end, self);
                        if matches!(start, ResolvedPoint::None) || matches!(end, ResolvedPoint::None) {
                            None
                        } else {
                            Some(ResolvedRouteSegment {
                                start,
                                end,
                                name: Some(sid.designator.clone()),
                                altitude: None,
                                speed: None,
                            })
                        }
                    })
                    .collect::<Vec<_>>();
                ResolvedRoute {
                    segments: order_route_segments(segments),
                    name: sid.designator.clone(),
                }
            })
            .collect()
    }

    /// Resolve STAR procedures by designator as route-like segments.
    pub fn resolve_star_routes(&self, name: &str) -> Vec<ResolvedRoute> {
        self.resolve_star_routes_at(name, None)
    }

    /// Resolve STAR procedures by designator, arriving at an airport (ICAO
    /// code) if given, as route-like segments.
    pub fn resolve_star_routes_at(&self, name: &str, destination: Option<&str>) -> Vec<ResolvedRoute> {
        self.standard_instrument_arrivals
            .values()
            .filter(|star| star.designator.trim().eq_ignore_ascii_case(name))
            .filter(|star| self.procedure_at(&star.airport_heliport, destination))
            .map(|star| {
                let segments = self
                    .arrival_legs
                    .values()
                    .filter(|leg| leg.arrival.as_ref().is_some_and(|id| id == &star.identifier))
                    .filter_map(|leg| {
                        let start = ResolvedPoint::from_db(&leg.start, self);
                        let end = ResolvedPoint::from_db(&leg.end, self);
                        if matches!(start, ResolvedPoint::None) || matches!(end, ResolvedPoint::None) {
                            None
                        } else {
                            Some(ResolvedRouteSegment {
                                start,
                                end,
                                name: Some(star.designator.clone()),
                                altitude: None,
                                speed: None,
                            })
                        }
                    })
                    .collect::<Vec<_>>();
                ResolvedRoute {
                    segments: order_route_segments(segments),
                    name: star.designator.clone(),
                }
            })
            .collect()
    }

    fn procedure_exit_points(
        &self,
        procedure_ids: &std::collections::HashSet<String>,
        is_departure: bool,
    ) -> Vec<PointReference> {
        let legs: Vec<(PointReference, PointReference)> = if is_departure {
            self.departure_legs
                .values()
                .filter(|leg| leg.departure.as_ref().is_some_and(|id| procedure_ids.contains(id)))
                .map(|leg| (leg.start.clone(), leg.end.clone()))
                .collect()
        } else {
            self.arrival_legs
                .values()
                .filter(|leg| leg.arrival.as_ref().is_some_and(|id| procedure_ids.contains(id)))
                .map(|leg| (leg.start.clone(), leg.end.clone()))
                .collect()
        };

        let mut indegree: HashMap<String, usize> = HashMap::new();
        let mut outdegree: HashMap<String, usize> = HashMap::new();
        let mut refs: HashMap<String, PointReference> = HashMap::new();

        for (start, end) in &legs {
            let s = start.name();
            let e = end.name();

            if !s.is_empty() {
                refs.insert(s.clone(), start.clone());
                outdegree.entry(s).and_modify(|v| *v += 1).or_insert(1);
            }
            if !e.is_empty() {
                refs.insert(e.clone(), end.clone());
                indegree.entry(e).and_modify(|v| *v += 1).or_insert(1);
            }
        }

        refs.into_iter()
            .filter_map(|(name, point_ref)| {
                if point_ref.is_airport_heliport() {
                    return None;
                }
                let in_d = *indegree.get(&name).unwrap_or(&0);
                let out_d = *outdegree.get(&name).unwrap_or(&0);
                if out_d == 0 && in_d > 0 {
                    Some(point_ref)
                } else {
                    None
                }
            })
            .collect()
    }

    fn procedure_entry_points(
        &self,
        procedure_ids: &std::collections::HashSet<String>,
        is_departure: bool,
    ) -> Vec<PointReference> {
        let legs: Vec<(PointReference, PointReference)> = if is_departure {
            self.departure_legs
                .values()
                .filter(|leg| leg.departure.as_ref().is_some_and(|id| procedure_ids.contains(id)))
                .map(|leg| (leg.start.clone(), leg.end.clone()))
                .collect()
        } else {
            self.arrival_legs
                .values()
                .filter(|leg| leg.arrival.as_ref().is_some_and(|id| procedure_ids.contains(id)))
                .map(|leg| (leg.start.clone(), leg.end.clone()))
                .collect()
        };

        let mut indegree: HashMap<String, usize> = HashMap::new();
        let mut outdegree: HashMap<String, usize> = HashMap::new();
        let mut refs: HashMap<String, PointReference> = HashMap::new();

        for (start, end) in &legs {
            let s = start.name();
            let e = end.name();

            if !s.is_empty() {
                refs.insert(s.clone(), start.clone());
                outdegree.entry(s).and_modify(|v| *v += 1).or_insert(1);
            }
            if !e.is_empty() {
                refs.insert(e.clone(), end.clone());
                indegree.entry(e).and_modify(|v| *v += 1).or_insert(1);
            }
        }

        refs.into_iter()
            .filter_map(|(name, point_ref)| {
                if point_ref.is_airport_heliport() {
                    return None;
                }
                let in_d = *indegree.get(&name).unwrap_or(&0);
                let out_d = *outdegree.get(&name).unwrap_or(&0);
                if in_d == 0 && out_d > 0 {
                    Some(point_ref)
                } else {
                    None
                }
            })
            .collect()
    }
}

fn order_route_segments(segments: Vec<ResolvedRouteSegment>) -> Vec<ResolvedRouteSegment> {
    let mut out_map: HashMap<ResolvedPoint, Vec<ResolvedRouteSegment>> = HashMap::new();
    let mut indegree: HashMap<ResolvedPoint, usize> = HashMap::new();

    for segment in segments {
        out_map.entry(segment.start.clone()).or_default().push(segment.clone());
        indegree.entry(segment.start.clone()).or_insert(0);
        indegree.entry(segment.end.clone()).and_modify(|v| *v += 1).or_insert(1);
    }

    for edges in out_map.values_mut() {
        edges.sort_by_key(|e| format!("{}", e.end));
    }

    let mut starts = indegree
        .iter()
        .filter_map(|(point, deg)| if *deg == 0 { Some(point.clone()) } else { None })
        .collect::<Vec<_>>();
    starts.sort_by_key(|p| format!("{p}"));

    let mut ordered = Vec::new();

    let walk_from = |start: ResolvedPoint,
                     out_map: &mut HashMap<ResolvedPoint, Vec<ResolvedRouteSegment>>,
                     ordered: &mut Vec<ResolvedRouteSegment>| {
        let mut current = start;
        loop {
            let next = out_map
                .get_mut(&current)
                .and_then(|edges| if edges.is_empty() { None } else { Some(edges.remove(0)) });
            if let Some(segment) = next {
                current = segment.end.clone();
                ordered.push(segment);
            } else {
                break;
            }
        }
    };

    for start in starts {
        walk_from(start, &mut out_map, &mut ordered);
    }

    loop {
        let mut keys = out_map
            .iter()
            .filter_map(|(k, v)| if v.is_empty() { None } else { Some(k.clone()) })
            .collect::<Vec<_>>();
        if keys.is_empty() {
            break;
        }
        keys.sort_by_key(|p| format!("{p}"));
        walk_from(keys.remove(0), &mut out_map, &mut ordered);
    }

    ordered
}

/// The segments of a route, in order along the route, from segments in any
/// order (those of an AIXM file, kept in a hash map) and in any direction:
/// each part of the route is walked from one of its ends (a point with a
/// single segment), and a segment is turned around when it is walked from its
/// end. A segment published twice (once in each direction) is kept once.
fn chain_route_segments(segments: Vec<ResolvedRouteSegment>) -> Vec<ResolvedRouteSegment> {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut edges: Vec<ResolvedRouteSegment> = Vec::new();
    for segment in segments {
        let (a, b) = (point_key(&segment.start), point_key(&segment.end));
        if segment.start == segment.end || !seen.insert(if a < b { (a, b) } else { (b, a) }) {
            continue;
        }
        edges.push(segment);
    }
    let mut incident: HashMap<ResolvedPoint, Vec<usize>> = HashMap::new();
    for (i, segment) in edges.iter().enumerate() {
        incident.entry(segment.start.clone()).or_default().push(i);
        incident.entry(segment.end.clone()).or_default().push(i);
    }
    // the ends first, then any point left (a loop), sorted for a stable result
    let mut starts: Vec<&ResolvedPoint> = incident.keys().collect();
    starts.sort_by_key(|p| (incident[*p].len() != 1, point_key(p)));

    let mut used = vec![false; edges.len()];
    let mut ordered = Vec::with_capacity(edges.len());
    for start in starts {
        let mut current = start.clone();
        while let Some(&e) = incident[&current].iter().find(|&&e| !used[e]) {
            used[e] = true;
            let mut segment = edges[e].clone();
            if segment.start != current {
                std::mem::swap(&mut segment.start, &mut segment.end);
            }
            current = segment.end.clone();
            ordered.push(segment);
        }
    }
    ordered
}

/// The identity of a point, as compared by `PartialEq`, for sorting.
fn point_key(p: &ResolvedPoint) -> String {
    match p {
        ResolvedPoint::AirportHeliport(a) => format!("A{}", a.identifier),
        ResolvedPoint::Navaid(n) => format!("N{}", n.identifier),
        ResolvedPoint::DesignatedPoint(d) => format!("D{}", d.identifier),
        ResolvedPoint::Coordinates { latitude, longitude } => format!("C{latitude},{longitude}"),
        ResolvedPoint::None => String::new(),
    }
}

/// The parts of a route designator, as in AIXM: `UM605` is prefix `U`,
/// letter `M`, number `605`; `A1B` is letter `A`, number `1`, multiple `B`.
fn route_parts(designator: &str) -> Route {
    let name = designator.trim().to_uppercase();
    let (name, multiple) = match name.chars().last() {
        Some(last) if last.is_alphabetic() && name.chars().any(|c| c.is_ascii_digit()) => {
            (name[..name.len() - 1].to_string(), Some(last.to_string()))
        }
        _ => (name.clone(), None),
    };
    let (prefix, rest) = if name.starts_with('U') && name.len() >= 3 && !name[1..2].chars().all(|c| c.is_ascii_digit())
    {
        (Some("U".to_string()), &name[1..])
    } else {
        (None, &name[..])
    };
    let letter = rest.chars().next().map(|c| c.to_string());
    let number = rest.get(1..).map(|n| n.to_string());
    Route {
        identifier: String::new(),
        prefix,
        second_letter: letter,
        number,
        multiple_identifier: multiple,
    }
}

const VALID_ROUTE_PREFIXES: [&str; 32] = [
    "UN", "UM", "UL", "UT", "UZ", "UY", "UP", "UA", "UB", "UG", "UH", "UJ", "UQ", "UR", "UV", "UW", "L", "A", "B", "G",
    "H", "J", "Q", "R", "T", "V", "W", "Y", "Z", "M", "N", "P",
];

/// The WGS84 ellipsoid.
static WGS84: Lazy<Ellipsoid> = Lazy::new(|| Ellipsoid::named("WGS84").unwrap());

/// A complete flight route decomposed into segments with geographic and altitude/speed constraints.
///
/// Represents a resolved or enriched route with waypoints and metadata about altitude and speed
/// restrictions at each segment. Routes are typically populated by resolving field15 routes through
/// the EUROCONTROL database.
///
/// # Fields
/// - `segments`: Ordered list of route segments from origin to destination
/// - `name`: Route identifier or description (e.g., "Q400 RCKT2 SOLEN")
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedRoute {
    pub segments: Vec<ResolvedRouteSegment>,
    pub name: String,
}

/// A single segment of a resolved route between two waypoints.
///
/// Each segment connects two navigation points and may include altitude and speed constraints
/// (e.g., "climb to FL350", "maintain 280 knots").
///
/// # Fields
/// - `start`: Origin point of this segment (airport, navaid, designated point, or coordinates)
/// - `end`: Destination point of this segment
/// - `name`: Optional identifier for the segment (e.g., "Q400", route number)
/// - `altitude`: Altitude constraint if specified in the procedure or route definition
/// - `speed`: Speed constraint if specified in the procedure or route definition
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedRouteSegment {
    pub start: ResolvedPoint,
    pub end: ResolvedPoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude: Option<Altitude>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
}

/// A resolved waypoint on a flight route, resolved to a specific geographic type.
///
/// Represents the result of looking up a point reference in the EUROCONTROL database.
/// A point can be an airport, navaid, designated point, or a latitude/longitude coordinate.
/// The `None` variant indicates the point could not be resolved.
///
/// # Variants
/// - `AirportHeliport`: Arrival/departure airport or aerodrome
/// - `Navaid`: Radio navigation aid (VOR, NDB, etc.)
/// - `DesignatedPoint`: Published waypoint or fix
/// - `Coordinates`: Raw latitude/longitude pair (typically for procedural segments)
/// - `None`: Point reference could not be resolved to a known location
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum ResolvedPoint {
    AirportHeliport(AirportHeliport),
    Navaid(Navaid),
    DesignatedPoint(DesignatedPoint),
    Coordinates { latitude: f64, longitude: f64 },
    None,
}

impl std::fmt::Display for ResolvedPoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolvedPoint::AirportHeliport(airport) => {
                write!(
                    f,
                    "AirportHeliport({}: {:.3},{:.3})",
                    airport.icao, airport.latitude, airport.longitude
                )
            }
            ResolvedPoint::Navaid(navaid) => write!(
                f,
                "Navaid({}: {:.3},{:.3})",
                navaid.name.as_ref().unwrap(),
                navaid.latitude,
                navaid.longitude
            ),
            ResolvedPoint::DesignatedPoint(dp) => write!(
                f,
                "DesignatedPoint({}: {:.3}, {:.3})",
                dp.designator, dp.latitude, dp.longitude
            ),
            ResolvedPoint::Coordinates { latitude, longitude } => {
                write!(f, "Coordinates(lat: {}, lon: {})", latitude, longitude)
            }
            ResolvedPoint::None => write!(f, "None"),
        }
    }
}

impl From<&ResolvedPoint> for Coor2D {
    fn from(val: &ResolvedPoint) -> Self {
        match val {
            ResolvedPoint::AirportHeliport(airport) => Coor2D::geo(airport.latitude, airport.longitude),
            ResolvedPoint::Navaid(navaid) => Coor2D::geo(navaid.latitude, navaid.longitude),
            ResolvedPoint::DesignatedPoint(dp) => Coor2D::geo(dp.latitude, dp.longitude),
            ResolvedPoint::Coordinates { latitude, longitude } => Coor2D::geo(*latitude, *longitude),
            ResolvedPoint::None => Coor2D::default(),
        }
    }
}

/// The position of a point, if it has one.
fn point_position(p: &ResolvedPoint) -> Option<(f64, f64)> {
    match p {
        ResolvedPoint::AirportHeliport(a) => Some((a.latitude, a.longitude)),
        ResolvedPoint::Navaid(n) => Some((n.latitude, n.longitude)),
        ResolvedPoint::DesignatedPoint(d) => Some((d.latitude, d.longitude)),
        ResolvedPoint::Coordinates { latitude, longitude } => Some((*latitude, *longitude)),
        ResolvedPoint::None => None,
    }
}

impl PartialEq for ResolvedPoint {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ResolvedPoint::AirportHeliport(a), ResolvedPoint::AirportHeliport(b)) => a.identifier == b.identifier,
            (ResolvedPoint::Navaid(a), ResolvedPoint::Navaid(b)) => a.identifier == b.identifier,
            (ResolvedPoint::DesignatedPoint(a), ResolvedPoint::DesignatedPoint(b)) => a.identifier == b.identifier,
            (
                ResolvedPoint::Coordinates {
                    latitude: a_lat,
                    longitude: a_lon,
                },
                ResolvedPoint::Coordinates {
                    latitude: b_lat,
                    longitude: b_lon,
                },
            ) => (a_lat - b_lat).abs() < f64::EPSILON && (a_lon - b_lon).abs() < f64::EPSILON,
            (ResolvedPoint::None, ResolvedPoint::None) => true,
            _ => false,
        }
    }
}

impl Eq for ResolvedPoint {}

// The hash trait implementation is needed for the DFS algorithm to reconstruct paths
impl Hash for ResolvedPoint {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            ResolvedPoint::AirportHeliport(airport) => {
                airport.identifier.hash(state);
            }
            ResolvedPoint::Navaid(navaid) => {
                navaid.identifier.hash(state);
            }
            ResolvedPoint::DesignatedPoint(dp) => {
                dp.identifier.hash(state);
            }
            ResolvedPoint::Coordinates { latitude, longitude } => {
                latitude.to_bits().hash(state);
                longitude.to_bits().hash(state);
            }
            ResolvedPoint::None => {
                0.hash(state);
            }
        }
    }
}

impl ResolvedPoint {
    /// Resolve a point from the database.
    pub fn from_db(point: &PointReference, db: &AirwayDatabase) -> Self {
        match point {
            PointReference::AirportHeliport(id) => {
                if let Some(airport) = db.airports.get(id) {
                    ResolvedPoint::AirportHeliport(airport.clone())
                } else {
                    ResolvedPoint::None
                }
            }
            PointReference::Navaid(id) => {
                if let Some(navaid) = db.navaids.get(id) {
                    ResolvedPoint::Navaid(navaid.clone())
                } else {
                    ResolvedPoint::None
                }
            }
            PointReference::DesignatedPoint(id) => {
                if let Some(dp) = db.designated_points.get(id) {
                    ResolvedPoint::DesignatedPoint(dp.clone())
                } else {
                    ResolvedPoint::None
                }
            }
            PointReference::None => ResolvedPoint::None,
        }
    }
    /// Resolve a point by its name from the database.
    pub fn lookup(name: &str, db: &AirwayDatabase) -> Vec<Self> {
        let candidates = db
            .navaids
            .values()
            .filter(|n| {
                n.name
                    .as_deref()
                    .is_some_and(|n_name| n_name.trim().eq_ignore_ascii_case(name))
            })
            .collect::<Vec<_>>();
        if !candidates.is_empty() {
            return candidates.iter().map(|n| ResolvedPoint::Navaid((*n).clone())).collect();
        }
        let candidates = db
            .designated_points
            .values()
            .filter(|dp| dp.designator.trim().eq_ignore_ascii_case(name))
            .collect::<Vec<_>>();
        if !candidates.is_empty() {
            return candidates
                .iter()
                .map(|dp| ResolvedPoint::DesignatedPoint((*dp).clone()))
                .collect();
        }
        vec![]
    }
}

impl ResolvedRouteSegment {
    /// Resolve a route segment from the database.
    pub fn from_db(segment: &RouteSegment, db: &AirwayDatabase) -> Self {
        ResolvedRouteSegment {
            start: ResolvedPoint::from_db(&segment.start, db),
            end: ResolvedPoint::from_db(&segment.end, db),
            name: None,
            altitude: None,
            speed: None,
        }
    }
}

impl ResolvedRoute {
    /// Resolve a route from the database.
    pub fn from_db(route: &Route, db: &AirwayDatabase) -> Self {
        let segments = db
            .route_segments
            .values()
            .filter(|segment| segment.route_formed.as_deref() == Some(&route.identifier))
            .map(|segment| ResolvedRouteSegment::from_db(segment, db))
            .collect::<Vec<_>>();
        ResolvedRoute {
            segments: chain_route_segments(segments),
            name: format!(
                "{}{}{}",
                route.prefix.as_deref().unwrap_or(""),
                route.second_letter.as_deref().unwrap_or(""),
                route.number.as_deref().unwrap_or("")
            ),
        }
    }

    /// Lookup routes by their name from the database.
    pub fn lookup(name: &str, db: &AirwayDatabase) -> Vec<Self> {
        if VALID_ROUTE_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
            // First decompose the name into its components
            // Another approach would be to make a single string match,
            // but this serves as sanity check as well.
            let last = name.chars().last().unwrap();
            let (name, multiple) = if last.is_alphabetic() {
                (&name[..name.len() - 1], Some(last.to_string()))
            } else {
                (name, None)
            };
            let (prefix, second_letter, number) = if name.starts_with('U') && name.len() >= 3 {
                (
                    Some("U".to_string()),
                    name.chars().nth(1).unwrap().to_string(),
                    name[2..].to_string(),
                )
            } else if name.len() >= 2 {
                (None, name.chars().next().unwrap().to_string(), name[1..].to_string())
            } else {
                (None, "".to_string(), "".to_string())
            };
            let candidates = db
                .routes
                .values()
                .filter(|route| {
                    route.prefix.as_deref() == prefix.as_deref()
                        && route.second_letter.as_deref() == Some(&second_letter)
                        && route.number.as_deref() == Some(&number)
                        && route.multiple_identifier.as_deref() == multiple.as_deref()
                })
                .collect::<Vec<_>>();
            // the routes of national sources (aiploader, FAA NASR) first: in
            // their countries, they are more precise than what other data
            // sets have of them (EUROCONTROL has parts of N147 in Uzbekistan)
            let national = |route: &&Route| {
                route.identifier.starts_with("aiploader/") || route.identifier.starts_with("faa_nasr/")
            };
            let (first, others): (Vec<&Route>, Vec<&Route>) = candidates.into_iter().partition(national);
            let first = first
                .iter()
                .map(|route| ResolvedRoute::from_db(route, db))
                .collect::<Vec<_>>();
            let others = others
                .iter()
                .map(|route| ResolvedRoute::from_db(route, db))
                .collect::<Vec<_>>();
            // a route published in parts, by two countries (N147 in
            // Uzbekistan to BORIS, then in Kazakhstan): its parts joined where
            // they share a point, those of national sources first
            let union = |routes: &[&ResolvedRoute]| ResolvedRoute {
                segments: routes.iter().flat_map(|r| r.segments.iter().cloned()).collect(),
                name: routes[0].name.clone(),
            };
            let mut routes: Vec<ResolvedRoute> = first.iter().chain(others.iter()).cloned().collect();
            if first.len() > 1 {
                routes.push(union(&first.iter().collect::<Vec<_>>()));
            }
            if !first.is_empty() && !others.is_empty() || others.len() > 1 {
                routes.push(union(&first.iter().chain(others.iter()).collect::<Vec<_>>()));
            }
            return routes;
        }
        vec![]
    }

    /// The point of the route at the position of another point (less than
    /// 200 metres away), if any.
    pub fn colocated(&self, point: &ResolvedPoint) -> Option<ResolvedPoint> {
        let (lat, lon) = point_position(point)?;
        self.segments
            .iter()
            .flat_map(|s| [&s.start, &s.end])
            .find(|p| point_position(p).is_some_and(|(la, lo)| haversine(lat, lon, la, lo) < 200.))
            .cloned()
    }

    /// Check if the route contains the specified point.
    pub fn contains(&self, point: &ResolvedPoint) -> bool {
        self.segments
            .iter()
            .any(|segment| &segment.start == point || &segment.end == point)
    }

    /// Find a sub-route between two points, if it exists.
    /// The implementation uses a depth-first search (DFS) algorithm to find a path
    /// between the start and end points within the route segments.
    pub fn between(&self, start: &ResolvedPoint, end: &ResolvedPoint) -> Option<ResolvedRoute> {
        // The nodes of the graph are positions: the points of a route joined
        // from several data sets (N147 of Uzbekistan, Kazakhstan and
        // EUROCONTROL) are the same where they are less than 200 m apart
        // (OTBOR of each data set, TRK and ELAHA).
        let mut nodes: Vec<(f64, f64)> = vec![];
        let find = |nodes: &[(f64, f64)], p: &ResolvedPoint| -> Option<usize> {
            let (lat, lon) = point_position(p)?;
            nodes.iter().position(|(la, lo)| haversine(lat, lon, *la, *lo) < 200.)
        };
        let mut graph: Vec<Vec<(usize, usize, bool)>> = vec![];
        for (i, segment) in self.segments.iter().enumerate() {
            let mut node = |p: &ResolvedPoint| -> Option<usize> {
                find(&nodes, p).or_else(|| {
                    nodes.push(point_position(p)?);
                    graph.push(vec![]);
                    Some(nodes.len() - 1)
                })
            };
            let (Some(a), Some(b)) = (node(&segment.start), node(&segment.end)) else {
                continue;
            };
            graph[a].push((b, i, true));
            graph[b].push((a, i, false));
        }
        let (start, end) = (find(&nodes, start)?, find(&nodes, end)?);

        // the shortest path, breadth first, each node once (a depth-first
        // search wanders along the parallel versions of the same segments)
        let mut previous: HashMap<usize, (usize, usize, bool)> = HashMap::new();
        let mut seen = vec![false; nodes.len()];
        let mut queue = std::collections::VecDeque::from([start]);
        seen[start] = true;
        while let Some(current) = queue.pop_front() {
            if current == end {
                let mut path = vec![];
                let mut node = current;
                while let Some((before, i, forward)) = previous.get(&node) {
                    path.push((*i, *forward));
                    node = *before;
                }
                path.reverse();
                return Some(self.build_route_from_path(path));
            }
            for (next, i, forward) in &graph[current] {
                if !seen[*next] {
                    seen[*next] = true;
                    previous.insert(*next, (current, *i, *forward));
                    queue.push_back(*next);
                }
            }
        }
        None
    }

    fn build_route_from_path(&self, path: Vec<(usize, bool)>) -> ResolvedRoute {
        let mut segments = Vec::new();

        for (segment_idx, is_forward) in path {
            let segment = &self.segments[segment_idx];
            if is_forward {
                segments.push(segment.clone());
            } else {
                // Reverse the segment
                segments.push(ResolvedRouteSegment {
                    start: segment.end.clone(),
                    end: segment.start.clone(),
                    name: Some(self.name.clone()),
                    altitude: segment.altitude.clone(),
                    speed: segment.speed.clone(),
                });
            }
        }

        ResolvedRoute {
            segments,
            name: self.name.clone(),
        }
    }
}

#[derive(Debug)]
enum EnrichedCandidates {
    Point((Vec<ResolvedPoint>, Option<Altitude>, Option<Speed>)),
    PointCoords((ResolvedPoint, Option<Altitude>, Option<Speed>)),
    Airway((Vec<ResolvedRoute>, String, Option<Altitude>, Option<Speed>)),
    Direct(),
}

impl AirwayDatabase {
    /// Enrich a sequence of Field15Elements into resolved route segments.
    /// A resolved route segment consists of start and end points,
    /// along with optional altitude and speed constraints.
    /// All points and airways are resolved against the database.
    pub fn enrich_route(&self, elements: Vec<Field15Element>) -> Vec<ResolvedRouteSegment> {
        self.enrich_route_with_airports(elements, None, None)
    }

    /// Enrich a sequence of Field15Elements into resolved route segments, as
    /// [`enrich_route`](Self::enrich_route), with the departure and arrival
    /// airports (ICAO codes) to select the SID and STAR procedures: the same
    /// designator may be published for several airports. A procedure not
    /// published for the given airport is looked for at any airport.
    pub fn enrich_route_with_airports(
        &self,
        elements: Vec<Field15Element>,
        origin: Option<&str>,
        destination: Option<&str>,
    ) -> Vec<ResolvedRouteSegment> {
        let mut altitude = None;
        let mut speed = None;

        // First, resolve all candidates
        let mut resolved: Vec<EnrichedCandidates> = Vec::new();
        for element in &elements {
            match element {
                Field15Element::Modifier(m) => {
                    let Modifier {
                        speed: s, altitude: a, ..
                    } = m;
                    altitude = a.clone();
                    speed = s.clone();
                }
                Field15Element::Point(Point::Waypoint(name)) => {
                    let lookup = ResolvedPoint::lookup(name, self);
                    if lookup.is_empty() {
                        tracing::warn!("No point found for identifier '{}'", name);
                    }
                    resolved.push(EnrichedCandidates::Point((
                        ResolvedPoint::lookup(name, self),
                        altitude.clone(),
                        speed.clone(),
                    )));
                }
                Field15Element::Point(Point::Coordinates((lat, lon))) => {
                    resolved.push(EnrichedCandidates::PointCoords((
                        ResolvedPoint::Coordinates {
                            latitude: *lat,
                            longitude: *lon,
                        },
                        altitude.clone(),
                        speed.clone(),
                    )));
                }
                Field15Element::Connector(Connector::Airway(name)) => {
                    let lookup = ResolvedRoute::lookup(name, self);
                    if lookup.is_empty() {
                        tracing::warn!("No airway found for identifier '{}'", name);
                        resolved.push(EnrichedCandidates::Direct());
                    } else {
                        resolved.push(EnrichedCandidates::Airway((
                            lookup,
                            name.to_string(),
                            altitude.clone(),
                            speed.clone(),
                        )));
                    }
                }
                Field15Element::Connector(Connector::Sid(name)) => {
                    let mut lookup = self.resolve_sid_routes_at(name, origin);
                    if lookup.is_empty() && origin.is_some() {
                        tracing::warn!("No SID '{}' found at {:?}, looking at any airport", name, origin);
                        lookup = self.resolve_sid_routes(name);
                    }
                    if lookup.is_empty() {
                        tracing::warn!("No SID found for identifier '{}'", name);
                        resolved.push(EnrichedCandidates::Direct());
                    } else {
                        resolved.push(EnrichedCandidates::Airway((
                            lookup,
                            name.to_string(),
                            altitude.clone(),
                            speed.clone(),
                        )));
                    }
                }
                Field15Element::Connector(Connector::Star(name)) => {
                    let mut lookup = self.resolve_star_routes_at(name, destination);
                    if lookup.is_empty() && destination.is_some() {
                        tracing::warn!("No STAR '{}' found at {:?}, looking at any airport", name, destination);
                        lookup = self.resolve_star_routes(name);
                    }
                    if lookup.is_empty() {
                        tracing::warn!("No STAR found for identifier '{}'", name);
                        resolved.push(EnrichedCandidates::Direct());
                    } else {
                        resolved.push(EnrichedCandidates::Airway((
                            lookup,
                            name.to_string(),
                            altitude.clone(),
                            speed.clone(),
                        )));
                    }
                }
                Field15Element::Connector(Connector::Direct) => {
                    resolved.push(EnrichedCandidates::Direct());
                }
                Field15Element::Connector(Connector::Nat(_)) | Field15Element::Connector(Connector::Pts(_)) => {
                    // NAT and PTS are not handled yet
                    resolved.push(EnrichedCandidates::Direct());
                }
                _ => {}
            }
        }

        // 0. A point not on an adjacent airway, but at the position of one of
        // its points, may be that point: TRK (Turkistan DVOR/DME) is ELAHA
        // on Z621 in Kazakhstan, while EUROCONTROL has N147 to TRK. The
        // points of the airway at the same position are added to the
        // candidates, which the next steps select.
        for i in 0..resolved.len() {
            let (before_i, i_and_after) = &mut resolved.split_at_mut(i);
            if let (EnrichedCandidates::Point((points, _, _)), after_i) = i_and_after.split_first_mut().unwrap() {
                let mut sides: Vec<&Vec<ResolvedRoute>> = vec![];
                if let Some(EnrichedCandidates::Airway((r, _, _, _))) = before_i.last() {
                    sides.push(r);
                }
                if let Some(EnrichedCandidates::Airway((r, _, _, _))) = after_i.first() {
                    sides.push(r);
                }
                let mut added: Vec<ResolvedPoint> = vec![];
                for routes in sides {
                    if routes.is_empty() || points.iter().any(|p| routes.iter().any(|r| r.contains(p))) {
                        continue;
                    }
                    for p in points.iter() {
                        if let Some(c) = routes.iter().find_map(|r| r.colocated(p)) {
                            if !points.contains(&c) && !added.contains(&c) {
                                added.push(c);
                            }
                        }
                    }
                }
                points.extend(added);
            }
        }

        // 1. For each candidate airway, retain only those that contain both the previous and next point.
        for i in 1..resolved.len().saturating_sub(1) {
            let (before_i, i_and_after) = &mut resolved.split_at_mut(i);
            if let (EnrichedCandidates::Airway((routes, _, _, _)), after_i) = i_and_after.split_first_mut().unwrap() {
                tracing::debug!("Filtering airway candidates: {:?}", routes);
                if let Some(EnrichedCandidates::Point((points, _, _))) = before_i.last() {
                    routes.retain(|r| points.iter().any(|p| r.contains(p)));
                    tracing::debug!("Filtering airway candidates with point {:?}: {:?}", points, routes);
                }
                if let Some(EnrichedCandidates::Point((points, _, _))) = after_i.first() {
                    routes.retain(|r| points.iter().any(|p| r.contains(p)));
                    tracing::debug!("Filtering airway candidates with point {:?}: {:?}", points, routes);
                }
            }
        }

        // 2. Transform now empty airway candidates to Direct
        for candidate in resolved.iter_mut() {
            if let EnrichedCandidates::Airway((routes, name, _, _)) = candidate {
                if routes.is_empty() {
                    tracing::warn!("No valid airway remaining for '{}'", name);
                    *candidate = EnrichedCandidates::Direct();
                }
            }
        }

        // 3. For each point, retain only those that are present in the adjacent airway segments.
        for i in 0..resolved.len() {
            let (before_i, i_and_after) = &mut resolved.split_at_mut(i);
            if let (EnrichedCandidates::Point((points, _, _)), after_i) = i_and_after.split_first_mut().unwrap() {
                tracing::debug!("Filtering point candidates: {:?}", points);
                if let Some(EnrichedCandidates::Airway((routes, _, _, _))) = before_i.last() {
                    points.retain(|p| routes.iter().any(|r| r.contains(p)));
                    tracing::debug!("Filtering point candidates with airway {:?}: {:?}", routes, points);
                }
                if let Some(EnrichedCandidates::Airway((routes, _, _, _))) = after_i.first() {
                    points.retain(|p| routes.iter().any(|r| r.contains(p)));
                    tracing::debug!("Filtering point candidates with airway {:?}: {:?}", routes, points);
                }
            }
        }

        // 4. Trim airways to the segments between the before and after points.
        for i in 1..resolved.len().saturating_sub(1) {
            let (before_i, i_and_after) = &mut resolved.split_at_mut(i);
            if let (EnrichedCandidates::Airway((routes, _, _, _)), after_i) = i_and_after.split_first_mut().unwrap() {
                if let Some(EnrichedCandidates::Point((before, _, _))) = before_i.last() {
                    if let Some(EnrichedCandidates::Point((after, _, _))) = after_i.first() {
                        // the first pair of candidate points a route goes
                        // through; the routes going through none are left out
                        // when another one does
                        let trimmed: Vec<Option<ResolvedRoute>> = routes
                            .iter()
                            .map(|route| {
                                before
                                    .iter()
                                    .flat_map(|b| after.iter().map(move |a| (b, a)))
                                    .find_map(|(b, a)| route.between(b, a))
                            })
                            .collect();
                        if trimmed.iter().any(Option::is_some) {
                            *routes = trimmed.into_iter().flatten().collect();
                            tracing::debug!("Trimmed airways: {:?}", routes);
                        }
                    }
                }
            }
        }

        // 5. Replace empty routes with Direct
        for candidate in resolved.iter_mut() {
            if let EnrichedCandidates::Airway((routes, name, _, _)) = candidate {
                if routes.iter().all(|r| r.segments.is_empty()) {
                    tracing::warn!("No valid segments remaining for airway '{}'", name);
                    *candidate = EnrichedCandidates::Direct();
                }
            }
        }

        // 6. Break the tie for remaining multiple candidate points
        let mut last_known: Option<ResolvedPoint> = None;

        for i in 0..resolved.len() {
            if let EnrichedCandidates::Point((points, _, _)) = &resolved[i] {
                if points.len() > 1 {
                    // Find the next definitive point ahead
                    let mut next_definitive: Option<&ResolvedPoint> = None;
                    for candidate in resolved[i..].iter() {
                        match candidate {
                            EnrichedCandidates::Point((pts, _, _)) if pts.len() == 1 => {
                                next_definitive = pts.first();
                                break;
                            }
                            EnrichedCandidates::PointCoords((pt, _, _)) => {
                                next_definitive = Some(pt);
                                break;
                            }
                            _ => {}
                        }
                    }

                    match (&last_known, next_definitive) {
                        (None, None) => {
                            tracing::warn!("Cannot disambiguate point {:?}: no reference points available", points);
                        }
                        (None, Some(_)) => {
                            tracing::info!("Disambiguating point {:?} using only next definitive point", points);
                        }
                        (Some(a), None) => {
                            tracing::info!("Disambiguating point {:?} using only last known point", points);

                            // Only last known point is available, pick the closest candidate
                            let mut best_idx = 0;
                            let mut best_distance = f64::INFINITY;

                            for (idx, candidate) in points.iter().enumerate() {
                                let distance =
                                    WGS84.distance(&Into::<Coor2D>::into(a), &Into::<Coor2D>::into(candidate));
                                if distance < best_distance {
                                    best_distance = distance;
                                    best_idx = idx;
                                }
                            }

                            // Keep only the best candidate
                            if let EnrichedCandidates::Point((points, _, _)) = &mut resolved[i] {
                                let best = points[best_idx].clone();
                                points.clear();
                                points.push(best);
                            }
                        }
                        (Some(a), Some(b)) => {
                            tracing::info!("Disambiguating point {:?} using both reference points", points);

                            let mut best_idx = 0;
                            let mut best_score = f64::INFINITY;

                            for (idx, candidate) in points.iter().enumerate() {
                                tracing::info!("Scoring candidate {}: {} ({}-{})", idx, candidate, a, b);
                                let score = score_hybrid(&a.into(), &b.into(), &candidate.into());
                                if score < best_score {
                                    best_score = score;
                                    best_idx = idx;
                                }
                            }

                            // Keep only the best candidate
                            if let EnrichedCandidates::Point((points, _, _)) = &mut resolved[i] {
                                let best = points[best_idx].clone();
                                points.clear();
                                points.push(best);
                            }
                        }
                    }
                }

                // Update last_known point
                if let EnrichedCandidates::Point((pts, _, _)) = &resolved[i] {
                    if let Some(pt) = pts.first() {
                        last_known = Some(pt.clone());
                    }
                }
            } else if let EnrichedCandidates::PointCoords((pt, _, _)) = &resolved[i] {
                last_known = Some(pt.clone());
            }
        }

        // 7. Build the final sequence of resolved route segments.
        let mut segments = Vec::new();
        let mut previous_point: Option<ResolvedPoint> = None;

        for enriched in resolved {
            match enriched {
                EnrichedCandidates::Point((points, alt, spd)) => {
                    if let Some(point) = points.first() {
                        if let Some(prev) = &previous_point {
                            if prev == point {
                                continue;
                            }
                            segments.push(ResolvedRouteSegment {
                                start: prev.clone(),
                                end: point.clone(),
                                name: None,
                                altitude: alt,
                                speed: spd,
                            });
                        }
                        previous_point = Some(point.clone());
                    }
                }
                EnrichedCandidates::PointCoords((point, alt, spd)) => {
                    if let Some(prev) = previous_point {
                        segments.push(ResolvedRouteSegment {
                            start: prev,
                            end: point.clone(),
                            name: None,
                            altitude: alt,
                            speed: spd,
                        });
                    }
                    previous_point = Some(point.clone());
                }
                EnrichedCandidates::Airway((routes, name, alt, spd)) => {
                    if let Some(route) = routes.first() {
                        for segment in &route.segments {
                            segments.push(ResolvedRouteSegment {
                                start: segment.start.clone(),
                                end: segment.end.clone(),
                                name: Some(name.clone()),
                                altitude: alt.clone(),
                                speed: spd.clone(),
                            });
                        }
                        previous_point = Some(route.segments.last().unwrap().end.clone());
                    }
                }
                EnrichedCandidates::Direct() => {
                    // Direct segments are handled by just carrying forward the previous point
                }
            }
        }
        segments
    }
}

fn score_hybrid(a: &Coor2D, b: &Coor2D, x: &Coor2D) -> f64 {
    // Ideally gap_ration is close to 1.0 and the bearing difference close to 0.0
    let ab = WGS84.geodesic_inv(a, b).to_degrees();
    let ax = WGS84.geodesic_inv(a, x).to_degrees();
    let xb = WGS84.geodesic_inv(x, b).to_degrees();

    // Think about triangular inequality, we want x to be "between" a and b
    let gap_ratio = (ax[2] + xb[2]) / ab[2].max(1e-9);

    let delta_a = (ax[0] - ab[0]).abs().min(360.0 - (ax[0] - ab[0]).abs());
    let delta_b = (xb[0] - ab[0]).abs().min(360.0 - (xb[0] - ab[0]).abs());
    let bearing_diff = (delta_a + delta_b) / 2.0; // Normalize to [0,1]

    tracing::info!(
        "Scoring point: {} = {} + {}; bearing_diff = {:.3}, gap_ratio = {:.3}",
        ab[2],
        ax[2],
        xb[2],
        bearing_diff,
        gap_ratio
    );
    // Combine the two metrics into a score
    bearing_diff / 180. + (gap_ratio - 1.0).max(0.)
}

/// Great-circle distance in metres between two positions in degrees.
fn haversine(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (phi1, phi2) = (lat1.to_radians(), lat2.to_radians());
    let dphi = phi2 - phi1;
    let dlambda = (lon2 - lon1).to_radians();
    let a = (dphi / 2.).sin().powi(2) + phi1.cos() * phi2.cos() * (dlambda / 2.).sin().powi(2);
    2. * 6_371_008.8 * a.sqrt().asin()
}

#[cfg(test)]
mod chain_tests {
    use super::*;
    use crate::data::core::aixm::designated_point::DesignatedPoint;

    fn point(code: &str) -> ResolvedPoint {
        ResolvedPoint::DesignatedPoint(DesignatedPoint {
            identifier: code.to_string(),
            designator: code.to_string(),
            ..Default::default()
        })
    }

    fn segment(a: &str, b: &str) -> ResolvedRouteSegment {
        ResolvedRouteSegment {
            start: point(a),
            end: point(b),
            name: None,
            altitude: None,
            speed: None,
        }
    }

    fn codes(segments: &[ResolvedRouteSegment]) -> Vec<String> {
        let mut out = vec![point_key(&segments[0].start)[1..].to_string()];
        for s in segments {
            assert_eq!(point_key(&s.start)[1..], out.last().unwrap()[..]);
            out.push(point_key(&s.end)[1..].to_string());
        }
        out
    }

    #[test]
    fn segments_in_any_order_and_direction() {
        // C-B is turned around, D-C is published in both directions
        let segments = vec![
            segment("D", "E"),
            segment("C", "B"),
            segment("A", "B"),
            segment("C", "D"),
            segment("D", "C"),
        ];
        assert_eq!(codes(&chain_route_segments(segments)), ["A", "B", "C", "D", "E"]);
    }
}
