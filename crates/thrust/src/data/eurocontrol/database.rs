//! EUROCONTROL airway database handling.
//!
//! This module provides functionality to load and query an airway database

use std::hash::Hash;
use std::{
    collections::{HashMap, HashSet},
    path,
    sync::Arc,
};

use geodesy::prelude::*;
use once_cell::sync::Lazy;
use serde::Serialize;

use crate::data::core::aixm51::terminal_leg::LegAttributes;
use crate::data::core::aixm51::{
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
use crate::data::procedures::{
    fill_database_designators, join_legs, resolve_procedures, select_procedures, Constraint, ProcedureLeg,
    ProcedureQuery, ProcedureRecord, SID, STAR,
};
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
    /// The SIDs and STARs, in the order they were added
    procedures: Vec<DbProcedure>,
    /// The source of last resort of the features of a route found nowhere
    /// else (see [`Self::complete_route`])
    fallback: Option<Arc<dyn RouteFallback>>,
    /// The features of routes already asked for to the fallback
    asked: HashSet<String>,
}

/// The features of a route which a database does not have: points,
/// airways, and SIDs and STARs (designator, airport if known).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unresolved {
    pub points: Vec<String>,
    pub airways: Vec<String>,
    pub sids: Vec<(String, Option<String>)>,
    pub stars: Vec<(String, Option<String>)>,
}

impl Unresolved {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.airways.is_empty() && self.sids.is_empty() && self.stars.is_empty()
    }
}

/// A source of last resort for the routes of field 15 (the navigation data
/// of X-Plane): asked only for the features a database does not have, it
/// gives a small database of them, merged into the database.
pub trait RouteFallback: std::fmt::Debug + Send + Sync {
    /// A database of the features asked for (those it has).
    fn database(&self, unresolved: &Unresolved) -> Result<AirwayDatabase, ThrustError>;
    /// The number of times it was asked, and whether its data were read.
    fn stats(&self) -> (usize, bool);
}

/// A procedure of the database: its record (with the names and positions
/// of its points), the id of its airport, and the point of each leg.
#[derive(Debug, Clone)]
struct DbProcedure {
    record: ProcedureRecord,
    airport: Option<String>,
    fixes: Vec<Option<PointReference>>,
}

/// The airport, start point, end point and attributes of the legs of an
/// AIXM procedure.
type AixmLegs = Vec<(PointReference, PointReference, LegAttributes)>;

/// The points of the legs of an AIXM procedure, in the order of flight, from
/// legs in any order (they form a graph): each point with the attributes of
/// the leg ending there (none for the first point). The walks start from
/// the points no leg ends at (the airport of a SID, the first point of a
/// STAR); a procedure with branches is walked one branch after the other.
fn order_aixm_legs(legs: AixmLegs) -> Vec<(PointReference, Option<LegAttributes>)> {
    let mut outgoing: HashMap<PointReference, Vec<usize>> = HashMap::new();
    let mut incoming: HashMap<PointReference, usize> = HashMap::new();
    for (i, (start, end, _)) in legs.iter().enumerate() {
        outgoing.entry(start.clone()).or_default().push(i);
        *incoming.entry(end.clone()).or_default() += 1;
    }
    let mut starts: Vec<&PointReference> = outgoing.keys().filter(|p| !incoming.contains_key(*p)).collect();
    starts.sort_by_key(|p| (!p.is_airport_heliport(), p.name()));
    let mut used = vec![false; legs.len()];
    let mut out: Vec<(PointReference, Option<LegAttributes>)> = vec![];
    let walk =
        |start: &PointReference, used: &mut Vec<bool>, out: &mut Vec<(PointReference, Option<LegAttributes>)>| {
            let mut current = start.clone();
            while let Some(&i) = outgoing.get(&current).and_then(|e| e.iter().find(|&&i| !used[i])) {
                used[i] = true;
                if out.last().map(|(p, _)| p) != Some(&current) {
                    out.push((current.clone(), None));
                }
                let (_, end, attributes) = &legs[i];
                out.push((end.clone(), Some(attributes.clone())));
                current = end.clone();
            }
        };
    for start in starts {
        walk(start, &mut used, &mut out);
    }
    // what is left: loops
    for i in 0..legs.len() {
        if !used[i] {
            let start = legs[i].0.clone();
            walk(&start, &mut used, &mut out);
        }
    }
    out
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
        AirwayDatabase {
            airports: parse_features(source)?,
            navaids: parse_features(source)?,
            designated_points: parse_features(source)?,
            route_segments: parse_features(source)?,
            routes: parse_features(source)?,
            ..Default::default()
        }
        .with_aixm_procedures(source)
    }

    /// The SIDs and STARs of an AIXM source, with their legs (the points
    /// they refer to read, not the routes).
    pub fn procedures_of(source: &dyn AixmSource) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let database = AirwayDatabase {
            airports: parse_features(source)?,
            navaids: parse_features(source)?,
            designated_points: parse_features(source)?,
            ..Default::default()
        }
        .with_aixm_procedures(source)?;
        Ok(database.procedure_records())
    }

    /// The SIDs and STARs of an AIXM source (with their legs), if it has any.
    fn with_aixm_procedures(mut self, source: &dyn AixmSource) -> Result<Self, ThrustError> {
        let sids: HashMap<String, StandardInstrumentDeparture> = parse_optional_features(source)?;
        let stars: HashMap<String, StandardInstrumentArrival> = parse_optional_features(source)?;
        if sids.is_empty() && stars.is_empty() {
            return Ok(self);
        }
        let departure_legs: HashMap<String, DepartureLeg> = parse_optional_features(source)?;
        let arrival_legs: HashMap<String, ArrivalLeg> = parse_optional_features(source)?;
        let mut legs: HashMap<String, AixmLegs> = HashMap::new();
        for leg in departure_legs.into_values() {
            if let Some(id) = leg.departure {
                legs.entry(id).or_default().push((leg.start, leg.end, leg.attributes));
            }
        }
        for leg in arrival_legs.into_values() {
            if let Some(id) = leg.arrival {
                legs.entry(id).or_default().push((leg.start, leg.end, leg.attributes));
            }
        }
        let mut procedures: Vec<(&str, &str, bool, &Option<String>)> = sids
            .values()
            .map(|p| (p.designator.as_str(), p.identifier.as_str(), true, &p.airport_heliport))
            .chain(
                stars
                    .values()
                    .map(|p| (p.designator.as_str(), p.identifier.as_str(), false, &p.airport_heliport)),
            )
            .collect();
        procedures.sort();
        for (designator, id, departure, airport) in procedures {
            let Some(legs) = legs.remove(id) else { continue };
            let ordered = order_aixm_legs(legs);
            let mut fixes = vec![];
            let mut record_legs = vec![];
            for (i, (point, attributes)) in ordered.into_iter().enumerate() {
                let attributes = attributes.unwrap_or_default();
                fn limit<'a>(value: &'a Option<String>, uom: &'a Option<String>) -> Option<(&'a str, Option<&'a str>)> {
                    value.as_deref().map(|v| (v, uom.as_deref()))
                }
                record_legs.push(ProcedureLeg {
                    sequence: i as u32 + 1,
                    path_terminator: attributes.path_terminator.clone(),
                    altitude: Constraint::from_limits(
                        limit(&attributes.lower_limit, &attributes.lower_limit_uom),
                        limit(&attributes.upper_limit, &attributes.upper_limit_uom),
                        attributes.altitude_interpretation.as_deref(),
                    ),
                    speed: attributes.speed_limit.map(|v| {
                        Constraint::from_speed(
                            v,
                            attributes.speed_limit_uom.as_deref(),
                            attributes.speed_interpretation.as_deref(),
                        )
                    }),
                    course: attributes.course,
                    turn: attributes
                        .turn_direction
                        .as_deref()
                        .and_then(|t| t.chars().next())
                        .filter(|c| *c == 'L' || *c == 'R')
                        .map(String::from),
                    ..Default::default()
                });
                fixes.push(Some(point));
            }
            let record = ProcedureRecord {
                kind: if departure { SID } else { STAR }.to_string(),
                designator: designator.trim().to_string(),
                source: source.label().to_string(),
                legs: record_legs,
                ..Default::default()
            };
            self.add_procedure(id, record, airport.clone(), fixes);
        }
        self.fill_database_designators();
        Ok(self)
    }

    /// Add the features of another database: another AIXM data set, such as
    /// the AIP data set of China next to EUROCONTROL's. A point of `other`
    /// (designated point, navaid, airport) with the name of a point already
    /// here, less than [`SAME_POINT`](Self::SAME_POINT) metres away, is taken
    /// as that point, so that the airways of both data sets meet there.
    pub fn merge(&mut self, mut other: AirwayDatabase) {
        if self.fallback.is_none() {
            self.fallback = other.fallback.take();
        }
        // nothing else to add (the database of a fallback alone)
        if other.airports.is_empty()
            && other.navaids.is_empty()
            && other.designated_points.is_empty()
            && other.route_segments.is_empty()
            && other.procedures.is_empty()
        {
            return;
        }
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
        for mut procedure in other.procedures {
            procedure.airport = airport(procedure.airport);
            procedure.fixes = procedure.fixes.into_iter().map(|f| f.map(point)).collect();
            self.procedures.push(procedure);
        }
        self.fill_database_designators();
    }

    /// Set the source of last resort of the features of the routes (see
    /// [`Self::complete_route`]).
    pub fn set_fallback(&mut self, fallback: Arc<dyn RouteFallback>) {
        self.fallback = Some(fallback);
    }

    /// The source of last resort, if any.
    pub fn fallback(&self) -> Option<&Arc<dyn RouteFallback>> {
        self.fallback.as_ref()
    }

    /// The features of a route the database does not have: the points and
    /// airways of no name here, the SIDs (STARs) of no designator at the
    /// departure (arrival) airport, or anywhere without airport.
    pub fn unresolved(&self, elements: &[Field15Element], origin: &Endpoint, destination: &Endpoint) -> Unresolved {
        let mut out = Unresolved::default();
        let procedure = |kind: &str, name: &str, at: &Endpoint| {
            let query = ProcedureQuery {
                designator: name,
                kind: Some(kind),
                airport: at.airport,
                ..Default::default()
            };
            let records: Vec<&ProcedureRecord> = self.procedures.iter().map(|p| &p.record).collect();
            select_procedures(&records, &query, false).is_empty()
        };
        for element in elements {
            match element {
                Field15Element::Point(Point::Waypoint(name))
                    if ResolvedPoint::lookup(name, self).is_empty() && !out.points.contains(name) =>
                {
                    out.points.push(name.clone());
                }
                Field15Element::Connector(Connector::Airway(name))
                    if ResolvedRoute::lookup(name, self).is_empty() && !out.airways.contains(name) =>
                {
                    out.airways.push(name.clone());
                }
                Field15Element::Connector(Connector::Sid(name)) if procedure(SID, name, origin) => {
                    out.sids.push((name.clone(), origin.airport.map(str::to_uppercase)));
                }
                Field15Element::Connector(Connector::Star(name)) if procedure(STAR, name, destination) => {
                    out.stars
                        .push((name.clone(), destination.airport.map(str::to_uppercase)));
                }
                _ => {}
            }
        }
        out
    }

    /// Complete the database with the features of a route it does not have
    /// (see [`Self::unresolved`]) from its source of last resort, if any:
    /// only those not asked for yet; nothing is read when the database has
    /// all of them. Returns whether the fallback was asked.
    pub fn complete_route(
        &mut self,
        elements: &[Field15Element],
        origin: &Endpoint,
        destination: &Endpoint,
    ) -> Result<bool, ThrustError> {
        let Some(fallback) = self.fallback.clone() else {
            return Ok(false);
        };
        let mut unresolved = self.unresolved(elements, origin, destination);
        let asked = &mut self.asked;
        unresolved.points.retain(|p| asked.insert(format!("point {p}")));
        unresolved.airways.retain(|a| asked.insert(format!("airway {a}")));
        unresolved
            .sids
            .retain(|(s, a)| asked.insert(format!("SID {s} {}", a.as_deref().unwrap_or(""))));
        unresolved
            .stars
            .retain(|(s, a)| asked.insert(format!("STAR {s} {}", a.as_deref().unwrap_or(""))));
        if unresolved.is_empty() {
            return Ok(false);
        }
        let found = fallback.database(&unresolved)?;
        self.merge(found);
        Ok(true)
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

    /// The name, kind (`fix`, `navaid`, `airport`) and position of a point.
    fn point_info(&self, point: &PointReference) -> Option<(String, &'static str, f64, f64)> {
        match point {
            PointReference::DesignatedPoint(id) => self
                .designated_points
                .get(id)
                .map(|p| (p.designator.trim().to_string(), "fix", p.latitude, p.longitude)),
            PointReference::Navaid(id) => self.navaids.get(id).map(|n| {
                (
                    n.name.clone().unwrap_or_default().trim().to_string(),
                    "navaid",
                    n.latitude,
                    n.longitude,
                )
            }),
            PointReference::AirportHeliport(id) => self
                .airports
                .get(id)
                .map(|a| (a.icao.trim().to_string(), "airport", a.latitude, a.longitude)),
            PointReference::None => None,
        }
    }

    /// Add a SID or a STAR (or one of its transitions): its record, the id
    /// of its airport in the database, and the point of each of its legs
    /// (none for a leg ending at an altitude). The airport (ICAO code) and
    /// the names and positions of the points of the record are set from the
    /// database.
    pub fn add_procedure(
        &mut self,
        id: &str,
        mut record: ProcedureRecord,
        airport: Option<String>,
        fixes: Vec<Option<PointReference>>,
    ) {
        let _ = id;
        if let Some(icao) = airport
            .as_ref()
            .and_then(|a| self.airports.get(a))
            .map(|a| a.icao.trim().to_uppercase())
        {
            record.airport = Some(icao);
        }
        for (leg, fix) in record.legs.iter_mut().zip(&fixes) {
            if let Some((name, kind, latitude, longitude)) = fix.as_ref().and_then(|f| self.point_info(f)) {
                leg.fix = Some(name);
                leg.fix_kind = Some(kind.to_string());
                leg.latitude = Some(latitude);
                leg.longitude = Some(longitude);
            }
        }
        self.procedures.push(DbProcedure { record, airport, fixes });
    }

    /// Set the designators of the navigation databases of the procedures
    /// which do not have one (see [`fill_database_designators`]), once all
    /// the procedures are added.
    pub fn fill_database_designators(&mut self) {
        fill_database_designators(self.procedures.iter_mut().map(|p| &mut p.record));
    }

    /// The procedures (SIDs and STARs, the transitions apart).
    pub fn procedure_records(&self) -> Vec<ProcedureRecord> {
        self.procedures.iter().map(|p| p.record.clone()).collect()
    }

    /// The procedures of a query (see [`resolve_procedures`]).
    pub fn procedures(&self, query: &ProcedureQuery) -> Vec<ProcedureRecord> {
        resolve_procedures(&self.procedure_records(), query)
    }

    /// The procedures of a query as routes (the points of their legs), for
    /// the routes in field 15; with `all_transitions`, also each procedure
    /// joined with each of its transitions.
    pub fn procedure_routes(&self, query: &ProcedureQuery, all_transitions: bool) -> Vec<ResolvedRoute> {
        let records: Vec<&ProcedureRecord> = self.procedures.iter().map(|p| &p.record).collect();
        let legs = |i: usize| -> Vec<(usize, usize)> { (0..self.procedures[i].fixes.len()).map(|j| (i, j)).collect() };
        let same = |a: &(usize, usize), b: &(usize, usize)| {
            let (p, q) = (&self.procedures[a.0], &self.procedures[b.0]);
            p.fixes[a.1].is_some() && p.fixes[a.1] == q.fixes[b.1]
                || p.record.legs[a.1].fix.is_some()
                    && p.record.legs[a.1].fix == q.record.legs[b.1].fix
                    && p.record.legs[a.1].position().is_some()
                    && p.record.legs[a.1].position() == q.record.legs[b.1].position()
        };
        select_procedures(&records, query, all_transitions)
            .into_iter()
            .filter_map(|selection| {
                let (sid, name) = {
                    let r = records[selection.body.or(selection.transition)?];
                    (r.is_sid(), r.designator.clone())
                };
                let path = match (selection.body, selection.transition) {
                    (Some(b), Some(t)) => join_legs(sid, &legs(b), &legs(t), same),
                    (Some(i), None) | (None, Some(i)) => legs(i),
                    (None, None) => return None,
                };
                let mut points: Vec<ResolvedPoint> = vec![];
                // a SID starting with legs ending at an altitude (`CA`): from
                // the airport
                if let Some(&(i, j)) = path.first().filter(|_| sid) {
                    if self.procedures[i].fixes[j].is_none() {
                        if let Some(airport) = &self.procedures[i].airport {
                            let point = ResolvedPoint::from_db(&PointReference::AirportHeliport(airport.clone()), self);
                            if !matches!(point, ResolvedPoint::None) {
                                points.push(point);
                            }
                        }
                    }
                }
                for (i, j) in path {
                    let Some(fix) = &self.procedures[i].fixes[j] else {
                        continue;
                    };
                    let point = ResolvedPoint::from_db(fix, self);
                    if !matches!(point, ResolvedPoint::None) && points.last() != Some(&point) {
                        points.push(point);
                    }
                }
                let segments: Vec<ResolvedRouteSegment> = points
                    .windows(2)
                    .map(|pair| ResolvedRouteSegment {
                        start: pair[0].clone(),
                        end: pair[1].clone(),
                        name: Some(name.clone()),
                        altitude: None,
                        speed: None,
                    })
                    .collect();
                (!segments.is_empty()).then_some(ResolvedRoute { segments, name })
            })
            .collect()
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

    /// The last points of the SIDs of a designator.
    pub fn resolve_sid_points(&self, name: &str) -> Vec<ResolvedPoint> {
        self.procedure_ends(SID, name)
    }

    /// The first points of the STARs of a designator.
    pub fn resolve_star_points(&self, name: &str) -> Vec<ResolvedPoint> {
        self.procedure_ends(STAR, name)
    }

    fn procedure_ends(&self, kind: &str, name: &str) -> Vec<ResolvedPoint> {
        let query = ProcedureQuery {
            designator: name,
            kind: Some(kind),
            ..Default::default()
        };
        let mut points: Vec<ResolvedPoint> = self
            .procedure_routes(&query, false)
            .into_iter()
            .filter_map(|route| {
                if kind == SID {
                    route.segments.last().map(|s| s.end.clone())
                } else {
                    route.segments.first().map(|s| s.start.clone())
                }
            })
            .collect();
        points.sort_by_key(|p| format!("{p:?}"));
        points.dedup();
        points
    }

    /// Resolve SID procedures by designator as route-like segments.
    pub fn resolve_sid_routes(&self, name: &str) -> Vec<ResolvedRoute> {
        self.resolve_sid_routes_at(name, None)
    }

    /// Resolve SID procedures by designator, departing from an airport (ICAO
    /// code) if given, as route-like segments.
    pub fn resolve_sid_routes_at(&self, name: &str, origin: Option<&str>) -> Vec<ResolvedRoute> {
        let query = ProcedureQuery {
            designator: name,
            kind: Some(SID),
            airport: origin,
            ..Default::default()
        };
        self.procedure_routes(&query, false)
    }

    /// Resolve STAR procedures by designator as route-like segments.
    pub fn resolve_star_routes(&self, name: &str) -> Vec<ResolvedRoute> {
        self.resolve_star_routes_at(name, None)
    }

    /// Resolve STAR procedures by designator, arriving at an airport (ICAO
    /// code) if given, as route-like segments.
    pub fn resolve_star_routes_at(&self, name: &str, destination: Option<&str>) -> Vec<ResolvedRoute> {
        let query = ProcedureQuery {
            designator: name,
            kind: Some(STAR),
            airport: destination,
            ..Default::default()
        };
        self.procedure_routes(&query, false)
    }
}

/// The points of a database built from records, by code: a point of a leg
/// or of an airway is the point of its code at its position.
#[derive(Default)]
struct RecordPoints {
    by_code: HashMap<String, Vec<(PointReference, f64, f64)>>,
}

impl RecordPoints {
    /// Two positions of the same point, in records of the same data set.
    const SAME: f64 = 0.01;

    fn add(&mut self, code: &str, reference: PointReference, latitude: f64, longitude: f64) {
        self.by_code
            .entry(code.trim().to_uppercase())
            .or_default()
            .push((reference, latitude, longitude));
    }

    /// The point of a code at a position (the navaids first), or a new
    /// designated point there.
    fn find_or_add(
        &mut self,
        database: &mut AirwayDatabase,
        prefix: &str,
        code: &str,
        latitude: f64,
        longitude: f64,
    ) -> PointReference {
        let code = code.trim().to_uppercase();
        let close = |p: &&(PointReference, f64, f64)| {
            (p.1 - latitude).abs() < Self::SAME && (p.2 - longitude).abs() < Self::SAME
        };
        if let Some(candidates) = self.by_code.get(&code) {
            let mut found: Vec<&(PointReference, f64, f64)> = candidates.iter().filter(close).collect();
            found.sort_by_key(|p| !matches!(p.0, PointReference::Navaid(_)));
            if let Some((reference, _, _)) = found.first() {
                return reference.clone();
            }
        }
        let id = format!("{prefix}/point/{code}/{latitude:.6}/{longitude:.6}");
        database.add_designated_point(&id, &code, latitude, longitude);
        let reference = PointReference::DesignatedPoint(id);
        self.add(&code, reference.clone(), latitude, longitude);
        reference
    }
}

impl AirwayDatabase {
    /// The database of the records of a data set (see
    /// [`crate::data::records::Records`]): its airports, navigation points,
    /// airways, SIDs and STARs (the approaches apart), each point of an
    /// airway or of a leg being the point of its code at its position (a
    /// new designated point if none: a runway threshold). The ids of the
    /// features start with `prefix`.
    pub fn from_records(records: crate::data::records::Records, prefix: &str) -> Self {
        let mut database = AirwayDatabase::default();
        let mut points = RecordPoints::default();
        let mut airports: HashMap<String, String> = HashMap::new();
        for (i, airport) in records.airports.iter().enumerate() {
            let icao = airport
                .icao
                .clone()
                .unwrap_or_else(|| airport.code.clone())
                .trim()
                .to_uppercase();
            let id = format!("{prefix}/airport/{icao}/{i}");
            database.add_airport(
                &id,
                &icao,
                airport.iata.clone(),
                airport.name.clone(),
                airport.latitude,
                airport.longitude,
            );
            points.add(
                &icao,
                PointReference::AirportHeliport(id.clone()),
                airport.latitude,
                airport.longitude,
            );
            airports.entry(icao).or_insert(id);
        }
        for (i, point) in records.navaids.iter().enumerate() {
            let code = point.code.trim().to_uppercase();
            let id = format!("{prefix}/{}/{code}/{i}", point.kind);
            let reference = if point.kind == "navaid" {
                let kind = point.point_type.clone().unwrap_or_default();
                database.add_navaid(&id, &code, &kind, point.latitude, point.longitude, point.name.clone());
                PointReference::Navaid(id)
            } else {
                database.add_designated_point(&id, &code, point.latitude, point.longitude);
                PointReference::DesignatedPoint(id)
            };
            points.add(&code, reference, point.latitude, point.longitude);
        }
        for (i, airway) in records.airways.iter().enumerate() {
            let references: Vec<PointReference> = airway
                .points
                .iter()
                .map(|p| points.find_or_add(&mut database, prefix, &p.code, p.latitude, p.longitude))
                .collect();
            database.add_route(
                &format!("{prefix}/route/{}/{i}", airway.name),
                &airway.name,
                &references,
            );
        }
        let kinds = [SID, STAR];
        for (i, record) in records
            .procedures
            .into_iter()
            .filter(|p| kinds.iter().any(|k| p.kind.eq_ignore_ascii_case(k)))
            .enumerate()
        {
            let fixes: Vec<Option<PointReference>> = record
                .legs
                .iter()
                .map(|leg| match (&leg.fix, leg.latitude, leg.longitude) {
                    (Some(fix), Some(latitude), Some(longitude)) => {
                        Some(points.find_or_add(&mut database, prefix, fix, latitude, longitude))
                    }
                    _ => None,
                })
                .collect();
            let airport = record
                .airport
                .as_ref()
                .and_then(|a| airports.get(&a.trim().to_uppercase()))
                .cloned();
            database.add_procedure(&format!("{prefix}/procedure/{i}"), record, airport, fixes);
        }
        database
    }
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
    /// The name of the point: an ICAO code, the identifier of a navaid,
    /// the designator of a point; none for coordinates.
    pub fn name(&self) -> Option<String> {
        match self {
            ResolvedPoint::AirportHeliport(a) => Some(a.icao.clone()),
            ResolvedPoint::Navaid(n) => n.name.clone(),
            ResolvedPoint::DesignatedPoint(d) => Some(d.designator.clone()),
            _ => None,
        }
    }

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

/// The departure or arrival airport of a route (ICAO code) and its runway,
/// if known, to select the variant of a SID or a STAR.
#[derive(Debug, Clone, Copy, Default)]
pub struct Endpoint<'a> {
    pub airport: Option<&'a str>,
    pub runway: Option<&'a str>,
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
        let endpoint = |airport| Endpoint { airport, runway: None };
        self.enrich_route_at(elements, endpoint(origin), endpoint(destination))
    }

    /// Enrich a sequence of Field15Elements into resolved route segments, as
    /// [`enrich_route`](Self::enrich_route), with the departure and arrival
    /// airports and runways to select the SID and STAR procedures (the
    /// variant of the procedure for the runway, see [`resolve_procedures`]).
    /// A procedure not published for the given airport and runway is looked
    /// for at any airport, for any runway.
    pub fn enrich_route_at(
        &self,
        elements: Vec<Field15Element>,
        origin: Endpoint,
        destination: Endpoint,
    ) -> Vec<ResolvedRouteSegment> {
        let lookup = |kind: &str, name: &str, at: &Endpoint| {
            let query = ProcedureQuery {
                designator: name,
                kind: Some(kind),
                airport: at.airport,
                runway: at.runway,
                transition: None,
            };
            let mut routes = self.procedure_routes(&query, true);
            if routes.is_empty() && (at.airport.is_some() || at.runway.is_some()) {
                tracing::warn!("No {} '{}' found at {:?}, looking at any airport", kind, name, at);
                let any = ProcedureQuery {
                    airport: None,
                    runway: None,
                    ..query
                };
                routes = self.procedure_routes(&any, true);
            }
            routes
        };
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
                    let lookup = lookup(SID, name, &origin);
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
                    let lookup = lookup(STAR, name, &destination);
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

        // 1b. A procedure at an end of the route (a SID first, a STAR last)
        // has a point on one side only, the end of its transition (`GARDY4
        // LAS`) or the start (`MERIT ROBUC3`): its candidates, the procedure
        // alone and joined with each transition, are those through this
        // point (if any), trimmed to it.
        let last = resolved.len().saturating_sub(1);
        for i in [0, last] {
            if resolved.len() < 2 {
                break;
            }
            let neighbour = if i == 0 { 1 } else { last - 1 };
            let EnrichedCandidates::Point((points, _, _)) = &resolved[neighbour] else {
                continue;
            };
            let points = points.clone();
            if let EnrichedCandidates::Airway((routes, name, _, _)) = &mut resolved[i] {
                let trimmed: Vec<ResolvedRoute> = routes
                    .iter()
                    .filter_map(|route| {
                        let first = &route.segments.first()?.start;
                        let end = &route.segments.last()?.end;
                        points.iter().find_map(|p| {
                            if i == 0 {
                                route.between(first, p)
                            } else {
                                route.between(p, end)
                            }
                        })
                    })
                    .filter(|route| !route.segments.is_empty())
                    .collect();
                if !trimmed.is_empty() {
                    tracing::debug!("Procedure '{}' through {:?}: {:?}", name, points, trimmed);
                    *routes = trimmed;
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
    use crate::data::core::aixm51::designated_point::DesignatedPoint;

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
